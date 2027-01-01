//! For the tests: a program in the iPhone's place, named by OMAPHONE_ENGINE.
//! It says what happens on its output, in packets (a type byte, a big-endian
//! length, then the content), and reads one order per line. Before a picture comes
//! when it was taken, by a clock that counts 24 in a millisecond.
use std::process::Stdio;

use idevice::{Idevice, afc::AfcClient};
use tokio::{io::{AsyncReadExt, AsyncWriteExt, BufReader}, sync::mpsc::{UnboundedReceiver, UnboundedSender}};

use crate::{coded::Pictures, files::{self, There}, link::Res, pair::{Cable, Paired, Seen}, phone::{Button, Copied, Held, News, Order, Side, Status, Why}, photo::{Photo, Sent}};

pub fn wanted() -> bool { static W: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *W.get_or_init(|| std::env::var_os("OMAPHONE_ENGINE").is_some()) }

fn line(o: &Order) -> Option<String> {
    let side = |s: &Side| match s { Side::Top => "top", Side::Bottom => "bottom", Side::Left => "left", Side::Right => "right" };
    Some(match o {
        Order::Touch(x, y) => format!("c {x:.5} {y:.5}"), Order::Lift(x, y) => format!("r {x:.5} {y:.5}"),
        Order::Relay(p) => format!("l {:.5} {:.5} {:.5} {:.5}", p[0], p[1], p[2], p[3]),
        Order::Edge(s, x, y) => format!("e {} {x:.5} {y:.5}", side(s)), Order::EdgeLift(s, x, y) => format!("f {} {x:.5} {y:.5}", side(s)),
        Order::Two(p) => format!("m {:.5} {:.5} {:.5} {:.5}", p[0], p[1], p[2], p[3]), Order::TwoLift(p) => format!("n {:.5} {:.5} {:.5} {:.5}", p[0], p[1], p[2], p[3]),
        Order::Key(k, d) => format!("k {k} {}", *d as u8),
        Order::Press(b) => format!("b {}", match b { Button::Home => "home", Button::Lock => "lock", Button::VolumeUp => "volup", Button::VolumeDown => "voldown" }),
        Order::Turn(left) => format!("turn {}", if *left { "left" } else { "right" }),
        Order::Open(a) => format!("open {a}"), Order::Chord(with, k) => format!("chord {with} {k}"),
        Order::Pull => "pull".into(), Order::Follow(f) => format!("clip {}", *f as u8), Order::Light(l) => format!("light {l}"),
        Order::Wake => "w".into(), Order::Passcode(s) => format!("p {}", String::from_utf8_lossy(s.digits())), Order::Answer(s) => format!("fill {}", String::from_utf8_lossy(s.digits())), Order::Quit => "quit".into(),
        Order::Watched(w) => format!("watched {}", *w as u8),
        _ => return None,
    })
}

/// What it holds then. `None` when nothing is pasted, since that couldn't be read.
async fn holds(held: Held) -> Option<Option<String>> {
    let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
    Some(held.await.ok()?.map(|c| match c { Copied::Text(t) => format!("t {}", hex(t.as_bytes())), Copied::Png(p) => format!("i {}", hex(&p)) }))
}

/// A folder of this computer in the place of one of the iPhone's: the engine speaks for it, `how` tells what goes wrong.
pub fn folder(engine: &std::ffi::OsStr, place: &std::path::Path, how: &str) -> Res<AfcClient> {
    let mut c = tokio::process::Command::new(engine).arg("files").arg(place).arg(how).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let ends = tokio::io::join(c.stdout.take().unwrap(), c.stdin.take().unwrap());
    Ok(AfcClient::new(Idevice::new(Box::new(ends), "")))
}

/// Where the files go that the window sends: into the folder FAKE_FILES.
struct Shelf { locked: std::rc::Rc<std::cell::Cell<bool>>, enough: std::rc::Rc<std::cell::Cell<bool>>, lines: UnboundedSender<String> }
impl There for Shelf {
    async fn folder(&mut self) -> Res<Option<(AfcClient, String)>> {
        let place = std::env::var_os("FAKE_FILES").ok_or("no folder")?;
        Ok(Some((folder(&std::env::var_os("OMAPHONE_ENGINE").unwrap(), place.as_ref(), &std::env::var("FAKE_FILES_HOW").unwrap_or_default())?, "Chrome".into())))
    }
    async fn photos(&mut self, all: Vec<Photo>) -> Sent { if self.locked() { return Sent::Locked } let _ = self.lines.send(format!("photos {}", sizes(&all).join(" "))); Sent::There }
    fn locked(&self) -> bool { self.locked.get() }
    fn enough(&self) -> bool { self.enough.get() }
}

fn sizes(all: &[Photo]) -> Vec<String> { all.iter().map(|p| format!("{}:{}", p.kind, p.bytes.len())).collect() }
/// Without a mirror: it answers with a word.
pub async fn photos(all: &[Photo]) -> Sent {
    let said = tokio::process::Command::new(std::env::var_os("OMAPHONE_ENGINE").unwrap()).arg("photos").args(sizes(all)).output().await;
    said.map_or(Sent::Lost, |o| Sent::of(String::from_utf8_lossy(&o.stdout).trim()))
}

pub async fn run(mut orders: UnboundedReceiver<Order>, news: UnboundedSender<News>, mut pictures: Pictures) -> Result<(), Why> {
    let mut engine = tokio::process::Command::new(std::env::var_os("OMAPHONE_ENGINE").unwrap()).arg("mirror").stdin(Stdio::piped()).stdout(Stdio::piped()).kill_on_drop(true).spawn().map_err(|_| Why::Engine)?;
    let (mut to, mut from) = (engine.stdin.take().unwrap(), BufReader::with_capacity(1 << 16, engine.stdout.take().unwrap()));
    let locked = std::rc::Rc::new(std::cell::Cell::new(false));
    let (shut, say) = (locked.clone(), news.clone());
    let (parcels, mut dropped) = tokio::sync::mpsc::unbounded_channel();
    let (lines, mut told) = tokio::sync::mpsc::unbounded_channel();
    let enough = std::rc::Rc::new(std::cell::Cell::new(false));
    let (mut shelf, tells) = (Shelf { locked: locked.clone(), enough: enough.clone(), lines }, news.clone());
    let courier = tokio::task::spawn_local(async move { while let Some(all) = dropped.recv().await { shelf.enough.set(false); files::send(all, &mut shelf, |p| { let _ = tells.send(News::Parcel(p)); }).await } });
    let write = tokio::task::spawn_local(async move {
        loop {
            let o = tokio::select! {
                o = orders.recv() => match o { Some(o) => o, None => break },
                Some(l) = told.recv() => { if to.write_all(format!("{l}\n").as_bytes()).await.is_err() { break } continue }
            };
            let quit = matches!(o, Order::Quit);
            let l = match o {
                Order::Photos(all, said) => { let _ = said.send(if shut.get() { Sent::Locked } else { Sent::There }); (!shut.get()).then(|| format!("photos {}", sizes(&all).join(" "))) }
                Order::Paste(held) => match holds(held).await { Some(Some(c)) => Some(format!("paste {c} 25")), Some(None) => Some("chord 227 25".into()), None => { let _ = say.send(News::Missing(false)); None } },
                // Only a text goes there that nobody pastes yet.
                Order::Copied(held) => Some(match holds(held).await.flatten() { Some(c) => format!("copied {}", &c[2..]), None => "copied".into() }),
                Order::Send(all) => { let _ = parcels.send(all); None }
                Order::Enough => { enough.set(true); Some("enough".into()) }
                o => line(&o),
            };
            if let Some(l) = l && to.write_all(format!("{l}\n").as_bytes()).await.is_err() { break }
            if quit { break }
        }
    });
    let mut end = Err(Why::Closed);
    let mut head = [0u8; 5];
    while from.read_exact(&mut head).await.is_ok() {
        let mut body = vec![0; u32::from_be_bytes([head[1], head[2], head[3], head[4]]).min(32 << 20) as usize];
        if from.read_exact(&mut body).await.is_err() { break }
        match head[0] {
            b'V' if body.len() > 4 => { let (data, stamp) = (body.split_off(4), u32::from_be_bytes([body[0], body[1], body[2], body[3]])); crate::mark!("PIC {stamp} {}", data.len()); pictures.send(data, stamp); }
            b'A' => { let _ = news.send(News::Sound(body)); }
            b'C' if body.len() > 1 => { let _ = news.send(News::Copied(if body[0] == b't' { Copied::Text(String::from_utf8_lossy(&body[1..]).into()) } else { Copied::Png(body[1..].to_vec()) })); }
            b'E' => {
                let text = String::from_utf8_lossy(&body).into_owned();
                let w: Vec<&str> = text.split_whitespace().collect();
                let n = |i: usize| w.get(i).and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
                if let Some(&l) = w.first() && ["locked", "unlocked"].contains(&l) { locked.set(l == "locked") }
                let _ = news.send(match (w.first().copied().unwrap_or(""), w.get(1).copied().unwrap_or("")) {
                    ("state", s) => News::Status(match s { "searching" => Status::Searching, "preparing" => Status::Preparing, "held" => Status::Held, "connecting" => Status::Connecting, "waking" => Status::Waking, "ready" => Status::Ready, _ => continue }),
                    ("error", e) => { end = Err(match e { "notfound" => Why::NotFound, "unpaired" => Why::Unpaired, "stranger" => Why::Stranger, "closed" => Why::Closed, "lost" => Why::Lost, "image" => Why::Image, "noimage" => Why::NoImage, _ => Why::Other }); break }
                    ("top", t) => News::Top(std::time::Instant::now() + std::time::Duration::from_secs_f32(t.parse().unwrap())), ("screen", _) => News::Screen(n(1), n(2)), ("sized", _) => News::Sized(n(1), n(2)), ("color", _) => News::Colour(n(1) as u32),
                    ("turn", _) => News::Turned(match n(1) { 2 => 2, 3 => 3, 4 => 1, _ => 0 }),
                    ("locked", _) => News::Locked(true), ("unlocked", _) => News::Locked(false), ("awake", _) => News::Awake, ("typed", w) => News::Typed(w == "heard"), ("missing", w) => News::Missing(w == "enter"), ("asks", w) => News::Prompt(w != "nothing"), _ => continue,
                });
            }
            _ => {}
        }
    }
    write.abort();
    courier.abort();
    end
}

/// An iPhone at the end of a cable, for the first meeting: what is seen of it, one after the
/// other, and for how many seconds. The last one stays. The pairing is refused as often as
/// there is a "refuses" first, and the image is missing after "noimage".
pub struct Wire { all: Vec<(Seen, f32)>, since: tokio::time::Instant, refuses: usize, image: bool }
impl Wire {
    /// Without FAKE_CABLE nobody is met.
    pub fn new() -> Option<Self> { Some(Self::of(&std::env::var("FAKE_CABLE").ok()?)) }
    pub fn of(told: &str) -> Self {
        let (mut refuses, mut image, mut all) = (0, true, Vec::new());
        for w in told.split(',') {
            let (what, long) = w.split_once(' ').unwrap_or((w, "0"));
            all.push((match what { "refuses" => { refuses += 1; continue } "noimage" => { image = false; continue } "nobody" => Seen::Nobody, "mute" => Seen::Mute, "wary" => Seen::Wary, "shut" => Seen::Shut, "off" => Seen::Off, "on" => Seen::On, _ => panic!("{what}") }, long.parse().unwrap()));
        }
        Self { all, since: tokio::time::Instant::now(), refuses, image }
    }
}
impl Cable for Wire {
    fn has_image(&self) -> bool { self.image }
    async fn look(&mut self) -> Seen {
        let mut t = self.since.elapsed().as_secs_f32();
        for (what, long) in &self.all { if t < *long { return *what } t -= long }
        self.all.last().map_or(Seen::Nobody, |l| l.0)
    }
    async fn reveal(&mut self) -> bool { true }
    async fn pair(&mut self) -> Res<Paired> {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        if self.refuses > 0 { self.refuses -= 1; return Err("not now".into()) }
        Ok(Paired { file: b"new".to_vec(), number: "other".into(), key: vec![7; 32] })
    }
    fn tick(&self) -> std::time::Duration { std::time::Duration::from_millis(50) }
}
