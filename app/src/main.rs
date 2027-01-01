//! Omaphone: the iPhone on the desktop, over Wi-Fi.
mod app;
#[cfg(test)]
mod bench;
mod boost;
mod bus;
mod clip;
mod coded;
mod decoder;
mod draw;
mod fake;
mod field;
mod files;
mod focus;
mod gl;
mod glass;
mod hevc;
mod icons;
mod image;
mod keys;
mod lamp;
mod lid;
mod link;
mod pace;
mod paint;
mod pair;
mod phone;
mod photo;
mod prompt;
mod reply;
mod session;
mod sound;
mod theme;
mod trace;
mod typist;
#[cfg(feature = "trial")]
mod trial;
mod ui;
mod whose;
mod window;

use std::{process::ExitCode, sync::mpsc, time::{Duration, Instant}};

use bus::Ask;
use coded::Coded;
use phone::{Cards, News, Order, Passcode, Tell};

const HELP: &str = "Omaphone: your iPhone on the desktop, over Wi-Fi.

  omaphone                 open the mirror, or go to it
  omaphone --toggle        open the mirror, or close it
  omaphone --close         close the mirror
  omaphone --open APP      open an app of the iPhone in the mirror, by its identifier
  omaphone --photo FILE…   send pictures to the iPhone's photos, through its shortcut named Photo
  omaphone --reply CARD    answer the message of a notification, by its number
  omaphone --pair          meet the iPhone for the first time, over its cable (--again: another one)
  omaphone --pair --wireless [PORT]
                           the same without a cable, with a code, and a port open in the firewall
  omaphone --icons [APP…]  keep the logos of these apps, or of all of them
";

/// Turns what the network brings into pictures.
fn decode(mut from: coded::Coming, to: mpsc::Sender<app::Frame>, bell: window::Bell) {
    let Some(mut d) = decoder::Decoder::new() else { return eprintln!("omaphone: no HEVC decoder in FFmpeg") };
    boost::crew("decoder");
    while let Some(c) = from.next() {
        let (data, times) = match c { Coded::Picture(data, times) => (data, times), Coded::Again(n) => { d.again(n); continue } Coded::Anew => { d.anew(); continue } };
        let began = Instant::now();
        let out = d.push(data);
        mark!("MADE {} {}", times.stamp, began.elapsed().as_micros());
        match out {
            decoder::Out::New(p, changed) => { #[cfg(feature = "trial")] trial::film(&p); if to.send((p, changed, times)).is_err() { return } bell.ring() }
            decoder::Out::Same => {}
            // A whole picture mends it: whoever sent it asks for one.
            decoder::Out::Lost => from.failed(),
        }
        if let Some(number) = d.calm { from.calm(number) }
    }
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let ask = match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => None,
        ["--toggle"] => Some(Ask::Toggle),
        ["--close"] => return mirror(Some(Ask::Close), false),
        ["--open", app] if phone::is_app(app) => Some(Ask::Open(app.into())),
        ["--reply", card] if let Ok(card) = card.parse() => return done(reply::Reply::open(card, draw::Pen::new("monospace")).and_then(|mut r| r.run())),
        ["--photo", _, ..] => return alone(photo::run(words[1..].to_vec())),
        ["--pair", ref how @ ..] if how.contains(&"--wireless") => return alone(pair::by_air(how.iter().find_map(|w| w.parse().ok()).unwrap_or(pair::PORT), how.contains(&"--again"))),
        ["--pair"] => return alone(pair::by_cable(false)),
        ["--pair", "--again"] => return alone(pair::by_cable(true)),
        ["--icons", ref apps @ ..] => return alone(icons::run(apps.iter().map(|a| a.to_string()).collect())),
        #[cfg(feature = "trial")]
        ["--ask", what] => return alone(session::question(what.into())),
        ["--version" | "-v"] => { println!("omaphone {}", env!("CARGO_PKG_VERSION")); return ExitCode::SUCCESS }
        ["--help" | "-h"] => { print!("{HELP}"); return ExitCode::SUCCESS }
        _ => { eprint!("{HELP}"); return ExitCode::from(2) }
    };
    mirror(ask, true)
}

fn done<E: std::fmt::Display>(r: Result<(), E>) -> ExitCode { match r { Ok(()) => ExitCode::SUCCESS, Err(e) => { eprintln!("omaphone: {e}"); ExitCode::FAILURE } } }

/// What needs no window.
fn alone(task: impl Future<Output = link::Res<()>>) -> ExitCode { done(tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(Into::into).and_then(|r| tokio::task::LocalSet::new().block_on(&r, task))) }

/// Starts all that goes on beside the window. The answer tells whether the
/// mirror is ours to open, or whether `ask` reached the one there was.
fn start(ask: Option<Ask>) -> (app::Links, mpsc::Receiver<Result<(), bool>>) {
    let path = theme::Settings::path();
    let settings = theme::Settings::read(&path);
    let bell = window::Bell::new();
    let (say, news) = mpsc::channel();
    let (pictures, coded) = coded::way();
    let (to, frames) = mpsc::channel();
    let (first, answer) = mpsc::channel();
    let (state, seen) = tokio::sync::watch::channel(bus::State::default());
    let (wishes, wished) = tokio::sync::mpsc::unbounded_channel();
    let tell = Tell(say, bell.clone());
    let sound = sound::Sound::new();
    let volume = sound.volume();
    let leaving = bus::Leaving::default();
    volume.set(settings.loud());
    let orders = phone::start(tell.clone(), pictures, sound, phone::Wishes { light: settings.light, follow: settings.clipboard }, |orders| vec![
        Box::pin(bus::serve(tell.clone(), orders.clone(), seen, leaving.clone(), ask, first)), Box::pin(bus::desktop(wished, tell.clone())), Box::pin(bus::before_sleep(orders.clone())), Box::pin(bus::farewell(tell.clone())),
    ]);
    let ring = bell.clone();
    std::thread::Builder::new().name("decoder".into()).spawn(move || decode(coded, to, ring)).expect("a thread");
    (app::Links { news, frames, bell, orders, wishes, state, volume, leaving, places: Default::default(), path }, answer)
}

/// Started from the bar, what it says would be lost: the journal gets it then.
fn speak() {
    use std::{io::Write, os::{fd::AsRawFd, unix::net::UnixStream}};
    if !std::fs::read_link("/proc/self/fd/2").is_ok_and(|p| p == std::path::Path::new("/dev/null")) { return }
    let Ok(mut to) = UnixStream::connect("/run/systemd/journal/stdout") else { return };
    // Its name, no unit, how much it matters, and nothing passed on.
    if to.write_all(b"omaphone\n\n5\n0\n0\n0\n0\n").is_ok() { unsafe { libc::dup2(to.as_raw_fd(), 2) }; }
}

fn mirror(ask: Option<Ask>, opens: bool) -> ExitCode {
    speak();
    boost::join();
    // The letters' library takes a moment to find its fonts.
    let pen = std::thread::spawn(|| draw::Pen::new("monospace"));
    let mut wanted = match &ask { Some(Ask::Open(a)) => Some(a.clone()), _ => None };
    let (links, answer) = start(ask);
    match answer.recv() { Ok(Ok(())) if opens => {} Ok(Ok(()) | Err(true)) => return ExitCode::SUCCESS, _ => return ExitCode::FAILURE }
    let (mut pen, mut known) = (pen.join().ok(), (Passcode::Unknown, Cards::On));
    loop {
        let _ = links.orders.send(Order::Start);
        let mut app = match app::App::open(&links, pen.take().unwrap_or_else(|| draw::Pen::new("monospace")), wanted.take(), known) { Ok(a) => a, Err(e) => { eprintln!("omaphone: {e}"); return ExitCode::FAILURE } };
        match app.run() { Ok(k) => known = k, Err(e) => eprintln!("omaphone: {e}") }
        // Gone at once. The iPhone gets its light and its lock back meanwhile.
        drop(app);
        let _ = links.orders.send(Order::Quit);
        // Asked for again before that is done, it opens again.
        let mut again = |n: News| match n {
            News::Asked(Ask::Show | Ask::Toggle) => Some(None), News::Asked(Ask::Open(a)) => Some(Some(a)),
            News::Passcode(p) => { known.0 = p; None } News::Cards(c) => { known.1 = c; None } _ => None,
        };
        let last = Instant::now() + Duration::from_secs(8);
        wanted = loop {
            let n = links.news.recv_timeout(Duration::from_millis(50));
            // The last pictures are nobody's, and large.
            while links.frames.try_recv().is_ok() {}
            match n {
                Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() < last => {}
                Ok(News::Gone) | Err(_) => {
                    let mut leaving = links.leaving.lock().unwrap();
                    if let Some(app) = links.news.try_iter().find_map(again) { break app }
                    *leaving = true;
                    return ExitCode::SUCCESS;
                }
                Ok(n) => if let Some(app) = again(n) { break app },
            }
        };
    }
}
