//! Has the Bluetooth chip listen to one iPhone, and to nothing else around. The chip does
//! the sorting: this computer isn't woken for the neighbours'.
use std::{collections::VecDeque, io, os::fd::{AsRawFd, FromRawFd, OwnedFd}, time::{Duration, Instant}};

/// What the kernel is asked, and what it says, by its own numbers.
const READ: u16 = 0x004B;
const SET: u16 = 0x004C;
const ADD: u16 = 0x0033;
const REMOVE: u16 = 0x0034;
const FLAGS: u16 = 0x004F;
const FLAG: u16 = 0x0050;
const WATCHES: u16 = 0x0051;
const WATCH: u16 = 0x0052;
const UNWATCH: u16 = 0x0053;
const DONE: u16 = 0x0001;
const REFUSED: u16 = 0x0002;
const ADDED: u16 = 0x0004;
const SETTINGS: u16 = 0x0006;
const FOUND: u16 = 0x0012;
const REMOVED: u16 = 0x001B;
const UNWATCHED: u16 = 0x002C;

/// The iPhone changes its address all the time: with this, the chip is given what it takes
/// to know it again.
const RESOLVE: u32 = 4;
/// One adapter, the first: no Mac has another.
const ADAPTER: u16 = 0;

/// It listens for 30 ms out of 300. And since it tells each device only once when it is
/// left to its ways, it is put in the one where it tells each word: there it listens to
/// all devices in turn, which is cut down to 10 ms out of 65 s.
const OURS: [(u16, &[u8]); 5] = [(0x13, &[0xE0, 1]), (0x14, &[0x30, 0]), (0x1D, &[0xE8, 0xFD]), (0x1E, &[10, 0]), (0x1F, &[1])];
/// Any advert of its maker's. The kernel only looks whether there is one.
const ANY: [u8; 35] = { let mut p = [0; 35]; (p[0], p[1], p[3], p[4]) = (1, 0xFF, 2, 0x4C); p };

type Settings = Vec<(u16, Vec<u8>)>;
fn settings(mut b: &[u8]) -> Settings {
    let mut all = Vec::new();
    while let Some(v) = b.get(2).and_then(|n| b.get(3..3 + *n as usize)) { all.push((u16::from_le_bytes([b[0], b[1]]), v.to_vec())); b = &b[3 + v.len()..] }
    all
}
fn packed<'a>(all: impl IntoIterator<Item = (u16, &'a [u8])>) -> Vec<u8> { all.into_iter().flat_map(|(k, v)| k.to_le_bytes().into_iter().chain([v.len() as u8]).chain(v.iter().copied()).collect::<Vec<_>>()).collect() }

/// `aa:bb:cc:dd:ee:ff`, as the kernel wants it: from its end, and as an address that doesn't change.
pub fn who(address: &str) -> Option<[u8; 7]> {
    let mut who = [0, 0, 0, 0, 0, 0, 1];
    let mut parts = address.trim().split(':');
    for b in who[..6].iter_mut().rev() { *b = u8::from_str_radix(parts.next().filter(|p| p.len() == 2 && p.bytes().all(|c| c.is_ascii_hexdigit()))?, 16).ok()? }
    parts.next().is_none().then_some(who)
}

#[derive(PartialEq, Debug)]
pub enum Heard {
    Advert(Vec<u8>),
    /// Somebody else changed something: it may not listen any more.
    Shaken,
}

pub struct Radio { fd: OwnedFd, who: [u8; 7], early: VecDeque<(u16, Vec<u8>)>, before: Settings, watch: Option<[u8; 2]> }

impl Radio {
    /// The kernel's own door for Bluetooth. That takes a right, which is given up at once.
    pub fn open() -> io::Result<OwnedFd> {
        #[repr(C)] struct Address { family: u16, device: u16, channel: u16 }
        let bad = |n: libc::c_int| if n < 0 { Err(io::Error::last_os_error()) } else { Ok(n) };
        let fd = unsafe { OwnedFd::from_raw_fd(bad(libc::socket(libc::AF_BLUETOOTH, libc::SOCK_RAW | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK, 1))?) };
        let a = Address { family: libc::AF_BLUETOOTH as u16, device: 0xFFFF, channel: 3 };
        bad(unsafe { libc::bind(fd.as_raw_fd(), (&raw const a).cast(), size_of::<Address>() as u32) })?;
        Ok(fd)
    }
    pub fn new(fd: OwnedFd, who: [u8; 7]) -> Self { Self { fd, who, early: VecDeque::new(), before: Vec::new(), watch: None } }
    pub fn fd(&self) -> i32 { self.fd.as_raw_fd() }

    fn send(&self, what: u16, adapter: u16, data: &[u8]) -> io::Result<()> {
        let b: Vec<u8> = [what, adapter, data.len() as u16].iter().flat_map(|v| v.to_le_bytes()).chain(data.iter().copied()).collect();
        if unsafe { libc::send(self.fd(), b.as_ptr().cast(), b.len(), libc::MSG_NOSIGNAL) } < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }
    /// What has come, without waiting.
    fn receive(&self) -> io::Result<Option<(u16, Vec<u8>)>> {
        let mut b = [0u8; 2048];
        loop {
            let n = unsafe { libc::recv(self.fd(), b.as_mut_ptr().cast(), b.len(), 0) };
            if n < 0 { let e = io::Error::last_os_error(); return if e.kind() == io::ErrorKind::WouldBlock { Ok(None) } else { Err(e) } }
            if n == 0 { return Err(io::ErrorKind::UnexpectedEof.into()) }
            if n >= 6 { return Ok(Some((u16::from_le_bytes([b[0], b[1]]), b[6..n as usize].to_vec()))) }
        }
    }
    /// One question, and what comes of it: how it went, and the answer.
    fn ask(&mut self, what: u16, data: &[u8]) -> io::Result<(u8, Vec<u8>)> {
        self.send(what, ADAPTER, data)?;
        let end = Instant::now() + Duration::from_secs(3);
        loop {
            match self.receive()? {
                Some((DONE | REFUSED, b)) if b.len() >= 3 && b[..2] == what.to_le_bytes() => return Ok((b[2], b[3..].to_vec())),
                Some(other) => if self.early.len() < 64 { self.early.push_back(other) },
                None => {
                    let left = end.saturating_duration_since(Instant::now()).as_millis() as i32;
                    let mut p = libc::pollfd { fd: self.fd(), events: libc::POLLIN, revents: 0 };
                    if left == 0 || unsafe { libc::poll(&mut p, 1, left) } == 0 { return Err(io::ErrorKind::TimedOut.into()) }
                }
            }
        }
    }
    fn must(&mut self, what: u16, data: &[u8]) -> io::Result<Vec<u8>> {
        match self.ask(what, data)? { (0, b) => Ok(b), (0x14, _) => Err(io::ErrorKind::PermissionDenied.into()), (n, _) => Err(io::Error::other(format!("Bluetooth refuses {what:#06x}: {n:#04x}"))) }
    }

    /// Has it listen. Can be asked again at any time.
    pub fn listen(&mut self) -> io::Result<()> {
        if self.before.is_empty() { self.before = settings(&self.must(READ, &[])?).into_iter().filter(|s| OURS.iter().any(|o| o.0 == s.0 && o.1.len() == s.1.len())).collect() }
        if self.before.len() < OURS.len() { return Err(io::ErrorKind::Unsupported.into()) }
        // Left by one of us that ended badly.
        if self.before.iter().zip(OURS).all(|(b, o)| b.1 == o.1) { for (b, usual) in self.before.iter_mut().zip([96u16, 48, 300, 500, 0]) { let n = b.1.len(); b.1 = usual.to_le_bytes()[..n].to_vec() } }
        self.must(SET, &packed(OURS))?;
        let who = self.who;
        let mut flags = RESOLVE;
        if let (0, b) = self.ask(FLAGS, &who)? && b.len() >= 15 {
            let word = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
            if word(7) & RESOLVE == 0 { return Err(io::ErrorKind::Unsupported.into()) }
            flags |= word(11);
        }
        self.must(FLAG, &[&who[..], &flags.to_le_bytes()].concat())?;
        self.must(ADD, &[&who[..], &[0]].concat())?;
        // One is enough, whoever asked for it.
        let known = self.must(WATCHES, &[])?;
        if known.get(11..13).is_none_or(|n| n == [0, 0]) { self.watch = self.must(WATCH, &ANY)?.get(..2).map(|h| [h[0], h[1]]) } else if self.watch.is_none() { self.watch = known.get(13..15).map(|h| [h[0], h[1]]) }
        Ok(())
    }
    /// All as it was before.
    pub fn rest(&mut self) {
        if let Some(w) = self.watch.take() { let _ = self.ask(UNWATCH, &w); }
        let who = self.who;
        let _ = self.ask(REMOVE, &who);
        if !self.before.is_empty() { let b = packed(self.before.iter().map(|s| (s.0, &s.1[..]))); let _ = self.ask(SET, &b); }
    }

    pub fn next(&mut self) -> io::Result<Option<Heard>> {
        while let Some((what, b)) = match self.early.pop_front() { Some(e) => Some(e), None => self.receive()? } {
            match what {
                FOUND if b.starts_with(&self.who) && b.len() >= 14 => return Ok(Some(Heard::Advert(b[14..].to_vec()))),
                REMOVED if b.starts_with(&self.who) || b.starts_with(&[0; 6]) => return Ok(Some(Heard::Shaken)),
                ADDED | UNWATCHED => return Ok(Some(Heard::Shaken)),
                // Switched on again.
                SETTINGS if b.first().is_some_and(|s| s & 1 != 0) => return Ok(Some(Heard::Shaken)),
                _ => {}
            }
        }
        Ok(None)
    }
}

/// Gives up every right that this program has more than others, for itself and for all that
/// it starts.
pub fn plain() -> io::Result<()> {
    #[repr(C)] struct Head { version: u32, pid: i32 }
    let (head, none) = (Head { version: 0x2008_0522, pid: 0 }, [0u32; 6]);
    if unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } != 0 || unsafe { libc::syscall(libc::SYS_capset, &raw const head, none.as_ptr()) } != 0 { return Err(io::Error::last_os_error()) }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixDatagram;
    use super::*;
    const IPHONE: &str = "A0:B1:C2:D3:E4:F5";

    /// The kernel's side: answers, and remembers what it was asked.
    fn kernel(refuses: Option<(u16, u8)>, holds: bool) -> (Radio, UnixDatagram, std::thread::JoinHandle<Vec<(u16, Vec<u8>)>>) {
        let (us, them) = UnixDatagram::pair().unwrap();
        us.set_nonblocking(true).unwrap();
        let (say, hear) = (them.try_clone().unwrap(), them);
        hear.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        let t = std::thread::spawn(move || {
            let (mut asked, mut b) = (Vec::new(), [0; 512]);
            while let Ok(n) = hear.recv(&mut b) {
                let (what, data) = (u16::from_le_bytes([b[0], b[1]]), b[6..n].to_vec());
                assert_eq!(b[2..4], [0, 0]);
                let answer = match what {
                    READ => packed([(0u16, &[1u8, 0][..]), (0x13, &[96, 0]), (0x14, &[48, 0]), (0x1D, &[44, 1]), (0x1E, &[244, 1]), (0x1F, &[0])]),
                    FLAGS => [&data[..], &[15, 0, 0, 0, 1, 0, 0, 0]].concat(),
                    WATCHES => { let mut r = vec![0; 11]; r.extend(if holds { &[1, 0, 9, 0][..] } else { &[0, 0] }); r }
                    WATCH => vec![7, 0], _ => vec![],
                };
                let how = refuses.filter(|r| r.0 == what).map_or(0, |r| r.1);
                asked.push((what, data));
                // Something else may come before the answer.
                hear.send(&[&FOUND.to_le_bytes()[..], &[0; 4], &who(IPHONE).unwrap(), &[200, 0, 0, 0, 0, 1, 0, asked.len() as u8]].concat()).unwrap();
                hear.send(&[&DONE.to_le_bytes()[..], &[0; 4], &what.to_le_bytes(), &[how], &answer].concat()).unwrap();
            }
            asked
        });
        (Radio::new(us.into(), who(IPHONE).unwrap()), say, t)
    }
    #[test]
    fn addresses() {
        assert_eq!(who("A0:b1:C2:D3:E4:F5"), Some([0xF5, 0xE4, 0xD3, 0xC2, 0xB1, 0xA0, 1]));
        for no in ["", "A0:B1", "A0:B1:C2:D3:E4:F5:00", "A0:B1:C2:D3:E4:+5", "zz:B1:C2:D3:E4:F5"] { assert_eq!(who(no), None, "{no}") }
    }
    #[test]
    fn listens_then_leaves_all_as_it_was() {
        let (mut r, say, t) = kernel(None, false);
        r.listen().unwrap();
        // What came before the answers isn't lost.
        for n in 1..=7 { assert_eq!(r.next().unwrap(), Some(Heard::Advert(vec![n]))) }
        assert_eq!(r.next().unwrap(), None);
        for (what, b) in [(REMOVED, vec![0; 7]), (UNWATCHED, vec![7, 0]), (SETTINGS, vec![1, 0, 0, 0])] {
            say.send(&[&what.to_le_bytes()[..], &[0; 4], &b].concat()).unwrap();
            assert_eq!(r.next().unwrap(), Some(Heard::Shaken));
        }
        for (what, b) in [(REMOVED, vec![9; 7]), (SETTINGS, vec![0, 0, 0, 0]), (FOUND, vec![9; 20]), (0x7777, vec![])] {
            say.send(&[&what.to_le_bytes()[..], &[0; 4], &b].concat()).unwrap();
            assert_eq!(r.next().unwrap(), None);
        }
        r.rest();
        let asked = t.join().unwrap();
        assert_eq!(asked.iter().map(|a| a.0).collect::<Vec<_>>(), [READ, SET, FLAGS, FLAG, ADD, WATCHES, WATCH, UNWATCH, REMOVE, SET]);
        // Its own flags are kept beside ours, and what was set before comes back.
        assert_eq!(asked[3].1[7..], [5, 0, 0, 0]);
        assert_eq!(asked[7].1, [7, 0]);
        assert_eq!(settings(&asked[9].1), [(0x13, vec![96, 0]), (0x14, vec![48, 0]), (0x1D, vec![44, 1]), (0x1E, vec![244, 1]), (0x1F, vec![0])]);
    }
    #[test]
    fn one_watch_is_enough() {
        let (mut r, _say, t) = kernel(None, true);
        r.listen().unwrap(); r.listen().unwrap();
        assert!(t.join().unwrap().iter().all(|a| a.0 != WATCH));
    }
    #[test]
    fn without_the_right() {
        let (mut r, _say, _t) = kernel(Some((SET, 0x14)), false);
        assert_eq!(r.listen().unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    }
}
