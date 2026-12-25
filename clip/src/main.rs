//! Both clipboards as one, without the mirror: what is copied on the iPhone can be pasted
//! here, and the other way round. It waits for the iPhone's word over Bluetooth and calls it
//! for a second when there is something to fetch or to bring. Nothing of what goes through
//! is ever logged.
mod advert;
mod board;
#[path = "../../app/src/link.rs"]
#[allow(dead_code)]
mod link;
mod radio;
mod swap;
mod turn;

use std::{hash::{DefaultHasher, Hash, Hasher}, io::{self, Read, Write}, os::fd::{AsRawFd, FromRawFd, OwnedFd}, process::{Child, Command, ExitCode, Stdio}, time::{Duration, Instant}};

use board::{Board, Copied};
use radio::{Heard, Radio};
use swap::Came;
use turn::{Do, End, Turn};

/// `link.rs` is the mirror's own, and notes there what it does.
#[macro_export]
macro_rules! mark { ($($t:tt)*) => {} }
#[cfg(feature = "trial")]
mod trial { pub fn late() -> bool { false } }

/// Nothing a restart would change.
const NO_USE: u8 = 78;
/// A visit that lasts longer isn't one any more.
const LONGEST: Duration = Duration::from_secs(75);

fn sum(c: &Copied) -> u64 { let mut h = DefaultHasher::new(); (c.0.word(), &c.1).hash(&mut h); h.finish() }

/// The same switch as the mirror's.
fn wanted() -> bool {
    let place = std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"));
    !std::fs::read_to_string(place.join("omaphone/omaphone.conf")).unwrap_or_default().lines().any(|l| l.split_once('=').is_some_and(|(k, v)| k.trim() == "clipboard" && v.trim() == "false"))
}

fn own(words: &[&str]) -> io::Result<Command> {
    #[cfg(feature = "trial")]
    let mut c = match std::env::var_os("OMAPHONE_CLIP_VISIT") { Some(p) => Command::new(p), None => Command::new(std::env::current_exe()?) };
    #[cfg(not(feature = "trial"))]
    let mut c = Command::new(std::env::current_exe()?);
    c.args(words).stdin(Stdio::null()).stdout(Stdio::piped());
    Ok(c)
}

/// Somebody is on their way to the iPhone.
struct Visit { child: Child, said: Vec<u8>, since: Instant, brings: Option<u64> }
impl Visit {
    fn start(known: Option<i64>, brings: Option<Copied>) -> io::Result<Self> {
        let n = known.map_or("-".into(), |n| n.to_string());
        let mut c = match &brings { None => own(&["pull", &n])?, Some(b) => own(&["push", b.0.word()])? };
        if brings.is_some() { c.stdin(Stdio::piped()); }
        let mut child = c.spawn()?;
        let sum = brings.as_ref().map(sum);
        // It reads all of it before anything else.
        if let (Some(mut to), Some(b)) = (child.stdin.take(), brings) { let _ = to.write_all(&b.1); }
        Ok(Self { child, said: Vec::new(), since: Instant::now(), brings: sum })
    }
    fn fd(&self) -> i32 { self.child.stdout.as_ref().map_or(-1, |o| o.as_raw_fd()) }
    /// What became of it, once it is back.
    fn back(&mut self) -> Option<Option<Came>> {
        let mut b = [0; 1 << 14];
        let n = self.child.stdout.as_mut().and_then(|o| o.read(&mut b).ok()).unwrap_or(0);
        if n > 0 { self.said.extend(&b[..n]); if self.said.len() <= board::MOST + 100 { return None } let _ = self.child.kill(); }
        let fine = self.child.wait().is_ok_and(|s| s.success());
        Some(swap::heard(std::mem::take(&mut self.said)).filter(|_| fine))
    }
}
impl Drop for Visit { fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); } }

/// What both hold, by what it adds up to, and the iPhone's number for its last change.
#[derive(Default)]
struct Same { sum: Option<u64>, count: Option<i64> }

struct Service { radio: Radio, board: Board, turn: Turn, same: Same, visit: Option<Visit>, shaken: Option<Instant> }
impl Service {
    fn begin(&mut self, what: Do, now: Instant) {
        if !wanted() { self.same = Same::default(); return self.turn.done(End::Mirror, now) }
        let brings = match what {
            Do::Pull => None,
            Do::Push => match self.board.read() {
                // The desktop's own list of copies took it over, or it came from there.
                Some(c) if self.same.sum == Some(sum(&c)) => return self.turn.done(End::Same, now),
                None => return self.turn.done(End::Same, now),
                c => c,
            },
        };
        match Visit::start(self.same.count, brings) { Ok(v) => self.visit = Some(v), Err(e) => { println!("nobody can go to the iPhone: {e}"); self.turn.done(End::Failed, now) } }
    }
    fn back(&mut self, came: Option<Came>, brings: Option<u64>, now: Instant) -> Result<(), String> {
        let end = match came {
            None => End::Failed,
            Some(Came::Mirror) => { self.same = Same::default(); End::Mirror }
            Some(Came::Same(n)) => { self.same.count = Some(n); End::Same }
            Some(Came::Sent(n)) => { self.same = Same { sum: brings, count: Some(n) }; println!("brought to the iPhone"); End::Done }
            Some(Came::New(n, c)) => {
                self.same.count = Some(n);
                match c {
                    Some(c) if self.same.sum != Some(sum(&c)) => {
                        // Something newer was copied here meanwhile.
                        if self.turn.wins() { self.same.sum = Some(sum(&c)); self.board.fill(c)?; println!("fetched from the iPhone") }
                        End::Done
                    }
                    Some(_) => End::Done,
                    // Something this computer can't take, or nothing.
                    None => { self.same.sum = None; End::Done }
                }
            }
        };
        self.turn.done(end, now);
        board::tidy();
        Ok(())
    }
    fn run(&mut self, stop: i32) -> Result<(), String> {
        loop {
            let now = Instant::now();
            if let Some(may) = self.board.hear(false)? { self.turn.copied(may, now) }
            while let Some(h) = self.radio.next().map_err(|e| e.to_string())? { match h { Heard::Advert(a) => self.turn.heard(advert::said(&a), now), Heard::Shaken => self.shaken = self.shaken.or(Some(now + Duration::from_secs(2))) } }
            if self.shaken.take_if(|t| *t <= now).is_some() { self.radio.listen().map_err(|e| e.to_string())? }
            if self.visit.is_none() && let Some(what) = self.turn.next(now) { self.begin(what, now); continue }
            let alarm = [self.turn.alarm(now), self.shaken, self.visit.as_ref().map(|v| v.since + LONGEST)].into_iter().flatten().min();
            // Rounded up: it would ask in vain otherwise.
            let wait = alarm.map_or(-1, |a| a.saturating_duration_since(now).as_millis() as i32 + 1);
            let mut fds = [stop, self.radio.fd(), self.board.fd(), self.visit.as_ref().map_or(-1, Visit::fd)].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
            unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, wait) };
            if fds[0].revents != 0 { return Ok(()) }
            if fds[2].revents != 0 && let Some(may) = self.board.hear(true)? { self.turn.copied(may, Instant::now()) }
            if let Some(v) = &mut self.visit {
                let came = if fds[3].revents != 0 { v.back() } else if v.since.elapsed() > LONGEST { Some(None) } else { None };
                if let Some(came) = came { let brings = v.brings; self.visit = None; self.back(came, brings, Instant::now())? }
            }
        }
    }
}

/// Said to end, it leaves all as it was.
fn stops() -> io::Result<OwnedFd> {
    unsafe {
        let mut set = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        for s in [libc::SIGTERM, libc::SIGINT] { libc::sigaddset(&mut set, s); }
        libc::sigprocmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        let fd = libc::signalfd(-1, &set, libc::SFD_CLOEXEC);
        if fd < 0 { Err(io::Error::last_os_error()) } else { Ok(OwnedFd::from_raw_fd(fd)) }
    }
}

fn door() -> io::Result<OwnedFd> {
    #[cfg(feature = "trial")]
    if let Some(p) = std::env::var_os("OMAPHONE_CLIP_RADIO") {
        let s = std::os::unix::net::UnixDatagram::bind(format!("{}.me", p.display()))?;
        s.connect(p)?;
        s.set_nonblocking(true)?;
        return Ok(s.into());
    }
    Radio::open()
}

fn serve() -> Result<(), (u8, String)> {
    let soon = |e: &dyn std::fmt::Display| (1, e.to_string());
    // First of all, the only thing that takes a right of its own.
    let door = door().map_err(|e| soon(&e))?;
    radio::plain().map_err(|e| soon(&e))?;
    let stop = stops().map_err(|e| soon(&e))?;
    let said = own(&["who"]).and_then(|mut c| c.output()).map_err(|e| soon(&e))?;
    let who = std::str::from_utf8(&said.stdout).ok().and_then(radio::who).ok_or((1, "no iPhone is paired over Bluetooth".to_owned()))?;
    let board = Board::open().map_err(|(again, e)| (if again { 1 } else { NO_USE }, e))?;
    let mut s = Service { radio: Radio::new(door, who), board, turn: Turn::default(), same: Same::default(), visit: None, shaken: None };
    let end = s.radio.listen().map_err(|e| match e.kind() {
        io::ErrorKind::PermissionDenied => (NO_USE, "it isn't allowed to listen: sudo setcap cap_net_admin+ep on this program".into()),
        io::ErrorKind::Unsupported => (NO_USE, "this Bluetooth chip can't tell one iPhone from the others".into()),
        _ => soon(&e),
    }).and_then(|()| { println!("listening to the iPhone"); s.run(stop.as_raw_fd()).map_err(|e| (1, e)) });
    s.visit = None;
    s.radio.rest();
    end
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    // A picture is large, and rare: what it took is given back at once.
    unsafe { libc::mallopt(libc::M_MMAP_THRESHOLD, 64 << 10); libc::mallopt(libc::M_TRIM_THRESHOLD, 64 << 10); libc::mallopt(libc::M_ARENA_MAX, 1); }
    let end = match &words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => serve(),
        w => radio::plain().map_err(Into::into).and_then(|()| if w == ["who"] { swap::who() } else { swap::run(w) }).map_err(|e| (1, e.to_string())),
    };
    match end { Ok(()) => ExitCode::SUCCESS, Err((code, e)) => { eprintln!("{e}"); ExitCode::from(code) } }
}
