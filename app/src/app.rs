//! The mirror's window: what comes in, what is decided, what is shown.
use std::{collections::BTreeMap, path::PathBuf, sync::{Arc, mpsc::{self, Receiver}}, time::Instant};

use tokio::sync::{mpsc::UnboundedSender, watch};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape;

use crate::{
    boost, bus::{Ask, Leaving, State, Wish}, coded::Times, decoder::{Picture, Unseen}, draw::{Alarm, CUBIC, Draw, Ease, Pen, Rect, Rgb, rect}, files, focus, gl::Screen, glass::{Glass, Out}, keys, lid::{self, Lid}, mark, pace::{self, Pace},
    paint::{self, Box4, Paint, Stage, Waves}, phone::{Button, Call, Cards, Copied, Held, News, Order, Orders, Passcode, Status}, sound::Volume,
    theme::{FRAMES, Places, Settings, Theme, Watch, Words}, typist, ui::{ABOVE, Action, Arrival, Do, Island, Offer, Parcel, Sheet, T, View}, window::{self, Bell, Event, Mods, Window},
};

pub type Frame = (Arc<Picture>, Vec<Box4>, Times);

/// The threads and the desktop, which outlive the window.
pub struct Links { pub news: Receiver<News>, pub frames: Receiver<Frame>, pub bell: Bell, pub orders: Orders, pub wishes: UnboundedSender<Wish>, pub state: watch::Sender<State>, pub volume: Volume, pub leaving: Leaving, pub places: Places, pub path: PathBuf }

/// What is only told when it changes: whether the passcode is saved, and whether
/// the iPhone's notifications come here.
pub type Known = (Passcode, Cards);

/// What the pointer is on.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Where { Corner(bool, bool), Island, Sheet, Beside, Retry, Offer, Parcel, Glass, Side(usize), Metal }

const SIDES: [Action; 5] = [Action::Settings, Action::VolumeUp, Action::VolumeDown, Action::Lock, Action::Camera];
const STEPS: [f32; 7] = [520.0, 620.0, 720.0, 820.0, 920.0, 1040.0, 1180.0];
/// How dark a picture gets that isn't what the iPhone shows now, and what is said then;
/// and after how long, in milliseconds: most of the time it is back before.
const DIM: f32 = 0.55;
const STILL: &str = T("The picture stands still. Nothing is clicked until it is back.");
/// Something typed or pasted never got there. The second is for the Enter that waits.
const MISSING: [&str; 2] = [T("Part of it got lost on the way. Read it again before you send it."), T("Part of it is missing. Read it again, then press Enter once more.")];
const SOON: u64 = 800;
/// How long a page goes on by itself, at the most, once it was pushed.
const GLIDE: std::time::Duration = std::time::Duration::from_secs(4);

/// In the trials, whether each picture is shown as soon as it is there.
fn hasty() -> bool { #[cfg(feature = "trial")] { crate::trial::hasty() } #[cfg(not(feature = "trial"))] { false } }

pub struct App<'a> {
    links: &'a Links,
    // In this order: what is drawn with goes before what it is drawn on.
    paint: Paint, draw: Draw, screen: Screen, w: Window,
    watch: Watch, reread: Alarm, theme: Theme, words: Words,
    settings: Settings, save: Alarm,

    /// Whether the picture on show is what the iPhone shows now: nothing touches it
    /// otherwise. When to say so, and how much of the dark lies over it.
    live: bool, still: Alarm, veil: Ease,
    /// To be said once it can be seen: something typed got lost, and whether an Enter waits.
    missing: Option<bool>,
    /// Clicks on the iPhone since its picture last changed, when to conclude
    /// from them, and when it was said.
    idle: u32, deaf: Alarm, warned: Option<Instant>,
    status: Status, locked: bool, by_hand: bool, picture: bool, open: bool, reveal: Alarm,
    passcode: Passcode, playing: bool, here: bool, cards: Cards, resting: bool,
    /// The iPhone rings, or somebody talks on it.
    call: bool,
    /// How the app in front lies, how many quarters it was turned from here,
    /// and when it is clear that it won't.
    lies: u8, quarters: i32, refused: Alarm,
    wanted: Option<String>,
    /// Those that are down here, and what went to the iPhone for each; and whether something
    /// was copied here that the iPhone doesn't know of.
    keys: BTreeMap<u32, u16>, mods: Mods, copied: Alarm, untold: bool,
    /// Where the pointer is, when it is in the window.
    at: (f32, f32), inside: bool,

    /// The iPhone's own pixels.
    pixels: (i32, i32),
    /// The only size allowed, for a moment.
    held: Option<(i32, i32)>, release: Alarm, remember: Alarm,
    stage: Stage, phone: Rect, unit: f32, above: f32,
    /// The size the picture was last said to be wanted in.
    comes: Option<(i32, i32)>,

    island: Island, sheet: Sheet, arrival: Arrival, offer: Offer, glass: Glass,
    /// What is dropped here: what the desktop lists of it, and what the iPhone isn't there for yet.
    parcel: Parcel, drops: (mpsc::Sender<Vec<PathBuf>>, Receiver<Vec<PathBuf>>), later: Vec<PathBuf>,
    grab: Option<Where>, sides: [Ease; 5],
    /// While fingers are at it, and as long as the page goes on by itself; and when
    /// they last were.
    hurry: Alarm, touched: Option<Instant>,
    /// Whether anybody sees it, and when to make sure of it.
    hidden: bool, late: bool, look: Alarm, cover: Cover,
    dirty: bool, everything: bool, changed: Vec<Box4>,
    /// The pictures that wait for their turn of the screen; the one that is about to
    /// be shown; and those the screen has yet to tell of.
    pace: Pace<Frame>, unseen: Unseen, fresh: Option<(pace::Ns, Times)>, shown: std::collections::VecDeque<(pace::Ns, Times)>,
    /// What keeps the slider of the iPhone's light out of sight.
    lid: Lid,
    /// The screen of the arrival, and whether it was there last time.
    waves: Option<Waves>, waved: bool,
    pub closed: bool,
    #[cfg(test)]
    shot: Option<PathBuf>,
    #[cfg(test)]
    proves: bool,
    #[cfg(test)]
    proved: Vec<(usize, u8, Box4)>,
    #[cfg(test)]
    seen: Vec<(pace::Ns, pace::Ns)>,
    /// For each picture that was drawn, how much of its top is red.
    #[cfg(test)]
    reds: Option<Vec<usize>>,
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;

fn finish(name: &str, colour: u32, accent: Rgb) -> [Rgb; 3] {
    let c = |v: u32| [(v >> 16) as f32 / 255.0, (v >> 8 & 255) as f32 / 255.0, (v & 255) as f32 / 255.0];
    let name = if name != "auto" { name } else { match colour { 1 => "black", 3 => "gold", 5 => "natural", 8 => "orange", 9 => "blue", _ => "silver" } };
    match name {
        "black" => [0x3B3C40, 0x77797F, 0x17181A].map(c), "blue" => [0x3B4463, 0x8390B8, 0x1A1F33].map(c), "orange" => [0xDF7A35, 0xFFBD8A, 0x8F4314].map(c),
        "gold" => [0xD9C3A0, 0xF8ECD6, 0x96805C].map(c), "natural" => [0xAAA49B, 0xDCD7CF, 0x6C6760].map(c),
        "theme" => [accent, accent.map(|v| v + (1.0 - v) * 0.42), accent.map(|v| v / 2.1)],
        _ => [0xC6C8CD, 0xF7F8FA, 0x85888F].map(c),
    }
}

/// The size the picture had better come in when it is shown over so many of the window's
/// pixels, for an iPhone with that many: as sharp, it costs less, and shows sooner. None,
/// or zeros, when that is nearly all of them; and never less than a third.
fn comes(shown: (i32, i32), pixels: (i32, i32)) -> (i32, i32) {
    if shown.0 * 10 >= pixels.0 * 9 { (0, 0) } else { (shown.0.max(pixels.0 / 3), shown.1.max(pixels.1 / 3)) }
}

impl<'a> App<'a> {
    /// `known` is what the window before this one was told, and this one won't be.
    pub fn open(links: &'a Links, pen: Pen, wanted: Option<String>, known: Known) -> Result<Self, String> {
        let settings = Settings::read(&links.path);
        let framed = settings.frame != "none";
        let shape = Body::new(settings.pixels, framed);
        let (height, pixels) = (settings.height, settings.pixels);
        let w = Window::open("omaphone", "Omaphone", |room| shape.window(height.min(shape.longest(room, false)).round(), false))?;
        let size = w.way.size;
        w.limits(size, size);
        let (display, surface) = w.raw();
        let (pw, ph) = w.pixels();
        let screen = Screen::new(display, surface, pw, ph)?;
        let (theme, words) = (Theme::read(&links.places, 0.0), Words::read(&links.places));
        let _ = links.wishes.send(Wish::Rounding);
        let mut app = Self {
            links, w, screen, paint: Paint::new(), draw: Draw::new(pen), watch: Watch::new(links.places.clone()), reread: Alarm::default(), theme, words, settings, save: Alarm::default(),
            status: Status::Searching, live: true, still: Alarm::default(), veil: Ease::new(0.0), missing: None, idle: 0, deaf: Alarm::default(), warned: None, locked: false, by_hand: false, picture: false, open: false, reveal: Alarm::default(), passcode: known.0, playing: false, here: false, cards: known.1, resting: false, call: false,
            lies: 0, quarters: 0, refused: Alarm::default(), wanted, keys: BTreeMap::new(), mods: Mods::default(), copied: Alarm::default(), untold: false, at: (0.0, 0.0), inside: false, pixels, held: Some(size), release: Alarm::default(), remember: Alarm::default(),
            stage: Stage::default(), phone: Rect::default(), unit: 1.0, above: 0.0, comes: None, island: Island::default(), sheet: Sheet::default(), arrival: Arrival::default(), offer: Offer::default(), glass: Glass::default(), parcel: Parcel::default(), drops: mpsc::channel(), later: Vec::new(), grab: None, sides: [Ease::new(0.0); 5], hurry: Alarm::default(), touched: None, hidden: false, late: false, look: Alarm::default(), cover: Cover::default(),
            dirty: true, everything: true, changed: Vec::new(), pace: Pace::new(pace::RULES, pace::CLOSE), unseen: Unseen::default(), fresh: None, shown: Default::default(), lid: Lid::default(), waves: None, waved: false, closed: false,
            #[cfg(test)]
            shot: None,
            #[cfg(test)]
            proves: false,
            #[cfg(test)]
            proved: Vec::new(),
            #[cfg(test)]
            seen: Vec::new(),
            #[cfg(test)]
            reds: None,
        };
        app.w.way.drag.takes = true;
        app.release.set(300);
        app.dress();
        app.place();
        Ok(app)
    }

    fn send(&self, o: Order) { let _ = self.links.orders.send(o); }
    fn wish(&self, w: Wish) { let _ = self.links.wishes.send(w); }
    fn shape(&self) -> Body { Body::new(self.pixels, self.settings.frame != "none") }
    fn turn(&self) -> u8 { if self.open { self.lies } else { 0 } }
    fn turned(&self) -> bool { self.turn() % 2 == 1 }
    /// How long the iPhone is in the window, and the longest it can be.
    fn length(&self) -> f32 { let (w, h) = self.w.way.size; if self.turned() { w as f32 } else { h as f32 - self.shape().above(w as f32) } }
    fn tallest(&self) -> f32 { self.shape().longest(self.w.room(), self.turned()) }

    /// Where everything is, for this size of the window.
    fn place(&mut self) {
        let (shape, turn, window) = (self.shape(), self.turn(), self.w.pixels());
        let scale = self.w.way.scale as f32 / 120.0;
        let above = (if turn % 2 == 1 { window.1 as f32 * ABOVE / (shape.wide() + ABOVE) } else { shape.above(window.0 as f32) }).round() as i32;
        let (w, h) = { let h = window.1 - above; if turn % 2 == 1 { (h, window.0) } else { (window.0, h) } };
        let unit = w as f32 / shape.wide();
        // The picture starts on a whole pixel, or it would blur.
        let (x, y) = ((shape.side * unit).round() as i32, (shape.end * unit).round() as i32);
        let stage = Stage { window, above, turn, unit, picture: [x, y, w - 2 * x, h - 2 * y], framed: shape.side > 0.0, round: paint::make(self.pixels).1, long: shape.whole() / (956.0 + 2.0 * shape.end) };
        (self.unit, self.above) = (unit / scale, above as f32 / scale);
        self.phone = { let [x, y, w, h] = stage.out(stage.picture).map(|v| v as f32 / scale); rect(x, y, w, h) };
        if stage != self.stage { mark!("GLASS {:.1} {:.1} {:.1} {:.1}", self.phone.x, self.phone.y, self.phone.w, self.phone.h); self.stage = stage; self.everything = true; self.dirty = true }
        let comes = comes((self.stage.picture[2], self.stage.picture[3]), self.pixels);
        if self.comes != Some(comes) { self.comes = Some(comes); self.send(Order::Fits(comes.0, comes.1)) }
        self.paint.screen(self.pixels);
        (self.glass.size, self.glass.unit, self.glass.turn, self.glass.speed) = ((self.phone.w, self.phone.h), self.unit, turn, self.settings.speed);
        self.screen.resize(window.0, window.1);
    }
    fn dress(&mut self) { let m = finish(&self.settings.frame, self.settings.colour, self.theme.accent()); if self.paint.dress(m) { self.everything = true } }

    /// A window that resizes itself isn't believed: the window manager puts its
    /// own size back at the next move. It does follow the limits a window sets,
    /// so the new size is, for a moment, the only one allowed.
    fn resize(&mut self, h: f32) -> f32 {
        let long = h.min(self.tallest()).max(390.0).round();
        let size = self.shape().window(long, self.turned());
        self.held = Some(size);
        self.w.limits(size, size);
        self.w.resize(size);
        self.release.set(300);
        long
    }
    fn set_height(&mut self, h: f32) { let long = self.resize(h); self.keep(|c| c.height = long.clamp(360.0, 2868.0)) }
    fn step(&mut self, up: bool) {
        let now = self.length();
        let next = if up { STEPS.iter().find(|s| **s > now + 4.0).copied().unwrap_or(self.tallest()) } else { STEPS.iter().rev().find(|s| **s < now - 4.0).copied().unwrap_or(STEPS[0]) };
        self.set_height(next)
    }
    /// Remembers a choice. The disk only hears of the last one.
    fn keep(&mut self, change: impl FnOnce(&mut Settings)) { let was = self.settings.clone(); change(&mut self.settings); if was != self.settings { self.dirty = true; if !self.save.on() { self.save.set(600) } } }

    fn quarter(&mut self, left: bool) { self.quarters += if left { 1 } else { -1 }; self.send(Order::Turn(left)); if self.quarters != 0 { self.refused.set(1800) } }

    fn act(&mut self, a: Action) {
        match a {
            Action::Close => self.closed = true,
            Action::Smaller => self.step(false), Action::Larger => self.step(true),
            Action::Settings => self.with(|s, v, out| s.toggle(false, v, out)),
            Action::Bell => self.with(|s, v, out| s.toggle(true, v, out)),
            Action::Center => self.open_app(focus::LIST.into()),
            Action::Apps => self.open_app(focus::APPS.into()),
            Action::Mute => self.apply(Do::Mute),
            Action::Turn => self.quarter(self.quarters <= 0),
            Action::Camera => self.open_app("com.apple.camera".into()),
            Action::Lock => { self.resting = true; self.send(Order::Press(Button::Lock)) }
            Action::Home => self.send(Order::Press(Button::Home)),
            // What is heard is what they change, as on the iPhone.
            Action::VolumeUp | Action::VolumeDown if self.here => self.apply(Do::Volume((self.settings.loud() + if a == Action::VolumeUp { 0.0625 } else { -0.0625 }).clamp(0.0, 1.0))),
            Action::VolumeUp => self.send(Order::Press(Button::VolumeUp)), Action::VolumeDown => self.send(Order::Press(Button::VolumeDown)),
        }
        self.dirty = true;
    }
    fn open_app(&mut self, app: String) { if self.status == Status::Ready && !self.locked && self.live { self.send(Order::Open(app)) } else { self.wanted = Some(app) } }

    fn view(&self) -> View<'_> { View { now: Instant::now(), theme: &self.theme, words: &self.words, settings: &self.settings, phone: self.phone, unit: self.unit, above: self.above, turned: self.turned(), length: self.length(), longest: self.tallest(), status: self.status, open: self.open, locked: self.shut(), resting: self.resting, passcode: self.passcode, cards: self.cards } }
    /// Lets the settings do something, and does what they ask.
    fn with(&mut self, f: impl FnOnce(&mut Sheet, &View, &mut Vec<Do>)) {
        let (mut sheet, mut out) = (std::mem::take(&mut self.sheet), Vec::new());
        f(&mut sheet, &self.view(), &mut out);
        self.sheet = sheet;
        self.dirty = true;
        for d in out { self.apply(d) }
    }
    fn apply(&mut self, d: Do) {
        match d {
            Do::Volume(v) => { self.keep(|s| (s.volume, s.muted) = (v, false)); self.links.volume.set(v) }
            // Back to how loud it was, unless that was nothing.
            Do::Mute => {
                self.keep(|s| { s.muted = s.loud() > 0.0; if !s.muted && s.volume <= 0.0 { s.volume = 1.0 } });
                self.links.volume.set(self.settings.loud());
            }
            Do::Light(l) => { self.send(Order::Light(l)); self.keep(|s| s.light = l) }
            Do::Speed(v) => { self.glass.speed = v; self.keep(|s| s.speed = v) }
            Do::Clipboard(on) => { self.send(Order::Follow(on)); self.keep(|s| s.clipboard = on); self.share() }
            Do::Cards => { let on = self.cards == Cards::Off; self.wish(Wish::Cards(on)); self.cards = if on { Cards::On } else { Cards::Off } }
            Do::Modes => self.open_app(focus::NAME.into()),
            Do::Frame(i) => {
                // The screen keeps its size as the iPhone's body comes and goes.
                let (was, long) = (self.shape().whole(), self.length());
                self.keep(|s| s.frame = FRAMES[i].into());
                self.dress();
                let now = self.shape().whole();
                if was != now { self.set_height(long * now / was) }
            }
            Do::Height(h) => self.set_height(h),
            Do::Save(s) => self.send(Order::Save(s)),
            Do::Forget => self.send(Order::Forget),
            Do::ShowLocked => { self.by_hand = true; self.reopen() }
            Do::Another => { self.resting = false; self.send(Order::Another) }
        }
    }

    /// Locked, and with no call to see to: that one can be answered as it is.
    fn shut(&self) -> bool { self.locked && !self.call }
    /// The iPhone's picture shows when there is one, and it is unlocked or was
    /// asked for as it is.
    fn reopen(&mut self) {
        let now = Instant::now();
        let mut open = self.status == Status::Ready && self.picture && (!self.shut() || self.by_hand) && !self.reveal.on();
        // A call, or the iPhone as it is, can't wait.
        if open && !self.open && !self.call && !self.by_hand && let Some(until) = self.lid.holds(now) { self.reveal.0 = Some(until); open = false }
        if self.status != Status::Ready || self.shut() { self.lid.opens(false, now) }
        if open != self.open {
            mark!("OPEN {open}");
            self.lid.opens(open, now);
            self.open = open;
            self.everything = true;
            self.dirty = true;
            let turned = self.stage.turn % 2;
            if !open { self.leave_glass() }
            if self.turn() % 2 != turned { self.resize(self.settings.height); }
            self.place();
        }
        if self.status == Status::Ready && !self.locked && self.live && let Some(app) = self.wanted.take() { self.send(Order::Open(app)) }
    }
    /// What the hand did until now was meant for what it saw. From here on no finger
    /// reaches the iPhone until its picture is back, and what is typed waits for that.
    fn lives(&mut self, live: bool) {
        if live == self.live { return }
        mark!("LIVES {live}");
        self.live = live;
        if live {
            self.still.stop();
            self.island.unsay(STILL);
            self.veil.go(0.0, 160, CUBIC, Instant::now());
            return self.reopen();
        }
        self.leave_glass();
        if self.grab == Some(Where::Glass) { self.grab = None }
        self.idle = 0;
        self.deaf.stop();
        if !self.hidden { self.still.set(SOON) }
    }

    fn hear(&mut self, n: News) {
        self.dirty = true;
        match n {
            News::Status(s) => {
                self.status = s;
                self.idle = 0;
                self.offer.on = false;
                self.deaf.stop();
                if s != Status::Ready { self.quarters = 0; self.refused.stop() }
                if matches!(s, Status::Searching | Status::Pairing { .. } | Status::Returning | Status::Asleep | Status::Stopped | Status::Failed(_)) { self.picture = false; self.lies = 0; self.release_keys(); self.leave_glass(); self.lives(true); self.veil.put(0.0) }
                self.reopen();
                self.share();
                self.parcels();
            }
            News::Locked(l) => {
                if l == self.locked { return }
                (self.locked, self.by_hand) = (l, false);
                // Locked while it was there, whoever did it: nothing opens it before a click.
                if l { self.resting = self.status == Status::Ready; self.release_keys(); self.leave_glass(); self.offer.on = false } else { self.resting = false; if !self.open { self.reveal.set(260) } }
                self.reopen();
                self.share();
            }
            News::Top(until) => { self.lid.until(until); self.cover_top() }
            News::Live(l) => self.lives(l),
            News::Passcode(p) => self.passcode = p,
            News::Prompt(on) => { mark!("OFFER {on}"); self.offer.on = on }
            News::Playing(p) => self.playing = p,
            News::Here(h) => self.here = h,
            News::Screen(w, h) => if w >= 300 && h >= 300 && (w, h) != self.pixels { self.pixels = (w, h); self.keep(|s| s.pixels = (w, h)); self.resize(self.settings.height); self.place() },
            News::Sized(w, h) => self.paint.sent((w, h)),
            // Worn from the start the next time.
            News::Colour(c) => { self.keep(|s| s.colour = c); self.dress() }
            News::Turned(q) => if q != self.lies {
                let was = self.turned();
                self.lies = q;
                self.uncover_top();
                if self.turned() != was { self.resize(self.settings.height); }
                self.leave_glass();
                self.place();
            },
            // Wherever the user is now: what they copied there is wanted here.
            News::Copied(c) => if self.settings.clipboard && !self.locked { match c { Copied::Text(t) => self.w.fill_board(true, t.into_bytes()), Copied::Png(p) => self.w.fill_board(false, p) } },
            News::Cards(c) => { mark!("CARDS {c:?}"); self.cards = c }
            News::Call(c) => {
                // It was opened for the call: once that is over, it waits.
                if self.call && c == Call::None && self.locked { self.resting = true; self.leave_glass() }
                self.call = c != Call::None;
                self.reopen();
            }
            News::Say(words) => self.island.say(words),
            News::Parcel(p) => self.parcel.say(p),
            News::Rounding(r) => if r != self.theme.radius { self.theme.radius = r },
            News::Asked(a) => match a {
                Ask::Show => self.wish(Wish::GoToMirror),
                #[cfg(feature = "trial")]
                Ask::Open(app) if app.starts_with("trial.swipe.") => self.trial_swipe(&app["trial.swipe.".len()..]),
                #[cfg(feature = "trial")]
                Ask::Open(app) if app == "trial.record" => { crate::trial::record(); for w in [false, true] { self.send(Order::Watched(w)) } }
                Ask::Open(app) => { self.open_app(app); self.wish(Wish::GoToMirror); if matches!(self.status, Status::Asleep | Status::Failed(_)) { self.send(Order::Start) } }
                Ask::Close | Ask::Toggle => self.closed = true,
                Ask::Mute(on) => if on == (self.settings.loud() > 0.0) { self.apply(Do::Mute) },
                Ask::Volume(v) => self.apply(Do::Volume(v)), Ask::Light(l) => self.apply(Do::Light(l)), Ask::Clipboard(on) => self.apply(Do::Clipboard(on)), Ask::Size(h) => self.set_height(h),
            },
            // It waits for a click, as when it was locked from here.
            News::Typed(heard) => if !heard && self.locked { self.resting = true; self.island.say(T("The iPhone didn't react. Click to try again.")) },
            News::Missing(enter) => self.missing = Some(enter),
            News::Gone | News::Sound(_) | News::Awake => {}
        }
    }

    /// What was dropped goes as soon as the iPhone is there, locked or not; and when it
    /// leaves, so does all that is on its way.
    fn parcels(&mut self) {
        use Status as S;
        let gone = matches!(self.status, S::Stopped | S::Pairing { .. } | S::Asleep | S::Returning | S::Failed(_));
        self.w.way.drag.takes = !gone;
        if gone { self.later.clear(); if self.parcel.goes() { self.parcel.say(files::Parcel::Not(files::LOST)) } }
        if self.status == S::Ready && !self.later.is_empty() { let all = std::mem::take(&mut self.later); self.send(Order::Send(all)) }
    }
    fn dropped(&mut self, all: Vec<PathBuf>) {
        self.dirty = true;
        if all.is_empty() { return self.parcel.say(files::Parcel::Not(T("Only files of this computer can be sent."))) }
        self.later.extend(all);
        self.parcel.say(files::Parcel::Later);
        self.parcels();
    }

    /// The top of the picture stays as it is.
    fn cover_top(&mut self) { if self.open && self.live { self.lid.lay(self.lies, self.paint.shows(), Instant::now()) } }
    fn uncover_top(&mut self) { if let Some((p, place)) = self.lid.lift(Instant::now()) { self.paint.take(&p, &[place]); self.changed.push(self.paint.land(&self.stage, place)) } }

    fn frame(&mut self, f: Frame, shows: bool) {
        let (p, changed, times) = f;
        // Each only tells what changed since the one before, seen or not.
        let Some(changed) = self.unseen.with(&p, changed, shows) else { return };
        let changed = self.lid.comes(&p, changed, Instant::now());
        self.paint.take(&p, &changed);
        // One that comes after the end is nobody's.
        if matches!(self.status, Status::Returning | Status::Pairing { .. } | Status::Asleep | Status::Stopped | Status::Failed(_)) { return }
        if !changed.is_empty() { self.idle = 0; self.deaf.stop() }
        if self.open { for b in changed { self.changed.push(self.paint.land(&self.stage, b)) } self.fresh = Some((self.pace.last(), times)); }
        if !self.picture { self.picture = true; self.reopen() }
        // A page that was pushed glides on for a while: that is still an answer.
        if !hasty() && self.hurry.on() && self.touched.is_some_and(|t| t.elapsed() < GLIDE) { self.hurry.set(700) }
    }
    /// Takes the pictures whose time has come. When nobody sees how they follow each
    /// other, all of them.
    fn pictures(&mut self) {
        self.pace.under(self.glass.busy());
        while let Ok(f) = self.links.frames.try_recv() { self.pace.add(f.2.stamp, pace::now(), f) }
        if !self.open || self.hidden || hasty() { while let Some((f, last)) = self.pace.any() { self.frame(f, last) } return }
        // One at a time: the last has to be on its way first.
        while let Some((f, shows)) = self.pace.due(if self.w.way.waiting { pace::Ns::MIN } else { pace::now() }) { self.frame(f, shows); if shows { break } }
    }

    /// A window that opens is told of the pointer wherever that is.
    fn within(&self, (x, y): (f32, f32)) -> bool { let (w, h) = self.w.way.size; x >= 0.0 && y >= 0.0 && x < w as f32 && y < h as f32 }
    fn at(&self, x: f32, y: f32, v: &View) -> Where {
        let (w, h) = (self.w.way.size.0 as f32, self.w.way.size.1 as f32);
        // The corners resize the window. They lie outside the iPhone's rounded
        // outline, so no part of its screen is taken from the touch.
        let (c, below) = (20.0 * self.unit, y - self.above);
        let (l, r, t, b) = (x < c, x >= w - c, below < c, y >= h - c);
        if below >= 0.0 && (l || r) && (t || b) { return Where::Corner(l, t) }
        if self.island.covers(x, y, v) { return Where::Island }
        if self.parcel.covers(x, y) { return Where::Parcel }
        if self.sheet.covers(x, y, v.now) { return Where::Sheet }
        if self.phone.has(x, y) {
            if self.sheet.shown { return Where::Beside }
            if self.arrival.hot { return Where::Retry }
            if self.open && self.offer.covers(x, y) { return Where::Offer }
            if self.status == Status::Ready { return Where::Glass }
        }
        if self.stage.framed && below >= 0.0 && !self.phone.has(x, y) {
            let s = self.w.way.scale as f32 / 120.0;
            let (sx, sy) = self.stage.upright(x * s, y * s);
            let (px, py, wide) = (sx / self.stage.unit, sy / self.stage.unit, self.stage.size().0 as f32 / self.stage.unit);
            for (i, b) in self.stage.buttons().iter().enumerate() { if (if b.0 { wide - px } else { px }) < 13.0 && py >= b.1 - 4.0 && py < b.1 + b.2 + 4.0 { return Where::Side(i) } }
        }
        Where::Metal
    }

    /// The pointer is somewhere else, or what lies under it is.
    fn hover(&mut self) {
        let at = Some(self.at).filter(|&at| self.inside && (self.grab.is_some() || self.within(at)));
        let (mut island, mut sheet, mut arrival) = (std::mem::take(&mut self.island), std::mem::take(&mut self.sheet), std::mem::take(&mut self.arrival));
        let v = self.view();
        let calm = self.grab.is_none() && !self.glass.busy();
        island.over(at, calm, &v);
        let over = at.filter(|&(x, y)| sheet.covers(x, y, v.now) && !island.covers(x, y, &v));
        if self.grab != Some(Where::Sheet) { sheet.over(over) }
        arrival.over(at.filter(|_| over.is_none() && !sheet.shown));
        (self.island, self.sheet, self.arrival) = (island, sheet, arrival);
        let was = self.offer.hot();
        let free = calm && !self.sheet.shown || self.grab == Some(Where::Offer);
        self.offer.over(at.filter(|_| free));
        if self.offer.hot() != was { self.dirty = true }
        if self.parcel.over(at.filter(|_| calm || self.grab == Some(Where::Parcel))) { self.dirty = true }
        let Some((x, y)) = at else { return };
        let shape = match self.grab.unwrap_or_else(|| self.at(x, y, &self.view())) {
            Where::Corner(l, t) => if l == t { Shape::NwseResize } else { Shape::NeswResize },
            Where::Island => self.island.cursor(), Where::Sheet => self.sheet.cursor(),
            Where::Retry | Where::Offer | Where::Parcel | Where::Side(_) => Shape::Pointer,
            _ => Shape::Default,
        };
        self.w.cursor(shape);
    }
    /// The iPhone takes fingers now.
    fn usable(&self) -> bool { self.status == Status::Ready && !self.shut() && self.picture && self.live }
    /// Three fingers on the touchpad, as libinput tells them: so many times, so far
    /// each, 8 ms apart. Left is back.
    #[cfg(feature = "trial")]
    fn trial_swipe(&mut self, way: &str) {
        let n: Vec<i32> = way.split('.').skip(1).filter_map(|n| n.parse().ok()).collect();
        let (times, far) = (n[0], if way.starts_with("back") { -n[1] } else { n[1] } as f64);
        self.event(Event::Swipe(3));
        for i in 0..times {
            std::thread::sleep(std::time::Duration::from_millis(8));
            self.event(Event::SwipeBy(far * (i as f64 / 6.0 + 0.2).min(1.0), 0.0));
        }
        self.event(Event::SwipeEnd);
        for _ in 0..20 { std::thread::sleep(std::time::Duration::from_millis(4)); self.glass.tick(Instant::now()); self.tell_glass() }
        mark!("SWIPED {way}");
    }
    /// The answer to a hand comes sooner: for so many milliseconds.
    fn hasten(&mut self, most: u64) {
        if !self.hurry.on() { boost::hurry(true) }
        if self.hurry.0.is_none_or(|t| t < Instant::now() + std::time::Duration::from_millis(most)) { self.hurry.set(most) }
    }
    /// No finger stays on it.
    fn leave_glass(&mut self) { self.glass.leave(); self.tell_glass() }
    fn tell_glass(&mut self) {
        if self.glass.out.is_empty() { return }
        self.hasten(700);
        self.touched = Some(Instant::now());
        for o in std::mem::take(&mut self.glass.out) {
            match o { Out::Say(o) => self.send(o), Out::Pull(by) => { let by = by * 1.8 * self.settings.speed; self.with(|s, v, _| s.pull(by, v.now)) } Out::LetGo => self.with(|s, v, out| s.let_go(v, out)) }
        }
    }

    fn event(&mut self, e: Event) {
        if let Event::Move(x, y) = e {
            // It may have been moved meanwhile, by whatever: nothing tells.
            let was = self.inside && self.within(self.at);
            (self.at, self.inside) = ((x as f32, y as f32), true);
            if !was && self.within(self.at) { self.wish(Wish::Reachable) }
        }
        let (x, y) = self.at;
        let (gx, gy) = (x - self.phone.x, y - self.phone.y);
        // Pressed with a second finger resting on it, a touchpad says that it is
        // the other button. Nobody means that on a slider.
        let e = match e {
            Event::Button { right: true, down } if if down { self.at(x, y, &self.view()) == Where::Sheet && self.sheet.slides(x, y) } else { self.grab == Some(Where::Sheet) } => {
                if down { eprintln!("omaphone: a slider is moved with two fingers on the touchpad") }
                Event::Button { right: false, down }
            }
            e => e,
        };
        match e {
            Event::Size => { if self.held.is_none() && self.picture { self.remember.set(500) } self.place(); self.everything = true; self.dirty = true }
            Event::Screen => self.dirty = true,
            Event::Close => self.closed = true,
            Event::Focus(true) => { self.wish(Wish::Rounding); if self.status == Status::Asleep { self.send(Order::Start) } }
            Event::Focus(false) => { self.release_keys(); self.pull() }
            Event::Hidden(_) => self.see(),
            Event::Over(on) => { self.parcel.over = on; if on { self.leave_glass() } self.dirty = true }
            Event::Dropped => { let (to, bell) = (self.drops.0.clone(), self.links.bell.clone()); self.w.read_drop(move |list| { let _ = to.send(files::listed(&list)); bell.ring() }) }
            Event::Copied => { self.untold = true; self.share() }
            Event::Move(..) => match self.grab {
                Some(Where::Glass) => { self.glass.motion(gx, gy); self.tell_glass() }
                Some(Where::Sheet) => { self.with(|s, v, out| s.motion(x, y, v, out)); self.hover() }
                _ => { self.hover(); self.dirty = true }
            },
            Event::Mods(m) => self.mods = m,
            Event::Leave => {
                self.inside = false;
                // The compositor has taken the window to move it, or a press
                // ends elsewhere.
                match self.grab.take() { Some(Where::Glass) => { self.glass.cancel(); self.tell_glass() } Some(Where::Sheet) => self.with(|s, v, out| s.leave(v, out)), _ => {} }
                self.hover();
                self.dirty = true;
            }
            Event::Button { right, down: true } => {
                self.dirty = true;
                if !self.within((x, y)) { return }
                self.hover();
                let at = self.at(x, y, &self.view());
                if right { if self.phone.has(x, y) { let now = Instant::now(); self.glass.cancel(); self.tell_glass(); self.island.call(gy, now); self.hover() } return }
                self.grab = Some(at);
                match at {
                    Where::Corner(l, t) => { self.grab = None; self.w.start_resize(l, t) }
                    Where::Island => if !self.island.press() { self.grab = None; self.w.start_move() },
                    Where::Sheet => self.with(|s, v, out| s.press(x, y, v, out)),
                    Where::Beside => self.with(|s, v, out| s.close(v, out)),
                    Where::Retry => { self.arrival.press(); }
                    Where::Offer => self.offer.press(),
                    Where::Parcel => self.parcel.press(),
                    Where::Glass => {
                        self.resting = false;
                        if self.shut() { self.grab = None; self.send(Order::Unlock) }
                        // It is told why nothing happens.
                        else if !self.live { self.grab = None; self.still.set(0) }
                        else { if gy < self.phone.w.max(self.phone.h) * (lid::PART + 0.03) { self.uncover_top() } self.glass.press(gx, gy); self.tell_glass() }
                    }
                    Where::Side(_) => {}
                    Where::Metal => { self.grab = None; self.w.start_move() }
                }
            }
            Event::Button { right: true, down: false } => {}
            Event::Button { right: false, down: false } => {
                self.dirty = true;
                match self.grab.take() {
                    Some(Where::Glass) => {
                        self.glass.release();
                        self.tell_glass();
                        self.idle += 1;
                        if self.idle >= 3 { self.deaf.set(1500) }
                    }
                    Some(Where::Island) => if let Some(a) = self.island.release() { self.act(a) },
                    Some(Where::Sheet) => self.with(|s, v, out| s.release(v, out)),
                    Some(Where::Offer) => if self.offer.release() { self.fill() },
                    // Not sent yet, it never is.
                    Some(Where::Parcel) => if self.parcel.release() { if self.later.is_empty() { self.send(Order::Enough) } else { self.later.clear(); self.parcel.say(files::Parcel::Not(T("Stopped: not everything was sent."))) } },
                    Some(Where::Retry) => if self.arrival.release() { let paused = Arrival::paused(&self.view()); self.resting = false; self.send(if paused { Order::Unlock } else { Order::Start }) },
                    Some(Where::Side(i)) => if self.at(x, y, &self.view()) == Where::Side(i) { self.act(SIDES[i]) },
                    _ => {}
                }
                self.hover();
            }
            Event::Slide { by, at } => {
                let by = by.map(|b| (b.0 as f32, b.1 as f32));
                if self.sheet.covers(x, y, Instant::now()) { self.with(|s, v, out| s.slide(by, v, out)) }
                else if self.usable() && !self.sheet.shown && y >= self.above || by.is_none() { self.glass.slid(gx, gy, by, self.mods.ctrl, at); self.tell_glass() }
            }
            Event::Wheel(dx, dy) => {
                if self.sheet.covers(x, y, Instant::now()) { self.with(|s, v, out| s.slide(Some((dx as f32 * 30.0, dy as f32 * 30.0)), v, out)) }
                else if self.usable() && !self.sheet.shown && y >= self.above { self.glass.wheeled(gx, gy, (dx as f32, dy as f32), self.mods.ctrl); self.tell_glass() }
            }
            Event::Swipe(fingers) => if fingers == 3 { self.glass.covered = self.sheet.out(Instant::now()) || !self.usable(); self.glass.mute = !self.usable(); self.glass.swipe() },
            Event::SwipeBy(dx, dy) => { self.glass.swipe_by(dx as f32, dy as f32); self.tell_glass() }
            Event::SwipeEnd => { self.glass.swipe_end(); self.tell_glass() }
            Event::Pinch => if self.usable() && !self.sheet.shown && y >= self.above { self.glass.pinch(gx, gy); self.tell_glass() },
            Event::PinchBy { scale, turn } => { self.glass.pinch_by(scale as f32, turn as f32); self.tell_glass() }
            Event::PinchEnd => { self.glass.pinch_end(); self.tell_glass() }
            Event::Key { code, sign, down } => self.key(code, sign, down),
            Event::Turn => { mark!("TURN"); self.late = false; self.look.set(if self.cover.on { 250 } else { 5000 }); self.ask(); self.see() }
            // Nothing tells that a screen saver or another window came over it, but for this.
            Event::Thrown(what) => { self.cover.thrown(what == window::ASKED, Instant::now()); if self.cover.on { self.look.set(250) } self.ask(); self.see() }
            Event::Shown { at, turn, what } => {
                self.cover.shows(what == window::ASKED, Instant::now());
                self.see();
                if what <= window::OTHER { return }
                #[cfg(any(test, feature = "trial"))]
                let (at, turn) = pace::screen(at, turn);
                #[cfg(test)]
                self.seen.push((what, at));
                self.pace.seen(what, at, turn);
                while let Some((taken, t)) = self.shown.pop_front() { if taken == what { mark!("SEEN {} {}", t.came.elapsed().as_micros() as i64 - (pace::now() - at) / 1000, t.stamp); break } }
            }
        }
    }

    /// Nothing is drawn, nor asked of the iPhone, while nobody looks: on another
    /// workspace, which the compositor tells, with the screen off or locked, when it
    /// takes no picture any more, or below a screen saver, when it throws them away.
    fn see(&mut self) {
        let hidden = self.w.way.hidden || self.late || self.cover.on;
        if hidden == self.hidden { return }
        self.hidden = hidden;
        mark!("HIDDEN {hidden}");
        self.send(Order::Watched(!hidden));
        if hidden { return self.still.stop() }
        if !self.live { self.still.set(SOON) }
        (self.everything, self.dirty) = (true, true);
    }

    /// Whether something hides the whole window, once that may be, and the screen is ready.
    fn ask(&mut self) { if self.cover.asks && !self.w.way.waiting { self.cover.asks = false; self.w.probe(true); self.look.set(1000) } }
    /// Nothing is drawn now: the screen isn't ready for it, or something hides it.
    fn rests(&self) -> bool { self.w.way.waiting || self.cover.on }

    fn key(&mut self, code: u32, sign: u32, down: bool) {
        let m = self.mods;
        let letter = if (0x41..=0x5A).contains(&sign) { sign + 32 } else { sign };
        if down {
            self.hasten(300);
            // What is written may show there.
            self.uncover_top();
            match (m.ctrl, m.alt, letter) {
                (false, false, 0xFFBE) => return self.act(Action::Settings), // F1
                (true, false, 0x71) => return self.act(Action::Close),       // Ctrl+Q
                (true, false, 0x2B | 0x3D | 0xFFAB) => return self.act(Action::Larger),
                (true, false, 0x2D | 0xFFAD) => return self.act(Action::Smaller),
                (true, true, 0xFF51) => return self.quarter(true),
                (true, true, 0xFF53) => return self.quarter(false),
                _ => {}
            }
            // By their place on the keyboard, as a French one writes & é " ' there.
            if m.ctrl && !m.alt && !m.shift && !m.logo && self.usable() {
                match code {
                    2 => return self.act(Action::Home),
                    3 => return self.act(Action::Apps),
                    4 => return self.send(Order::Chord(typist::COMMAND, 0x2C)),
                    5 => return self.open_app(focus::CONTROL.into()),
                    _ => {}
                }
            }
            if self.sheet.open(&self.view()) { return self.with(|s, v, out| s.key(code, sign, m.shift, v, out)) }
            if m.ctrl && !m.alt && !m.shift && !m.logo && matches!(sign, 0xFF0D | 0xFF8D) { return self.fill() } // Ctrl+Enter
        // As it was when it went down: the iPhone may have been unlocked since.
        } else { if let Some(k) = self.keys.remove(&code) { self.send(Order::Key(k, false)) } return }
        let usage = match keys::digit(code) { d if d != 0 && self.locked => d, _ => keys::usage(code) };
        // Whether Ctrl is held is for the desktop to say, and not only for the keys: what
        // Omarchy makes of Super+C is a C with a Ctrl that nobody pressed. Taken for a C, it
        // is written in the place of what was to be copied.
        if !self.locked && (m.ctrl || m.logo) && typist::writes(usage) {
            match (letter, m.shift) {
                (0x76, false) => return self.paste(),
                (0xFF63, false) => { self.copied.set(350); return self.send(Order::Chord(typist::COMMAND, 6)) }
                // Copied or cut there: it is wanted here too.
                (0x63 | 0x78, _) => self.copied.set(350),
                _ => {}
            }
            return match keys::chord(code, m.ctrl && !m.logo) { Some((with, key)) => self.send(Order::Chord(with, key)), None => {} }
        }
        if !self.locked && m.shift && !m.alt && sign == 0xFF63 { return self.paste() }
        if usage != 0 && self.keys.insert(code, usage).is_none() { self.send(Order::Key(usage, true)) }
    }
    /// The saved passcode, where iOS asks for it in an app. Without the button,
    /// iOS is asked first whether it does.
    fn fill(&mut self) { if self.usable() { self.offer.on = false; self.release_keys(); self.send(Order::Fill) } }
    fn release_keys(&mut self) { for (_, k) in std::mem::take(&mut self.keys) { self.send(Order::Key(k, false)) } }
    fn pull(&mut self) { if self.settings.clipboard && !self.locked { self.send(Order::Pull) } }
    fn paste(&mut self) {
        self.release_keys();
        self.send(if self.settings.clipboard { Order::Paste(self.board(true)) } else { Order::Chord(typist::COMMAND, 25) });
    }
    /// What the computer holds. That takes a moment to read, but keeps its place among all
    /// that is typed. A long text only goes there to be pasted.
    fn board(&self, any: bool) -> Held {
        let (to, held) = tokio::sync::oneshot::channel();
        self.w.read_board(any, move |found| {
            let _ = to.send(match found {
                Ok(Some((true, text))) if any || text.len() <= 1 << 20 => Some(Copied::Text(String::from_utf8_lossy(&text).into())),
                Ok(Some((false, png))) if png.starts_with(b"\x89PNG") => Some(Copied::Png(png)),
                Ok(None) => None,
                _ => return,
            });
        });
        held
    }
    /// What the computer has copied is on the iPhone too, as soon as that is open. Pictures,
    /// long texts, and what a password manager wants to keep only go there to be pasted.
    fn share(&mut self) {
        if !self.untold || !self.settings.clipboard || self.locked || self.status != Status::Ready { return }
        self.untold = false;
        self.send(Order::Copied(self.board(false)));
    }

    fn tick(&mut self, now: Instant) {
        self.glass.tick(now);
        self.tell_glass();
        if self.reveal.rings(now) { self.reopen() }
        if self.lid.over(now) { self.uncover_top() }
        if self.copied.rings(now) { self.pull() }
        if self.hurry.rings(now) { boost::hurry(false) }
        if self.look.rings(now) { if self.w.way.waiting { self.late = true; self.see() } else if !self.hidden || self.cover.on { self.w.probe(self.cover.on); self.look.set(1000) } }
        if self.save.rings(now) { self.settings.write(&self.links.path) }
        if self.release.rings(now) { self.held = None; self.w.limits((180.min(self.w.way.size.0), 180.min(self.w.way.size.1)), (0, 0)); self.wish(Wish::KeepOnScreen) }
        if self.remember.rings(now) { let long = self.length().round().clamp(360.0, 2868.0); self.keep(|s| s.height = long) }
        // The app in front decides. When it stays upright, so does the iPhone.
        if self.refused.rings(now) && self.quarters != 0 && !self.turned() {
            while self.quarters != 0 { let left = self.quarters < 0; self.quarter(left) }
            self.refused.stop();
            self.island.say("This app stays upright.");
            self.dirty = true;
        }
        // It isn't back yet: that is said for as long as it lasts.
        if self.still.rings(now) && !self.live {
            if self.open { self.island.say(STILL); self.veil.go(1.0, 220, CUBIC, now); self.dirty = true }
            self.still.set(2400);
        }
        if self.missing.is_some() && self.usable() { self.island.say(MISSING[self.missing.take().unwrap() as usize]); self.dirty = true }
        // iOS keeps some of its questions out of the picture, such as a sign-in
        // to its account: all that shows here is that clicks do nothing.
        if self.deaf.rings(now) {
            self.idle = 0;
            if self.usable() && self.warned.is_none_or(|w| now - w > std::time::Duration::from_secs(60)) {
                self.warned = Some(now);
                self.island.say("Nothing moves? Your iPhone may be waiting for an answer on its own screen.");
                self.dirty = true;
            }
        }
        if self.reread.rings(now) {
            let (theme, words) = (Theme::read(&self.links.places, self.theme.radius), Words::read(&self.links.places));
            if theme != self.theme || words != self.words { (self.theme, self.words) = (theme, words); self.draw.forget(); self.dress(); (self.everything, self.dirty) = (true, true) }
            self.wish(Wish::Rounding);
        }
        if [self.island.next(), self.sheet.next(), self.parcel.next()].into_iter().flatten().any(|t| t <= now) { self.dirty = true }
    }
    /// What only changes how it looks waits for the compositor, which may take
    /// long: nobody sees the window then.
    fn next(&self) -> Option<Instant> {
        let drawn = if self.rests() { [None; 4] } else { [self.island.next(), self.sheet.next(), self.parcel.next(), self.pace.next().map(|t| Instant::now() + std::time::Duration::from_nanos((t - pace::now()).max(0) as u64))] };
        [self.reveal, self.still, self.copied, self.hurry, self.look, self.save, self.release, self.remember, self.refused, self.reread, self.deaf].iter().filter_map(|a| a.0).chain(self.glass.next()).chain(self.lid.next()).chain(drawn.into_iter().flatten()).min()
    }

    fn show(&mut self, now: Instant) {
        if self.dirty {
            // Everything that lies over the iPhone is laid out anew.
            let was_open = self.sheet.open(&self.view());
            self.with(|s, v, out| s.tick(v, out));
            if !was_open && self.sheet.open(&self.view()) { self.release_keys() }
            let (shut, length, longest) = (self.shut(), self.length(), self.tallest());
            let (mut island, mut sheet, mut arrival, mut draw) = (std::mem::take(&mut self.island), std::mem::take(&mut self.sheet), std::mem::take(&mut self.arrival), &mut self.draw);
            let v = View { now, theme: &self.theme, words: &self.words, settings: &self.settings, phone: self.phone, unit: self.unit, above: self.above, turned: self.stage.turn % 2 == 1, length, longest, status: self.status, open: self.open, locked: shut, resting: self.resting, passcode: self.passcode, cards: self.cards };
            island.pin(sheet.out(now) || sheet.open(&v), now);
            island.tick(now);
            arrival.tick(&v, sheet.open(&v));
            self.offer.tick(now);
            self.parcel.tick(now);
            if arrival.moving(now) { arrival.step(now) }
            let scale = self.w.way.scale as f32 / 120.0;
            for _ in 0..2 {
                draw.spilled = false;
                draw.start(scale, self.stage.window);
                arrival.draw(&mut draw, &v);
                self.offer.draw(&mut draw, &v);
                sheet.draw(&mut draw, &v, &island);
                island.draw(&mut draw, &v);
                self.parcel.draw(&mut draw, &v);
                if !draw.spilled { break }
                draw.forget();
                self.everything = true;
            }
            self.changed.extend(draw.changes());
            let down = match self.grab { Some(Where::Side(i)) => Some(i), _ => None };
            let mut pressed = [0.0; 5];
            for i in 0..5 { self.sides[i].go((down == Some(i)) as u8 as f32, 70, CUBIC, now); pressed[i] = self.sides[i].at(now) }
            for i in 0..5 { if pressed[i] != self.paint.pressed[i] { let (b, u) = (self.stage.buttons()[i], self.stage.unit); let w = self.stage.size().0; let reach = (13.0 * u).ceil() as i32; self.changed.push(self.stage.out([if b.0 { w - reach } else { 0 }, (b.1 * u) as i32 - 2, reach, (b.2 * u) as i32 + 4])) } }
            self.paint.pressed = pressed;
            let dim = DIM * self.veil.at(now).max(self.parcel.dark(now));
            if dim != self.paint.dim { self.paint.dim = dim; self.changed.push(self.stage.out(self.stage.picture)) }
            let moving = arrival.moving(now) || sheet.moving(now) || island.moving(now) || self.offer.moving(now) || self.parcel.moving(now) || self.veil.moving(now) || self.sides.iter().any(|s| s.moving(now));
            if arrival.moving(now) || self.waved { self.changed.push(self.stage.out(self.stage.picture)) }
            self.waved = arrival.here();
            self.waves = arrival.here().then(|| Waves { time: arrival.time, calm: arrival.calm(now), shown: arrival.shown, gone: arrival.gone, cell: (11.0 * self.unit).max(6.0) * scale, back: self.theme.back(), front: self.theme.front(), accent: self.theme.accent(), second: self.theme.colour("magenta"), third: self.theme.colour("cyan") });
            (self.island, self.sheet, self.arrival) = (island, sheet, arrival);
            self.dirty = moving;
        }
        if self.changed.is_empty() && !self.everything { self.fresh = None; return }
        let list = paint::join(std::mem::take(&mut self.changed));
        let shown = self.paint.draw(&self.screen, &self.stage, &list, self.everything, self.open, self.waves, &mut self.draw);
        let opaque = self.everything.then(|| self.opaque());
        #[cfg(test)]
        if let Some(to) = self.shot.take() { crate::bench::save(self.stage.window, &to) }
        #[cfg(test)]
        if self.proves { self.prove() }
        #[cfg(test)]
        if self.reds.is_some() { let (w, h) = self.stage.window; let n = crate::bench::read((w, h)).chunks_exact(4).skip((w * h * 3 / 4) as usize).filter(|p| p[0] > 180 && p[1] < 70 && p[2] < 70).count(); self.reds.as_mut().unwrap().push(n) }
        if !self.w.way.waiting { self.look.set(1000) }
        self.w.prepare(opaque.as_deref(), self.fresh.map_or(window::OTHER, |f| f.0));
        self.screen.show(&shown);
        if let Some(f) = self.fresh.take() { mark!("DRAW {}", f.1.stamp); if self.shown.len() > 8 { self.shown.pop_front(); } self.shown.push_back(f) }
        self.everything = false;
    }
    /// What of the window hides all that lies below it, in points.
    fn opaque(&self) -> Vec<[i32; 4]> {
        let (s, u) = (self.w.way.scale as f32 / 120.0, self.stage.unit);
        let [x, y, w, h] = if self.stage.framed { let (w, h) = self.stage.size(); let e = ((paint::PROUD + 1.0) * u).ceil() as i32; [e, 1, w - 2 * e, h - 2] } else { self.stage.picture };
        let r = ((self.stage.round + if self.stage.framed { paint::END } else { 0.0 }) * 1.53 * u).ceil() as i32;
        [[x, y + r, w, h - 2 * r], [x + r, y, w - 2 * r, h]].map(|b| { let [x, y, w, h] = self.stage.out(b).map(|v| v as f32 / s); let (l, t) = (x.ceil(), y.ceil()); [l as i32, t as i32, ((x + w).floor() - l) as i32, ((y + h).floor() - t) as i32] }).to_vec()
    }

    fn tell(&self) {
        let (status, error) = self.status.words();
        let now = State { status, error, open: self.open, locked: self.locked, playing: self.playing, volume: self.settings.volume as f64, muted: self.settings.muted, light: self.settings.light as i32, clipboard: self.settings.clipboard };
        self.links.state.send_if_modified(|s| if *s != now { *s = now; true } else { false });
    }

    /// Until the window is closed. The keys that closed it are still held.
    pub fn run(&mut self) -> Result<Known, String> {
        while !self.closed { self.turn_once(None)? }
        self.release_keys();
        if self.save.on() { self.settings.write(&self.links.path) }
        Ok((self.passcode, self.cards))
    }
    /// Does all there is to do, then waits for more, until `end` at the latest.
    fn turn_once(&mut self, end: Option<Instant>) -> Result<(), String> {
        while let Some(e) = self.w.way.events.pop_front() { self.event(e) }
        // What comes once it is closed is for whoever closed it to answer.
        while !self.closed && let Ok(n) = self.links.news.try_recv() { self.hear(n) }
        while let Ok(all) = self.drops.1.try_recv() { self.dropped(all) }
        if self.closed { return Ok(()) }
        self.pictures();
        let now = Instant::now();
        self.tick(now);
        self.tell();
        if (self.dirty || self.everything || !self.changed.is_empty()) && !self.rests() { self.show(now) }
        if !self.w.way.events.is_empty() || self.closed { return Ok(()) }
        // What moves too little to be seen yet has nothing to wait for.
        let soon = (self.dirty && !self.rests()).then(|| now + std::time::Duration::from_millis(8));
        let ready = self.w.wait(&[self.links.bell.fd(), self.watch.fd()], self.next().into_iter().chain(end).chain(soon).min().map(|t| t.saturating_duration_since(Instant::now())))?;
        if ready & 1 != 0 { self.links.bell.hush() }
        if ready & 2 != 0 && self.watch.read() { self.reread.set(80) }
        Ok(())
    }
}

/// Whether something hides the whole window. The compositor only tells what became of each
/// picture, and throws one away too when no more than what changed in it is hidden, or when
/// the next one was there before the screen took it. So after a few in a row it is asked of
/// the whole window, and again and again for as long as that is hidden.
#[derive(Default)]
struct Cover { gone: u32, since: Option<Instant>, asks: bool, on: bool, quiet: Option<Instant> }
impl Cover {
    /// One was thrown away, or the `whole` window was.
    fn thrown(&mut self, whole: bool, now: Instant) {
        if whole { return self.on = true }
        let since = *self.since.get_or_insert(now);
        self.gone += 1;
        if self.gone < 8 || now - since < std::time::Duration::from_millis(400) || self.quiet.is_some_and(|q| now < q) { return }
        // Not again before the answer had the time to come.
        (self.asks, self.quiet) = (true, Some(now + std::time::Duration::from_secs(1)));
    }
    /// One was seen, or a part of the window that doesn't move: then it isn't asked all the time.
    fn shows(&mut self, whole: bool, now: Instant) { *self = Self { quiet: if whole && !self.on { Some(now + std::time::Duration::from_secs(2)) } else { self.quiet }, ..Default::default() } }
}

/// The iPhone's proportions, in its own points, with what is around its screen.
#[derive(Clone, Copy)]
struct Body { across: f32, down: f32, side: f32, end: f32 }
impl Body {
    fn new(pixels: (i32, i32), framed: bool) -> Self { let (side, end) = if framed { (paint::SIDE, paint::END) } else { (0.0, 0.0) }; let scale = paint::make(pixels).0; Self { across: pixels.0 as f32 / scale, down: pixels.1 as f32 / scale, side, end } }
    fn whole(&self) -> f32 { self.down + 2.0 * self.end }
    fn wide(&self) -> f32 { self.across + 2.0 * self.side }
    fn ratio(&self) -> f32 { self.wide() / self.whole() }
    /// How much of the window lies above it, once it is that wide.
    fn above(&self, wide: f32) -> f32 { (wide * ABOVE / self.wide()).round() }
    /// The window for an iPhone this long, standing or lying.
    fn window(&self, long: f32, turned: bool) -> (i32, i32) {
        let wide = (long * self.ratio()).round();
        let above = self.above(wide);
        if turned { (long as i32, (wide + above) as i32) } else { (wide as i32, (long + above) as i32) }
    }
    /// The longest one a screen has room for, below the desktop's own bar.
    fn longest(&self, (w, h): (f32, f32), turned: bool) -> f32 {
        let h = h - 40.0;
        (if turned { (w - 48.0).min(h / (self.wide() + ABOVE) * self.whole()) } else { h / (self.whole() + ABOVE) * self.whole() }).max(480.0)
    }
}
