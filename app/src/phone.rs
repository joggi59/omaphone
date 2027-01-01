//! The iPhone as the window sees it: what is asked of it, what comes back, and
//! what is done without being asked. It lives on a thread of its own.
use std::{cell::Cell, future::Future, path::PathBuf, pin::Pin, rc::Rc, sync::mpsc, time::{Duration, Instant}};

use tokio::{io::AsyncWriteExt, sync::{mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel}, oneshot}, time::sleep_until};

use crate::{bus::{self, Ask}, coded::Pictures, fake, files::Parcel, link, pair::{self, Cable, Step}, photo::{Photo, Sent}, session, sound::Sound, typist::Hole, ui::T, whose::{Iphone, Player, Whose}, window::Bell};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why { NotFound, Unpaired, Stranger, Closed, Lost, Image, NoImage, Mute, Refused, Engine, Other }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Stopped,
    /// The first meeting with an iPhone, or with `another` than the one there is, which can
    /// still be kept.
    Pairing { step: Step, another: bool },
    Searching, Preparing, Held, Connecting, Waking, Ready, Returning, Asleep, Failed(Why),
}

impl Status {
    /// Its name on the bus, and why when it failed.
    pub fn words(self) -> (&'static str, &'static str) {
        let name = match self { Self::Stopped => "stopped", Self::Pairing { .. } => "pairing", Self::Searching => "searching", Self::Preparing => "preparing", Self::Held => "held", Self::Connecting => "connecting", Self::Waking => "waking", Self::Ready => "ready", Self::Returning => "returning", Self::Asleep => "asleep", Self::Failed(_) => "failed" };
        let why = match self { Self::Failed(w) => match w { Why::NotFound => "notfound", Why::Unpaired => "unpaired", Why::Stranger => "stranger", Why::Closed => "closed", Why::Lost => "lost", Why::Image => "image", Why::NoImage => "noimage", Why::Mute => "mute", Why::Refused => "refused", Why::Engine => "engine", Why::Other => "other" }, _ => "" };
        (name, why)
    }
}

/// Whether the keyring has the passcode.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Passcode { Unknown, No, Yes, Wrong, Unsaved }

/// Whether the iPhone's notifications come here. They can wait for it to be
/// within reach, or it may not share them with this computer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cards { Off, Waiting, Refused, On }

/// Whether the iPhone rings, or somebody may be talking on it, as far as its
/// notifications tell.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Call { None, Rings, Taken }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side { Top, Bottom, Left, Right }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Button { Home, Lock, VolumeUp, VolumeDown }

#[derive(Clone, PartialEq, Debug)]
pub enum Copied { Text(String), Png(Vec<u8>) }
/// What the computer holds, as soon as that is read. `None` when it is nothing for the
/// iPhone, and nothing at all comes when it can't be read.
pub type Held = oneshot::Receiver<Option<Copied>>;

/// Digits. They are wiped when done with, and never printed.
pub struct Secret(Vec<u8>);
impl Secret {
    pub fn new(digits: Vec<u8>) -> Option<Self> { let s = Self(digits); ((4..=12).contains(&s.0.len()) && s.0.iter().all(u8::is_ascii_digit)).then_some(s) }
    pub fn digits(&self) -> &[u8] { &self.0 }
}
impl Drop for Secret { fn drop(&mut self) { for b in &mut self.0 { unsafe { std::ptr::write_volatile(b, 0) } } } }
impl std::fmt::Debug for Secret { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str("…") } }

/// Places go from 0 to 1, across and down the upright screen.
#[derive(Debug)]
pub enum Order {
    Start, Quit, Sleep(oneshot::Sender<()>),
    /// Another iPhone in the place of this one.
    Another,
    /// A click on the locked iPhone.
    Unlock, Save(Secret), Forget,
    /// The saved passcode, where iOS asks for it outside its lock screen.
    Fill,
    /// Whether anybody can see the window, and over how many pixels it shows the picture.
    Watched(bool), Fits(i32, i32),
    Touch(f32, f32), Lift(f32, f32),
    /// The finger is there, and another one, further on, takes its place.
    Relay([f32; 4]),
    Edge(Side, f32, f32), EdgeLift(Side, f32, f32),
    Two([f32; 4]), TwoLift([f32; 4]),
    /// One with another one held, which is the first.
    Key(u16, bool), Chord(u16, u16), Press(Button), Turn(bool), Open(String),
    /// What the computer holds: to be pasted, or only to be there.
    Paste(Held), Copied(Held),
    Pull, Follow(bool), Light(u8), Call(Call),
    /// What the iPhone says of what plays.
    Player(Player),
    /// For the iPhone's photos.
    Photos(Vec<Photo>, oneshot::Sender<Sent>),
    /// Files of this computer, wherever each belongs; and no more of them.
    Send(Vec<PathBuf>), Enough,
    // Between the two halves of this side.
    Wake, Passcode(Secret), Answer(Secret),
}

#[derive(Debug)]
pub enum News {
    Status(Status), Passcode(Passcode), Locked(bool), Playing(bool),
    /// Whether the iPhone's sound is heard here, and not there.
    Here(bool),
    /// iOS asks for the passcode in an app, or doesn't any more.
    Prompt(bool),
    /// The iPhone's own pixels, its colour, and how far the app in front has
    /// turned, in quarters to the right.
    Screen(i32, i32), Colour(u32), Turned(u8),
    /// The picture is asked for in this size from now on, whatever pads it.
    Sized(i32, i32),
    Copied(Copied),
    /// A few words for the user.
    Say(&'static str),
    /// What becomes of the files that were sent.
    Parcel(Parcel),
    /// Everything was given back: the program can end.
    Gone,
    /// Whether the picture on show is what the iPhone shows now.
    Live(bool),
    /// The slider of its light is at the top of its screen until then.
    Top(Instant),
    // The desktop's part.
    Asked(Ask), Cards(Cards), Rounding(f32),
    /// Told by the desktop, and over when the session sees that it is.
    Call(Call),
    // Between the two halves of this side.
    Sound(Vec<u8>), Awake,
    /// Whether the iPhone heard the passcode that was typed. The window is only told when it didn't.
    Typed(bool),
    /// Something that was typed or pasted never got there. Whether an Enter waits for that
    /// to be seen.
    Missing(bool),
}

/// Reaches the window's thread, and wakes it.
#[derive(Clone)]
pub struct Tell(pub mpsc::Sender<News>, pub Bell);
impl Tell { pub fn say(&self, n: News) { let _ = self.0.send(n); self.1.ring() } }

pub type Orders = UnboundedSender<Order>;

pub struct Wishes { pub light: u8, pub follow: bool }

/// Starts the thread. The loudness is set from outside.
pub type Beside = Pin<Box<dyn Future<Output = ()> + Send>>;
pub fn start(tell: Tell, pictures: Pictures, sound: Sound, wishes: Wishes, more: impl FnOnce(&Orders) -> Vec<Beside>) -> Orders {
    let (to, orders) = unbounded_channel();
    let more = more(&to);
    std::thread::Builder::new().name("phone".into()).spawn(move || {
        crate::boost::join();
        let run = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
        // Nothing here leaves this thread.
        tokio::task::LocalSet::new().block_on(&run, async move {
            for m in more { tokio::task::spawn_local(m); }
            let (quiet, wanted) = unbounded_channel();
            tokio::task::spawn_local(bus::keep_quiet(wanted));
            let mut l = Life { tell, orders, pictures, sound, whose: Whose::default(), quiet, light: wishes.light, applied: None, follow: wishes.follow, watched: true, fits: Rc::default(), status: Status::Stopped, locked: false, call: Call::None, passcode: Passcode::Unknown, tried: false, unsure: false, opening: false, refused: None, deaf: false, opened: false, hole: Rc::default() };
            l.live().await;
        });
    }).expect("a thread");
    to
}

struct Life {
    tell: Tell, orders: UnboundedReceiver<Order>, pictures: Pictures, sound: Sound,
    whose: Whose, quiet: UnboundedSender<Iphone>,
    light: u8, applied: Option<u8>, follow: bool, watched: bool,
    /// Over how many pixels the picture is shown.
    fits: Rc<Cell<(i32, i32)>>,
    status: Status, locked: bool, call: Call, passcode: Passcode,
    /// The passcode was tried since the iPhone was last asked to open.
    tried: bool,
    /// The answer to it got lost with the rest: only the user can have it tried
    /// again.
    unsure: bool,
    /// On its way from the lock screen: one more click would only get in the way.
    opening: bool,
    refused: Option<tokio::time::Instant>,
    /// The last time it didn't hear it. The second time in a row, it isn't asked again.
    deaf: bool,
    /// It was found locked since the mirror opened, so it gets locked at the end.
    opened: bool,
    /// Whether something typed got lost.
    hole: Rc<Cell<Hole>>,
}

/// Why a session ended, when it wasn't for the iPhone.
enum End { Quit, Sleep(oneshot::Sender<()>), Another }

/// How long a lost iPhone is waited for.
const PATIENCE: Duration = Duration::from_secs(180);

impl Life {
    fn set(&mut self, s: Status) { if self.status != s { self.status = s; self.tell.say(News::Status(s)) } }
    fn set_passcode(&mut self, p: Passcode) { if self.passcode != p { self.passcode = p; self.tell.say(News::Passcode(p)) } }

    async fn live(&mut self) {
        let (mut go, mut lost, mut stumbles, mut another) = (false, None::<Instant>, 0, false);
        loop {
            // Nothing runs: it waits to be asked. An iPhone that wasn't there
            // may still show up, and is then taken at once.
            while !go {
                let missing = matches!(self.status, Status::Failed(Why::NotFound | Why::Lost)) && !fake::wanted();
                tokio::select! {
                    o = self.orders.recv() => match o {
                        Some(Order::Start | Order::Unlock) => go = true,
                        Some(Order::Another) => (go, another) = (true, true),
                        None => return,
                        Some(Order::Quit) => { another = false; self.over() }
                        Some(Order::Sleep(done)) => { if self.status != Status::Stopped { self.set(Status::Asleep) } let _ = done.send(()); }
                        Some(o) => self.note(&o),
                    },
                    _ = link::appears(), if missing => go = true,
                }
            }
            go = false;
            let (why, end) = if another { (Err(Why::Unpaired), None) } else { self.play(lost.is_some()).await };
            if self.sound.playing() { self.sound.stop(); self.tell.say(News::Playing(false)) }
            self.whose.away();
            self.settle();
            // The answer to the passcode got lost with the rest.
            if self.refused.take().is_some() { self.unsure = true }
            match end {
                Some(End::Quit) => { (lost, stumbles) = (None, 0); self.over(); continue }
                Some(End::Sleep(done)) => { (lost, stumbles) = (None, 0); self.set(Status::Asleep); let _ = done.send(()); continue }
                Some(End::Another) => { (lost, stumbles, another, go) = (None, 0, true, true); continue }
                None => {}
            }
            let mut why = why.err().unwrap_or(Why::Closed);
            if why == Why::Unpaired && (!fake::wanted() || fake::Wire::new().is_some()) {
                (lost, stumbles) = (None, 0);
                match self.meet(another).await {
                    // Kept, or given up: what there is opens.
                    Ok(None) => { (another, go) = (false, true); continue }
                    Ok(Some(End::Sleep(done))) => { self.set(Status::Asleep); let _ = done.send(()); continue }
                    Ok(Some(_)) => { another = false; self.over(); continue }
                    Err(w) => why = w,
                }
            }
            if self.status == Status::Ready { (lost, stumbles) = (None, 0) }
            if why == Why::Lost && lost.is_none() { lost = Some(Instant::now()) }
            let away = lost.is_some_and(|l| l.elapsed() < PATIENCE) && !matches!(why, Why::Unpaired | Why::Image | Why::NoImage | Why::Engine | Why::Stranger);
            // On an iPhone that was asleep, something may not be up yet: a start
            // that fails is made again before anybody hears of it.
            let stumbled = !away && self.status != Status::Ready && matches!(why, Why::Other | Why::Closed) && stumbles < 3;
            if away || stumbled {
                if away { self.set(Status::Returning) } else { stumbles += 1 }
                go = true;
                // Not at once: it may be the iPhone that restarts.
                let pause = tokio::time::Instant::now() + Duration::from_millis(if fake::wanted() { 1500 } else { 300 });
                loop {
                    tokio::select! {
                        _ = sleep_until(pause) => break,
                        o = self.orders.recv() => match o {
                            None => return,
                            Some(Order::Quit) => { (lost, stumbles, go) = (None, 0, false); self.over(); break }
                            Some(Order::Sleep(done)) => { (lost, stumbles, go) = (None, 0, false); self.set(Status::Asleep); let _ = done.send(()); break }
                            Some(Order::Start) => break,
                            Some(Order::Another) => { (lost, stumbles, another) = (None, 0, true); break }
                            Some(o) => { self.loses(&o); self.note(&o) }
                        }
                    }
                }
                continue;
            }
            (lost, stumbles) = (None, 0);
            self.set(Status::Failed(why));
        }
    }

    /// Meets an iPhone, over its cable. Ends with why it couldn't, or with what the user
    /// wanted instead.
    async fn meet(&mut self, another: bool) -> Result<Option<End>, Why> {
        // With nothing to go back to, there is nothing to choose.
        let another = another && link::is_paired();
        let (say, mut steps) = unbounded_channel();
        let mut met: Pin<Box<dyn Future<Output = Result<(), Why>>>> = Box::pin(async move { match fake::Wire::new() { Some(w) => greet(w, say).await, None => greet(pair::Usb::default(), say).await } });
        loop {
            tokio::select! {
                biased;
                Some(step) = steps.recv() => {
                    self.set(Status::Pairing { step, another });
                    // What was known of the one before says nothing of this one.
                    if step == Step::Done { (self.unsure, self.opened) = (false, false); self.set_passcode(Passcode::Unknown) }
                }
                o = self.orders.recv() => match o {
                    None | Some(Order::Quit) => return Ok(Some(End::Quit)),
                    Some(Order::Sleep(done)) => return Ok(Some(End::Sleep(done))),
                    Some(Order::Start) if another => return Ok(None),
                    Some(o) => self.note(&o),
                },
                r = &mut met => return r.map(|_| None),
            }
        }
    }

    /// The mirror is closed. It may be opened again before the program ends, with
    /// a window that is seen.
    fn over(&mut self) { (self.opened, self.watched) = (false, true); self.hole.set(Hole::None); self.set(Status::Stopped); self.tell.say(News::Gone) }

    /// It isn't there yet to hear it, or not any more. Only the rest of what is typed would be
    /// there once it is.
    fn loses(&self, o: &Order) { if !matches!(self.status, Status::Stopped | Status::Pairing { .. } | Status::Asleep | Status::Failed(_)) && session::typed(o) { self.hole.set(Hole::open()) } }

    /// Has the iPhone keep quiet, or not, as its sound is heard here or there.
    fn settle(&mut self) { if let Some(w) = self.whose.news() { self.tell.say(News::Here(self.whose.here)); let _ = self.quiet.send(w); } }

    /// What is only a wish is kept for when the iPhone is there.
    fn note(&mut self, o: &Order) {
        match o {
            Order::Player(p) => { self.whose.player(*p); self.settle() }
            Order::Light(l) => self.light = *l, Order::Follow(f) => self.follow = *f, Order::Watched(w) => self.watched = *w, Order::Fits(w, h) => self.fits.set((*w, *h)),
            Order::Call(c) if *c != self.call => {
                self.call = *c;
                // It came over the passcode, which went nowhere.
                if *c != Call::None && self.opening { (self.refused, self.opening, self.tried) = (None, false, false) }
                self.tell.say(News::Call(*c));
            }
            _ => {}
        }
    }

    /// One session, from the search to its end.
    async fn play(&mut self, again: bool) -> (Result<(), Why>, Option<End>) {
        let (to, orders) = unbounded_channel();
        let (say, mut news) = unbounded_channel();
        self.tried = std::mem::take(&mut self.unsure);
        self.opening = false;
        self.applied = None;
        if std::mem::take(&mut self.locked) { self.tell.say(News::Locked(false)) }
        if !again { self.set(Status::Searching) }
        let _ = to.send(Order::Watched(self.watched));
        let _ = to.send(Order::Call(self.call));
        self.dim(&to);
        self.pictures.anew();
        let mut run: Pin<Box<dyn Future<Output = Result<(), Why>>>> = if fake::wanted() { Box::pin(fake::run(orders, say, self.pictures.clone())) } else { Box::pin(whatever(session::run(orders, say, self.pictures.clone(), self.opened, self.hole.clone(), self.fits.clone()))) };
        let (found, mut secrets) = unbounded_channel::<Option<Secret>>();
        let (kept, mut saved) = unbounded_channel::<bool>();
        let (brought, mut fills) = unbounded_channel::<Option<Secret>>();
        loop {
            let refused = self.refused;
            tokio::select! {
                biased;
                o = self.orders.recv() => match o {
                    None | Some(Order::Quit) => return (self.leave(&to, &mut run).await, Some(End::Quit)),
                    Some(Order::Sleep(done)) => return (self.leave(&to, &mut run).await, Some(End::Sleep(done))),
                    // Seen at once, while the iPhone gets its light and its lock back.
                    Some(Order::Another) => { self.tell.say(News::Status(Status::Pairing { step: Step::Cable, another: true })); return (self.leave(&to, &mut run).await, Some(End::Another)) }
                    Some(Order::Start) => {}
                    Some(Order::Save(s)) => { let kept = kept.clone(); tokio::task::spawn_local(async move { let _ = kept.send(store(s).await); }); }
                    Some(Order::Forget) => { tokio::task::spawn_local(async { tool(&["clear"], None).await; }); self.set_passcode(Passcode::No) }
                    Some(Order::Unlock) => if self.locked { self.wake(&to) },
                    Some(Order::Fill) => if self.status == Status::Ready && !self.locked { fetch(&brought) },
                    Some(o) => {
                        self.note(&o);
                        if session::acts(&o) && !self.locked { self.whose.hand(Instant::now()) }
                        // Its notification service may have started again since.
                        if matches!(o, Order::Call(_)) && self.whose.told() != Iphone::Plays { let _ = self.quiet.send(self.whose.told()); }
                        match o {
                            Order::Light(_) => self.dim(&to),
                            Order::Follow(true) => self.share(&to),
                            Order::Player(_) => {}
                            // Only once it is there to hear it.
                            o if self.status == Status::Ready || matches!(o, Order::Watched(_) | Order::Call(_) | Order::Fits(..)) => if let Err(e) = to.send(o) { self.loses(&e.0) },
                            o => self.loses(&o),
                        }
                    }
                },
                n = news.recv() => match n {
                    Some(News::Sound(p)) => {
                        let (whose, calls) = (&mut self.whose, self.call != Call::None);
                        if self.sound.push(&p, |heard| if calls { whose.away(); false } else { whose.sound(heard, Instant::now()) }) { self.tell.say(News::Playing(self.sound.playing())) }
                        self.settle();
                    }
                    Some(News::Status(s)) => {
                        if s != Status::Searching || !again { self.set(s) }
                        if s == Status::Ready {
                            if self.hole.get().is_open() { self.tell.say(News::Missing(false)) }
                            self.share(&to);
                            self.enter(&found);
                        }
                    }
                    Some(News::Locked(l)) => {
                        if l { self.opened = true } else { (self.refused, self.opening, self.deaf) = (None, false, false) }
                        if self.locked != l { self.locked = l; self.tell.say(News::Locked(l)); self.share(&to) }
                    }
                    // Seen by the session: its service can't know, and is told.
                    Some(News::Call(c)) => { self.note(&Order::Call(c)); let _ = to.send(Order::Call(c)); tokio::task::spawn_local(bus::call_over()); }
                    Some(News::Awake) => { self.opening = false; self.enter(&found) }
                    // Heard, it opens within a second. Otherwise the passcode isn't to blame, but
                    // it could still be wrong, and heard without being seen: twice at the most.
                    Some(News::Typed(heard)) => if self.locked && self.opening {
                        if heard || std::mem::replace(&mut self.deaf, true) { self.refused = Some(tokio::time::Instant::now() + Duration::from_secs(4)) }
                        else { (self.refused, self.opening) = (None, false); self.tell.say(News::Typed(false)) }
                    },
                    Some(n) => self.tell.say(n),
                    None => return ((&mut run).await, None),
                },
                Some(s) = secrets.recv() => {
                    self.set_passcode(if s.is_some() { Passcode::Yes } else { Passcode::No });
                    if let Some(s) = s && self.locked {
                        let _ = to.send(Order::Passcode(s));
                        // Whether it was heard is told before.
                        self.refused = Some(tokio::time::Instant::now() + Duration::from_secs(15));
                    } else { self.opening = false }
                }
                Some(s) = fills.recv() => {
                    self.set_passcode(if s.is_some() { Passcode::Yes } else { Passcode::No });
                    match s { Some(s) => { let _ = to.send(Order::Answer(s)); } None => self.tell.say(News::Say(T("No passcode is saved. Lock the iPhone from here once to save it."))) }
                }
                Some(ok) = saved.recv() => {
                    self.set_passcode(if ok { Passcode::Yes } else { Passcode::Unsaved });
                    if ok && self.locked { self.wake(&to) }
                }
                // Trying again by itself could block the iPhone, which counts
                // wrong passcodes.
                _ = sleep_until(refused.unwrap_or_else(|| tokio::time::Instant::now() + PATIENCE)), if refused.is_some() => { (self.refused, self.opening) = (None, false); if self.locked { self.set_passcode(Passcode::Wrong) } }
                r = &mut run => {
                    // What it still had to say comes first.
                    while let Ok(n) = news.try_recv() { match n { News::Sound(_) | News::Awake | News::Typed(_) => {} News::Status(s) => self.set(s), News::Locked(l) => { self.locked = l; self.tell.say(News::Locked(l)) } n => self.tell.say(n) } }
                    return (r, None)
                }
            }
        }
    }

    /// The saved passcode, once.
    fn enter(&mut self, found: &UnboundedSender<Option<Secret>>) {
        if !self.locked || self.tried || self.passcode == Passcode::Wrong || self.call != Call::None { return }
        (self.tried, self.opening) = (true, true);
        fetch(found);
    }

    /// The user wants it open.
    fn wake(&mut self, to: &UnboundedSender<Order>) {
        self.tried = false;
        if !std::mem::replace(&mut self.opening, true) { let _ = to.send(Order::Wake); }
    }

    /// Only an open iPhone shares what is copied. One that is locked would have
    /// its passcode wait for it.
    fn share(&self, to: &UnboundedSender<Order>) { if self.follow && !self.locked && self.status == Status::Ready { let _ = to.send(Order::Follow(true)); } }

    /// Ends a session: the iPhone gets its light and its lock back, but isn't
    /// waited for forever. One that is still looked for has nothing to get back,
    /// unless it was lost on the way.
    async fn leave(&self, to: &UnboundedSender<Order>, run: &mut Pin<Box<dyn Future<Output = Result<(), Why>>>>) -> Result<(), Why> {
        if matches!(self.status, Status::Searching | Status::Preparing | Status::Held) || self.status == Status::Returning && !self.opened && !session::dimmed() { return Ok(()) }
        let _ = to.send(Order::Quit);
        tokio::time::timeout(Duration::from_secs(7), run).await.unwrap_or(Ok(()))
    }

    fn dim(&mut self, to: &UnboundedSender<Order>) {
        if self.applied == Some(self.light) { return }
        self.applied = Some(self.light);
        let _ = to.send(Order::Light(self.light));
    }
}

/// What there was is only replaced once the new one has worked.
async fn greet(mut c: impl Cable, say: UnboundedSender<Step>) -> Result<(), Why> {
    let met = pair::meet(&mut c, |s| { let _ = say.send(s); }).await?;
    // The passcode was the other one's.
    if pair::store(&met).map_err(|e| { eprintln!("omaphone: {e}"); Why::Other })? { tool(&["clear"], None).await; }
    let _ = say.send(Step::Done);
    // Long enough to be read.
    tokio::time::sleep(Duration::from_secs(3)).await;
    Ok(())
}

/// The passcode the keyring has, if any.
fn fetch(to: &UnboundedSender<Option<Secret>>) {
    let to = to.clone();
    tokio::task::spawn_local(async move { let _ = to.send(tool(&["lookup"], None).await.and_then(|mut d| { while d.last().is_some_and(u8::is_ascii_whitespace) { d.pop(); } Secret::new(d) })); });
}

/// A mistake in there must not leave a dead picture behind: it is looked for
/// again, as when the iPhone gets lost.
async fn whatever(session: impl Future<Output = Result<(), Why>>) -> Result<(), Why> { futures_util::FutureExt::catch_unwind(std::panic::AssertUnwindSafe(session)).await.unwrap_or(Err(Why::Lost)) }

/// The desktop's keyring, through its own tool. `None` when it says no.
async fn tool(arguments: &[&str], input: Option<&[u8]>) -> Option<Vec<u8>> {
    use std::process::Stdio;
    let mut c = tokio::process::Command::new(std::env::var_os("OMAPHONE_SECRET_TOOL").unwrap_or_else(|| "secret-tool".into()));
    c.args(arguments).args(["application", "omaphone", "secret", "passcode"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut c = c.spawn().ok()?;
    let mut to = c.stdin.take()?;
    if let Some(i) = input { let _ = to.write_all(i).await; }
    drop(to);
    let o = c.wait_with_output().await.ok()?;
    o.status.success().then_some(o.stdout)
}
async fn store(s: Secret) -> bool { tool(&["store", "--collection=/org/freedesktop/secrets/collection/login", "--label=Omaphone"], Some(s.digits())).await.is_some() }

/// An app's identifier, as the iPhone writes them.
pub fn is_app(app: &str) -> bool { (3..=155).contains(&app.len()) && app.starts_with(|c: char| c.is_ascii_alphanumeric()) && app.chars().all(|c| c.is_ascii_alphanumeric() || ".-".contains(c)) }
