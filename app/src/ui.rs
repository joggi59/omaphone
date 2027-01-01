//! What lies over the iPhone: the window's own controls, its settings, and what
//! is shown before the picture is there. All sizes are in the window's points.
use std::time::Instant;

use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape;

use crate::{draw::*, files, phone::{Cards, Passcode, Secret, Status, Why}, theme::{FRAMES, SPEEDS, Settings, Theme, Words}};

/// Marks a text for the translators.
#[allow(non_snake_case)]
pub const fn T(english: &'static str) -> &'static str { english }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action { Close, Lock, Home, Apps, Turn, Bell, Center, Mute, Settings, Smaller, Larger, VolumeUp, VolumeDown, Camera }

/// What the controls ask of the rest.
#[derive(Debug)]
pub enum Do { Volume(f32), Mute, Light(u8), Speed(f32), Clipboard(bool), Cards, Modes, Frame(usize), Height(f32), Save(Secret), Forget, ShowLocked, Another }

/// All that is shown depends on this.
pub struct View<'a> {
    pub now: Instant,
    pub theme: &'a Theme, pub words: &'a Words, pub settings: &'a Settings,
    /// Where the iPhone's screen is in the window, the size of its points, and how much of
    /// the window lies above it.
    pub phone: Rect, pub unit: f32, pub above: f32, pub turned: bool,
    /// How long the iPhone is in the window, and the longest it can be.
    pub length: f32, pub longest: f32,
    pub status: Status, pub open: bool, pub locked: bool, pub resting: bool, pub passcode: Passcode,
    pub cards: Cards,
}
impl View<'_> {
    /// The iPhone's notifications are wanted here, whether they come or not.
    fn told(&self) -> bool { self.cards != Cards::Off }
    fn silent(&self) -> bool { self.settings.loud() <= 0.0 }
}

// ---------------------------------------------------------------- The island

struct Knob { action: Action, glyph: &'static str, name: &'static str, right: bool, rank: f32 }
const fn knob(action: Action, glyph: &'static str, name: &'static str, right: bool, rank: f32) -> Knob { Knob { action, glyph, name, right, rank } }
/// From each end inwards.
const KNOBS: [Knob; 9] = [
    knob(Action::Close, "󰅖", T("Close"), false, 0.0), knob(Action::Lock, "󰌾", T("Lock"), false, 1.0),
    knob(Action::Home, "󰋜", T("Home"), false, 2.0), knob(Action::Apps, "\u{F056C}", T("Open apps"), false, 3.0), knob(Action::Turn, "\u{F0885}", T("Turn the iPhone"), false, 4.0),
    knob(Action::Bell, "󰂚", T("The iPhone's notifications"), true, 3.0), knob(Action::Center, "\u{F11D8}", T("Notification Center"), true, 2.0),
    knob(Action::Mute, SPEAKER.0, T("Turn the sound off"), true, 1.0), knob(Action::Settings, "󰒓", T("Settings"), true, 0.0),
];

/// On, and off.
const SPEAKER: (&str, &str) = ("󰕾", "\u{F0581}");
const BELL: (&str, &str) = ("󰂚", "󰂛");
/// How a button looks, and what it says, once what it stands for is off.
fn off(k: &Knob, v: &View) -> Option<(&'static str, &'static str)> {
    match k.action { Action::Bell if !v.told() => Some((BELL.1, k.name)), Action::Mute if v.silent() => Some((SPEAKER.1, T("Turn the sound on"))), _ => None }
}

/// How high the window goes on above the iPhone, in its points: that is where the
/// controls come out, so that all of its screen can be reached.
pub const ABOVE: f32 = 56.0;

/// The window's own controls. The pointer brings them out above the iPhone, or on its
/// upper edge, and a right click brings them under it. Their middle moves the window.
pub struct Island {
    pub open: bool,
    /// Where a right click called them, from the top of the iPhone.
    called: Option<f32>,
    out: Ease,
    enter: Alarm, leave: Alarm, wanted: bool, pinned: bool,
    hot: Option<usize>, down: Option<usize>, lit: [Ease; KNOBS.len()],
    /// What the button under the pointer does, once it stays on it, or a few
    /// words for a moment.
    rest: Alarm, rested: bool, words: Option<&'static str>, hush: Alarm, tip: Ease, last: &'static str,
    /// Where it was when a test was told of its buttons.
    told: Rect,
}

impl Default for Island { fn default() -> Self { Self { open: false, called: None, out: Ease::new(0.0), enter: Alarm::default(), leave: Alarm::default(), wanted: false, pinned: false, hot: None, down: None, lit: [Ease::new(0.0); KNOBS.len()], rest: Alarm::default(), rested: false, words: None, hush: Alarm::default(), tip: Ease::new(0.0), last: "", told: Rect::default() } } }

impl Island {
    fn place(&self, v: &View) -> Rect {
        let (u, p) = (v.unit, v.phone);
        let (w, h) = ((p.w - 12.0 * u).min(428.0 * u), 50.0 * u);
        let y = self.called.map_or((v.above - h) / 2.0, |y| p.y + (y - h / 2.0).min(p.h - h - 30.0 * u).max(8.0 * u));
        rect(p.x + (p.w - w) / 2.0, y, w, h)
    }
    /// From one button to the next: closer together on a narrow iPhone, and never so wide that
    /// nothing is left between them to hold the window by.
    fn apart(r: Rect, u: f32) -> f32 { ((r.w - 46.0 * u) / KNOBS.len() as f32).min(44.0 * u) }
    fn knob(&self, v: &View, i: usize) -> Rect {
        let (r, u, k) = (self.place(v), v.unit, &KNOBS[i]);
        let step = Self::apart(r, u);
        let (size, side) = (step - 2.0 * u, 5.0 * u + k.rank * step);
        rect(if k.right { r.right() - side - size } else { r.x + side }, r.y + (r.h - size) / 2.0, size, size)
    }
    #[cfg(test)]
    pub fn whereis(&self, a: Action, v: &View) -> (f32, f32) { self.knob(v, KNOBS.iter().position(|k| k.action == a).unwrap()).middle() }
    /// Where the settings hang from.
    fn below(&self, v: &View) -> f32 { if self.called.is_some() { self.place(v).bottom() + 5.0 * v.unit } else { v.phone.y + 6.0 * v.unit } }

    fn show(&mut self, open: bool, now: Instant) { if self.open != open { self.open = open; self.out.go(open as u8 as f32, if open { 200 } else { 140 }, OUT, now) } }
    pub fn call(&mut self, y: f32, now: Instant) { self.called = Some(y); self.show(true, now); self.leave.set(1100) }
    #[cfg(test)]
    pub fn said(&self) -> Option<&'static str> { self.words }
    pub fn say(&mut self, words: &'static str) { self.words = Some(words); self.last = words; self.hush.set((words.len() as u64 * 65).max(2600)) }
    /// They aren't true any more.
    pub fn unsay(&mut self, words: &'static str) { if self.words == Some(words) { self.hush.stop(); self.words = None } }
    /// The settings hang from them.
    pub fn pin(&mut self, pinned: bool, now: Instant) {
        if self.pinned == pinned { return }
        self.pinned = pinned;
        if pinned { self.called = None; self.leave.stop(); self.show(true, now) } else if !self.wanted { self.leave.set(650) }
    }
    /// The pointer is there, or nowhere. `calm` when no finger is on the glass.
    pub fn over(&mut self, at: Option<(f32, f32)>, calm: bool, v: &View) {
        let p = v.phone;
        let wanted = at.is_some_and(|(x, y)| (calm && (y < v.above || y < p.y && x >= p.x && x < p.right())) || (self.open && self.place(v).has(x, y)));
        if wanted != self.wanted {
            self.wanted = wanted;
            // Long enough to cross that without a flash, short enough to feel
            // immediate.
            if wanted { self.leave.stop(); if !self.open { self.enter.set(70) } } else { self.enter.stop(); if self.open { self.leave.set(if self.called.is_some() { 1100 } else { 650 }) } }
        }
        let hot = at.filter(|_| self.open).and_then(|(x, y)| (0..KNOBS.len()).find(|&i| self.knob(v, i).has(x, y)));
        if hot != self.hot { self.hot = hot; if hot.is_none() { self.rest.stop(); self.rested = false } else if !self.rested { self.rest.set(450) } }
    }
    pub fn covers(&self, x: f32, y: f32, v: &View) -> bool { self.open && self.place(v).has(x, y) }
    pub fn cursor(&self) -> Shape { if self.hot.is_some() { Shape::Pointer } else { Shape::AllScroll } }
    /// False when it isn't a button: the window moves then.
    pub fn press(&mut self) -> bool { self.down = self.hot; self.down.is_some() }
    pub fn release(&mut self) -> Option<Action> { let d = self.down.take()?; (self.hot == Some(d)).then_some(KNOBS[d].action) }

    pub fn next(&self) -> Option<Instant> { [self.enter, self.leave, self.rest, self.hush].iter().filter_map(|a| a.0).min() }
    pub fn tick(&mut self, now: Instant) {
        if self.enter.rings(now) { self.called = None; self.show(true, now) }
        if self.leave.rings(now) && !self.wanted && !self.pinned { self.show(false, now) }
        if self.rest.rings(now) { self.rested = true }
        if self.hush.rings(now) { self.words = None }
        for i in 0..KNOBS.len() {
            let (hot, down, close) = (self.hot == Some(i), self.down == Some(i), KNOBS[i].action == Action::Close);
            self.lit[i].go(if hot && down { if close { 1.0 } else { 0.34 } } else if hot { if close { 0.9 } else { 0.2 } } else { 0.0 }, 80, CUBIC, now);
        }
        let named = self.hot.is_some() && self.rested && self.open && !self.pinned;
        self.tip.go((named || self.words.is_some()) as u8 as f32, 100, CUBIC, now);
        if !self.open && !self.out.moving(now) { self.called = None }
    }
    pub fn moving(&self, now: Instant) -> bool { self.out.moving(now) || self.tip.moving(now) || self.lit.iter().any(|l| l.moving(now)) }

    pub fn draw(&mut self, d: &mut Draw, v: &View) {
        let (u, out) = (v.unit, self.out.at(v.now));
        let r = self.place(v);
        d.layer(None);
        if out > 0.0 {
            // Laid out once, at their full size: coming out only stretches and
            // fades them.
            let size = 0.94 + 0.06 * out;
            let (w, h, veil) = (r.w * size, r.h * size, (out * 3.0).min(1.0));
            // Seen on a dark picture too, and on a dark desktop.
            d.shape(rect(r.x + (r.w - w) / 2.0, r.y + (r.h - h) / 2.0, w, h), (BLACK, veil), h / 2.0, Some(([0.16; 3], veil, 1.0)));
            (d.stretch, d.around, d.veil) = (size, r.middle(), (out * 1.5 - 0.5).max(0.0));
            // Where the window is held: there is one button more on the left.
            let (x, y) = (r.middle().0 + Self::apart(r, u) / 2.0, r.middle().1);
            let dot = (3.0 * u).max(2.0);
            for i in -1..=1 { d.dot(x + i as f32 * (dot + 3.0 * u), y, dot / 2.0, (WHITE, 0.4), None) }
            let size = (20.0 * u).round().max(12.0);
            let tells = crate::trace::on() && std::mem::replace(&mut self.told, r) != r;
            for (i, k) in KNOBS.iter().enumerate() {
                let at = self.knob(v, i);
                if tells { crate::mark!("KNOB {:?} {:.1} {:.1}", k.action, at.middle().0, at.middle().1) }
                let lit = self.lit[i].at(v.now);
                if lit > 0.0 { let (x, y) = at.middle(); d.dot(x, y, at.w / 2.0, (if k.action == Action::Close { v.theme.colour("red") } else { WHITE }, lit), None) }
                let off = off(k, v);
                let glyph = if let Some(o) = off { o.0 } else if k.action == Action::Turn && v.turned { "\u{F0886}" } else { k.glyph };
                let l = d.label(glyph, hand(size, WHITE));
                d.sign(&l, at, if off.is_some() { 0.5 } else { 0.94 });
            }
            (d.stretch, d.veil) = (1.0, 1.0);
        }
        let seen = self.tip.at(v.now);
        if self.words.is_none() && let Some(i) = self.hot { let k = &KNOBS[i]; self.last = off(k, v).map_or(k.name, |o| o.1) }
        if seen > 0.0 && !self.last.is_empty() {
            let t = v.theme;
            let l = d.label(v.words.say(self.last), hand(t.text, t.front()).within(v.phone.w - 40.0).centred());
            let (w, h) = ((l.w + 16.0).min(v.phone.w - 24.0), l.h + 8.0);
            // What has to be read lies below the iPhone's own island.
            let at = rect(v.phone.x + (v.phone.w - w) / 2.0, if out > 0.0 && (self.called.is_some() || self.words.is_none()) { self.below(v) } else { v.phone.y + 56.0 * u }, w, h);
            d.veil = seen;
            d.shape(at, (t.back(), 1.0), t.radius, Some((t.front(), 0.4, 1.0)));
            d.text(&l, v.phone.x + 20.0, at.y + 4.0, 1.0);
            d.veil = 1.0;
        }
    }
}

// ---------------------------------------------------------------- The settings

#[derive(Clone, Copy, PartialEq, Debug)]
enum Spot { Row(i8), Slider(i8), Speaker, Size(usize), Body(usize), Save, Later, Field }

const SOUND: i8 = 0;
const LIGHT: i8 = 1;
const SPEED: i8 = 2;
const CARDS: i8 = 3;
const MODES: i8 = 4;
const CLIPBOARD: i8 = 5;
const UNLOCK: i8 = 6;
const OTHER: i8 = 7;
const SIZE: i8 = 8;
const DRESS: i8 = 9;
/// How many tenths there are from the least speed to the most.
const TENTHS: f32 = (SPEEDS.1 - SPEEDS.0) * 10.0;
/// The lines with a switch.
const SWITCHES: [i8; 3] = [CARDS, CLIPBOARD, UNLOCK];
pub const HEIGHTS: [f32; 3] = [620.0, 760.0, 900.0];
const BODIES: [(&str, u32); 7] = [(T("As the iPhone"), 0), (T("Silver"), 0xD5D7DB), (T("Black"), 0x3B3C40), (T("Blue"), 0x3B4463), (T("Orange"), 0xDF7A35), (T("As the theme"), 1), (T("None"), 0)];

/// The settings, hanging from the window's controls as Omarchy's panels hang
/// from its bar. Three fingers pull them out and push them back, and they follow
/// the hand; so do two fingers over them, and the mouse. Sliding across a line
/// changes what it holds. The arrow keys, Enter and Escape do as well.
///
/// The same sheet asks for the passcode, once, the first time the iPhone is
/// found locked. From the bell, only what is about notifications comes out.
pub struct Sheet {
    pub shown: bool, brief: bool, later: bool, typing: bool, was_open: bool,
    /// From 0, put away, to 1, all the way out; and the hand, when it has it.
    out: Ease, pulled: Option<(Instant, f32)>,
    /// One cursor for the pointer and the keys.
    cursor: i8,
    digits: Vec<u8>, field: bool,
    /// A slider being moved.
    held: Option<i8>,
    hot: Option<Spot>, down: Option<Spot>, drag: Option<(f32, f32)>,
    way: u8, gone: f32, still: Alarm,
    switches: [Ease; 3],
    areas: Vec<(Rect, Spot)>, frame: Rect, width: f32, height: f32, stretch: f32,
}
impl Default for Sheet { fn default() -> Self { Self { shown: false, brief: false, later: false, typing: false, was_open: false, out: Ease::new(0.0), pulled: None, cursor: -1, digits: Vec::new(), field: false, held: None, hot: None, down: None, drag: None, way: 0, gone: 0.0, still: Alarm::default(), switches: [Ease::new(-1.0); 3], areas: Vec::new(), frame: Rect::default(), width: 1.0, height: 1.0, stretch: 1.0 } } }
impl Drop for Sheet { fn drop(&mut self) { self.wipe() } }

/// The sheet being laid out: measured first, then drawn.
struct Page<'a> { d: &'a mut Draw, t: &'a Theme, words: &'a Words, from: (f32, f32), k: f32, width: f32, text: f32, real: bool, areas: Vec<(Rect, Spot)> }
impl Page<'_> {
    fn s(&self, px: f32) -> f32 { (px * self.text / 12.0).round().max(1.0) }
    /// From the sheet's points to the window's; the other way round where one
    /// reads from the right.
    fn r(&self, r: Rect) -> Rect { let x = if self.words.right_to_left { self.width - r.right() } else { r.x }; rect(self.from.0 + x * self.k, self.from.1 + r.y * self.k, r.w * self.k, r.h * self.k) }
    fn shape(&mut self, r: Rect, fill: (Rgb, f32), radius: f32, edge: Option<(Rgb, f32, f32)>) { if self.real { let r = self.r(r); self.d.shape(r, fill, radius * self.k, edge) } }
    fn label(&mut self, text: &str, h: Hand) -> Label { let k = self.k; let mut l = self.d.label(text, Hand { size: h.size * k, width: h.width * k, ..h }); (l.w, l.h) = (l.w / k, l.h / k); l }
    fn text(&mut self, l: &Label, x: f32, y: f32, alpha: f32) { if self.real { let r = self.r(rect(x, y, l.w, l.h)); self.d.text(l, r.x, r.y, alpha) } }
    fn area(&mut self, r: Rect, s: Spot) { let r = self.r(r); self.areas.push((r, s)) }

    fn heading(&mut self, words: &'static str, x: f32, y: f32) -> f32 {
        let l = self.label(self.words.say(words), hand((self.text * 0.85).round(), self.t.front()).bold());
        self.text(&l, x + self.s(8.0), y, 0.6);
        l.h + self.s(2.0)
    }
    /// A sign, a name, and on the right what it is set to. Gives back how high
    /// it is, and where what comes below it starts.
    fn row(&mut self, place: i8, current: bool, at: (f32, f32, f32), sign: &str, name: &'static str, slot: (f32, f32), value: &str, below: f32) -> (f32, f32) {
        let (x, y, w) = at;
        let head = self.s(26.0).max(slot.1 + self.s(6.0));
        let high = head + if below > 0.0 { below + self.s(4.0) } else { 0.0 };
        let front = self.t.front();
        if current { self.shape(rect(x, y, w, high), (front, 0.08), self.t.radius, Some((front, 0.25, 1.0))) }
        self.area(rect(x, y, w, high), Spot::Row(place));
        let l = self.label(sign, hand((self.text * 1.35).round(), front));
        if self.real { let r = self.r(rect(x + self.s(8.0), y, self.s(18.0), head)); self.d.sign(&l, r, 1.0) }
        let mut taken = slot.0;
        if !value.is_empty() { let l = self.label(value, hand(self.text, front)); taken = taken.max(l.w); self.text(&l, x + w - self.s(8.0) - l.w, y + (head - l.h) / 2.0, 0.65) }
        let from = x + self.s(30.0);
        let l = self.label(self.words.say(name), hand(self.text, front).within(x + w - self.s(14.0) - taken - from).lines(1));
        self.text(&l, from, y + (head - l.h) / 2.0, 1.0);
        (high, y + head)
    }
    /// Omarchy's slider: a thin track and a round handle.
    fn slider(&mut self, row: i8, r: Rect, value: f32, big: bool) {
        self.area(r, Spot::Slider(row));
        let (knob, thick, y) = ((r.h * 0.72).round(), self.s(4.0), r.y + r.h / 2.0);
        let at = value * (r.w - knob);
        self.shape(rect(r.x + knob / 2.0, y - thick / 2.0, r.w - knob, thick), (self.t.front(), 0.18), thick / 2.0, None);
        self.shape(rect(r.x + knob / 2.0, y - thick / 2.0, at, thick), (self.t.accent(), 1.0), thick / 2.0, None);
        let k = if big { knob * 1.15 } else { knob };
        self.shape(rect(r.x + at + knob / 2.0 - k / 2.0, y - k / 2.0, k, k), (self.t.front(), 1.0), k / 2.0, Some((self.t.back(), 1.0, 2.0)));
    }
    /// Omarchy's switch. Its row takes the click.
    fn switch(&mut self, right: f32, middle: f32, on: f32) {
        let h = self.s(16.0);
        let (w, soft, t) = ((h * 1.9).round(), self.t.radius > 0.0, self.t);
        let r = rect(right - w, middle - h / 2.0, w, h);
        let (c, lit) = if on > 0.5 { (t.accent(), true) } else { (t.front(), false) };
        self.shape(r, (c, if lit { 0.3 } else { 0.04 }), if soft { h / 2.0 } else { 0.0 }, Some((c, if lit { 1.0 } else { 0.4 }, 1.0)));
        let k = h - 6.0;
        self.shape(rect(r.x + 3.0 + on * (w - k - 6.0), r.y + 3.0, k, k), (c, if lit { 1.0 } else { 0.6 }), if soft { k / 2.0 } else { 0.0 }, None);
    }
    /// A button. Gives back how wide it is.
    fn choice(&mut self, spot: Spot, x: f32, y: f32, words: &str, chosen: bool, hot: bool, down: bool, alpha: f32) -> f32 {
        let l = self.label(words, hand(self.text, self.t.front()));
        let r = rect(x, y, l.w + self.s(16.0), self.s(22.0));
        self.area(r, spot);
        let (front, edge) = (self.t.front(), if chosen { (self.t.accent(), alpha, 1.0) } else { (self.t.front(), 0.4 * alpha, 1.0) });
        self.shape(r, (front, alpha * if down { 0.22 } else if hot { 0.12 } else if chosen { 0.18 } else { 0.04 }), self.t.radius, Some(edge));
        self.text(&l, x + self.s(8.0), y + (r.h - l.h) / 2.0, alpha);
        r.w
    }
}

impl Sheet {
    fn wipe(&mut self) { for b in &mut self.digits { unsafe { std::ptr::write_volatile(b, 0) } } self.digits.clear() }
    fn asks(&self, v: &View) -> bool { v.locked && v.status == Status::Ready && !self.later && matches!(v.passcode, Passcode::No | Passcode::Wrong | Passcode::Unsaved) }
    pub fn open(&self, v: &View) -> bool { self.shown || self.asks(v) }
    pub fn amount(&self, now: Instant) -> f32 { self.out.at(now) }
    pub fn out(&self, now: Instant) -> bool { self.amount(now) > 0.0 }
    fn code_only(&self, v: &View) -> bool { self.asks(v) && !self.shown }
    /// The part of the window it takes.
    fn seen(&self, now: Instant) -> Rect { Rect { h: self.frame.h * self.amount(now), ..self.frame } }
    pub fn covers(&self, x: f32, y: f32, now: Instant) -> bool { self.seen(now).has(x, y) }

    pub fn toggle(&mut self, brief: bool, v: &View, out: &mut Vec<Do>) { if self.open(v) && (!self.shown || self.brief == brief) { self.close(v, out) } else { (self.shown, self.brief) = (true, brief) } }
    pub fn close(&mut self, v: &View, out: &mut Vec<Do>) { if self.asks(v) { out.push(Do::ShowLocked) } self.shown = false; self.later = true }

    /// The hand has it.
    pub fn pull(&mut self, by: f32, now: Instant) {
        let (last, speed) = self.pulled.unwrap_or((now, 0.0));
        let t = (now - last).as_secs_f32().max(0.001) * 1000.0;
        self.pulled = Some((now, speed * 0.6 + by / t * 0.4));
        let at = self.out.at(now);
        if at <= 0.0 { self.brief = false }
        self.out.put((at + by / self.frame.h.max(1.0)).clamp(0.0, 1.0));
    }
    pub fn let_go(&mut self, v: &View, out: &mut Vec<Do>) {
        let Some((last, speed)) = self.pulled.take() else { return };
        // A flick goes where it was going, whatever is left of the way.
        let stays = if speed.abs() > 0.25 && (v.now - last).as_millis() < 120 { speed > 0.0 } else { self.out.at(v.now) > 0.5 };
        let open = self.open(v);
        if stays && !open { self.shown = true } else if !stays && open { self.close(v, out) }
        self.out.go(self.open(v) as u8 as f32, if stays { 200 } else { 140 }, OUT, v.now);
    }

    fn rows(&self, v: &View) -> Vec<i8> { if self.code_only(v) { vec![UNLOCK] } else if self.brief { vec![CARDS, MODES] } else { (0..10).collect() } }
    fn near(v: &View) -> Option<usize> { HEIGHTS.iter().position(|h| (h.min(v.longest) - v.length).abs() < 12.0) }
    fn speed(&self, v: &View) -> f32 { (v.settings.speed - SPEEDS.0) / (SPEEDS.1 - SPEEDS.0) }

    /// By the arrow keys, or two fingers sliding across: one step, and its way.
    fn nudge(&mut self, way: f32, v: &View, out: &mut Vec<Do>) {
        match self.cursor {
            SOUND => out.push(Do::Volume((v.settings.loud() + way * 0.04).clamp(0.0, 1.0))),
            LIGHT => out.push(Do::Light((v.settings.light as f32 + way).clamp(0.0, 16.0) as u8)),
            SPEED => out.push(Do::Speed(((v.settings.speed + way * 0.1) * 10.0).round() / 10.0)),
            CARDS => if v.told() != (way > 0.0) { out.push(Do::Cards) },
            MODES | OTHER => if way > 0.0 { self.pick(v, out) },
            CLIPBOARD => out.push(Do::Clipboard(way > 0.0)),
            UNLOCK => if (way > 0.0) != (v.passcode == Passcode::Yes) { self.pick(v, out) },
            SIZE => if let Some(h) = if way > 0.0 { HEIGHTS.iter().find(|h| **h > v.length + 12.0) } else { HEIGHTS.iter().rev().find(|h| **h < v.length - 12.0) } { out.push(Do::Height(*h)) },
            DRESS => { let at = FRAMES.iter().position(|f| *f == v.settings.frame).unwrap_or(0) as i32; out.push(Do::Frame((at + way as i32).clamp(0, 6) as usize)) }
            _ => {}
        }
    }
    fn pick(&mut self, v: &View, out: &mut Vec<Do>) {
        match self.cursor {
            SOUND => out.push(Do::Mute),
            SPEED => out.push(Do::Speed(1.0)),
            CARDS => out.push(Do::Cards),
            // The iPhone's own list comes instead.
            MODES => { self.close(v, out); out.push(Do::Modes) }
            // The one there is stays until the other has taken its place.
            OTHER => { self.shown = false; out.push(Do::Another) }
            CLIPBOARD => out.push(Do::Clipboard(!v.settings.clipboard)),
            UNLOCK => if v.passcode == Passcode::Yes { out.push(Do::Forget) } else if !self.code_only(v) { self.typing = !self.typing; self.field = self.typing; self.wipe() },
            _ => {}
        }
    }
    fn store(&mut self, v: &View, out: &mut Vec<Do>) {
        let Some(s) = Secret::new(std::mem::take(&mut self.digits)) else { return };
        out.push(Do::Save(s));
        self.typing = false;
        self.field = false;
        if self.code_only(v) { self.shown = false }
    }

    /// Nothing typed while it is out is for the iPhone.
    pub fn key(&mut self, code: u32, sign: u32, shift: bool, v: &View, out: &mut Vec<Do>) {
        const ESC: u32 = 0xFF1B;
        if self.field && sign != ESC {
            // The digits' own keys, whatever the layout writes with them.
            let digit = match (code, sign) { (2..=10, _) => Some(b'1' + (code - 2) as u8), (11, _) => Some(b'0'), (_, 0xFFB0..=0xFFB9) => Some(b'0' + (sign - 0xFFB0) as u8), _ => None };
            if let Some(d) = digit { if self.digits.len() < 12 { if self.digits.capacity() < 12 { self.digits.reserve_exact(12) } self.digits.push(d) } return }
            match sign { 0xFF08 => { if let Some(b) = self.digits.last_mut() { *b = 0 } self.digits.pop(); return } 0xFF0D | 0xFF8D => return self.store(v, out), _ => {} }
        }
        let way = match sign { 0xFF53 | 0x2B | 0xFFAB => 1.0, 0xFF51 | 0x2D | 0xFFAD => -1.0, _ => 0.0 };
        match sign {
            ESC => self.close(v, out),
            0xFF54 | 0xFF52 | 0xFF09 | 0xFE20 => {
                let here = self.rows(v);
                let back = sign == 0xFF52 || sign == 0xFE20 || (sign == 0xFF09 && shift);
                let at = here.iter().position(|r| *r == self.cursor);
                self.cursor = here[match at { None => if back { here.len() - 1 } else { 0 }, Some(i) => (i + if back { here.len() - 1 } else { 1 }) % here.len() }];
            }
            0xFF0D | 0xFF8D | 0x20 => self.pick(v, out),
            _ if way != 0.0 => self.nudge(if v.words.right_to_left { -way } else { way }, v, out),
            _ => {}
        }
    }

    #[cfg(test)]
    pub fn whereis(&self, what: &str) -> Option<Rect> {
        let s = match what { "sound" => Spot::Slider(SOUND), "light" => Spot::Slider(LIGHT), "speed" => Spot::Slider(SPEED), "speaker" => Spot::Speaker, "cards" => Spot::Row(CARDS), "modes" => Spot::Row(MODES), "clipboard" => Spot::Row(CLIPBOARD), "unlock" => Spot::Row(UNLOCK), "other" => Spot::Row(OTHER), "orange" => Spot::Body(4), "none" => Spot::Body(6), _ => return None };
        self.areas.iter().find(|a| a.1 == s).map(|a| a.0)
    }
    /// Whether a slider is there.
    pub fn slides(&self, x: f32, y: f32) -> bool { matches!(self.spot(x, y), Some(Spot::Slider(_))) }
    /// The hand has left the window with something held.
    pub fn leave(&mut self, v: &View, out: &mut Vec<Do>) {
        (self.held, self.down) = (None, None);
        if self.drag.take().is_some_and(|d| d.1 > 4.0) { self.let_go(v, out) }
    }
    fn spot(&self, x: f32, y: f32) -> Option<Spot> { self.areas.iter().rev().find(|a| a.0.has(x, y)).map(|a| a.1) }
    pub fn over(&mut self, at: Option<(f32, f32)>) {
        self.hot = at.and_then(|(x, y)| self.spot(x, y));
        if let Some((x, y)) = at && let Some(r) = self.areas.iter().find_map(|a| match a.1 { Spot::Row(r) if a.0.has(x, y) => Some(r), _ => None }) { self.cursor = r }
    }
    pub fn cursor(&self) -> Shape { match self.hot { Some(Spot::Slider(_) | Spot::Speaker | Spot::Size(_) | Spot::Body(_) | Spot::Save | Spot::Later) => Shape::Pointer, Some(Spot::Field) => Shape::Text, _ => Shape::Default } }
    fn reach(&mut self, x: f32, v: &View, out: &mut Vec<Do>) {
        let Some(row) = self.held else { return };
        let Some(r) = self.areas.iter().find(|a| a.1 == Spot::Slider(row)).map(|a| a.0) else { return };
        let knob = (r.h * 0.72).round();
        let mut part = ((x - r.x - knob / 2.0) / (r.w - knob)).clamp(0.0, 1.0);
        if v.words.right_to_left { part = 1.0 - part }
        // Each of them follows the hand: what is let go outside of the window
        // is never heard of.
        match row {
            SPEED => out.push(Do::Speed(((SPEEDS.0 * 10.0) + (part * TENTHS).round()) / 10.0)),
            LIGHT => { let l = (part * 16.0).round() as u8; if l != v.settings.light { out.push(Do::Light(l)) } }
            _ => out.push(Do::Volume(part)),
        }
    }
    pub fn press(&mut self, x: f32, y: f32, v: &View, out: &mut Vec<Do>) {
        self.over(Some((x, y)));
        self.down = self.hot;
        self.field = self.hot == Some(Spot::Field) || (self.field && matches!(self.hot, Some(Spot::Save)));
        match self.hot {
            Some(Spot::Slider(r)) => { self.held = Some(r); self.reach(x, v, out) }
            None | Some(Spot::Row(_)) => self.drag = Some((y, 0.0)),
            _ => {}
        }
    }
    pub fn motion(&mut self, x: f32, y: f32, v: &View, out: &mut Vec<Do>) {
        self.over(Some((x, y)));
        if self.held.is_some() { return self.reach(x, v, out) }
        // What isn't on a line moves the sheet itself.
        if let Some((last, far)) = self.drag { let far = far + (y - last).abs(); self.drag = Some((y, far)); if far > 4.0 { self.pull(y - last, v.now) } }
    }
    pub fn release(&mut self, v: &View, out: &mut Vec<Do>) {
        if self.held.take().is_some() { self.down = None; return }
        let down = self.down.take();
        if self.drag.take().is_some_and(|d| d.1 > 4.0) { return self.let_go(v, out) }
        if down.is_none() || down != self.hot { return }
        match down.unwrap() {
            Spot::Row(r) if r != SOUND && r != SPEED => { self.cursor = r; self.pick(v, out) }
            Spot::Speaker => out.push(Do::Mute),
            Spot::Size(i) => out.push(Do::Height(HEIGHTS[i])),
            Spot::Body(i) => out.push(Do::Frame(i)),
            Spot::Save => self.store(v, out),
            Spot::Later => if self.code_only(v) { self.close(v, out) } else { self.typing = false; self.field = false; self.wipe() },
            _ => {}
        }
    }
    /// Two fingers: along a line they change it, up they push the sheet back.
    pub fn slide(&mut self, by: Option<(f32, f32)>, v: &View, out: &mut Vec<Do>) {
        let Some((dx, dy)) = by else { return self.slid(v, out) };
        if self.way == 0 && dx.abs() + dy.abs() > 0.0 { self.way = if dx.abs() > dy.abs() { 1 } else { 2 }; self.gone = 0.0 }
        self.still.set(140);
        if self.way == 2 { return self.pull(dy, v.now) }
        self.gone += dx;
        let step = (9.0 * self.text(v) / 12.0).round().max(1.0);
        while self.gone.abs() >= step { let way = self.gone.signum(); self.gone -= way * step; self.nudge(if v.words.right_to_left { -way } else { way }, v, out) }
    }
    fn slid(&mut self, v: &View, out: &mut Vec<Do>) { self.still.stop(); if std::mem::take(&mut self.way) == 2 { self.let_go(v, out) } }

    pub fn next(&self) -> Option<Instant> { self.still.0 }
    pub fn tick(&mut self, v: &View, out: &mut Vec<Do>) {
        if self.still.rings(v.now) { self.slid(v, out) }
        // It opens and closes for more reasons than the hand's: all come here.
        let open = self.open(v);
        if open != self.was_open {
            self.was_open = open;
            self.wipe();
            (self.typing, self.cursor, self.pulled, self.drag, self.held) = (false, -1, None, None, None);
            self.field = open && self.code_only(v);
            self.out.go(open as u8 as f32, if open { 200 } else { 140 }, OUT, v.now);
        }
        for (i, on) in [v.told(), v.settings.clipboard, v.passcode == Passcode::Yes || self.typing || self.code_only(v)].into_iter().enumerate() {
            if self.switches[i].target() < 0.0 || !self.out(v.now) { self.switches[i].put(on as u8 as f32) } else { self.switches[i].go(on as u8 as f32, 120, CUBIC, v.now) }
        }
    }
    pub fn moving(&self, now: Instant) -> bool { self.out.moving(now) || self.switches.iter().any(|s| s.moving(now)) }

    /// Text and room as the desktop's own panels have them, whatever the size of
    /// the iPhone. A very narrow window gets a little less.
    fn text(&self, v: &View) -> f32 { (v.theme.text * (self.width / 230.0).min(1.0)).round().max(8.0) }

    pub fn draw(&mut self, d: &mut Draw, v: &View, island: &Island) {
        d.layer(None);
        let out = self.out.at(v.now);
        let (u, p) = (v.unit, v.phone);
        self.width = (p.w - 28.0 * u).min(if v.turned { 640.0 } else { 380.0 });
        if out <= 0.0 && self.frame.h > 0.0 && !self.open(v) { return }
        let text = self.text(v);
        let top = island.below(v);
        let mut page = Page { d, t: v.theme, words: v.words, from: (0.0, 0.0), k: 1.0, width: self.width, text, real: false, areas: Vec::new() };
        self.height = self.lay(&mut page, v);
        // Whatever the window, all of it can be reached.
        self.stretch = ((p.bottom() - top - 12.0 * u) / self.height).min(1.0);
        let k = self.stretch;
        self.frame = rect(p.x + (p.w - self.width * k) / 2.0, top, self.width * k, self.height * k);
        if out <= 0.0 { return }
        // It comes out from under the controls.
        page.d.layer(Some(self.frame));
        (page.k, page.real, page.from) = (k, true, (self.frame.x, self.frame.y + (out - 1.0) * self.frame.h));
        page.areas.clear();
        page.shape(rect(0.0, 0.0, self.width, self.height), (v.theme.back(), 1.0), v.theme.radius, Some((v.theme.accent(), 1.0, 1.0)));
        self.lay(&mut page, v);
        let areas = std::mem::take(&mut page.areas);
        if crate::trace::on() && areas != self.areas { for (r, s) in &areas { if let Spot::Slider(n) = s { crate::mark!("SLIDER {n} {:.1} {:.1} {:.1} {:.1}", r.x, r.y, r.w, r.h) } } }
        self.areas = areas;
        d.layer(None);
    }

    fn lay(&self, p: &mut Page, v: &View) -> f32 {
        // One part of it only.
        let only = self.code_only(v) || self.brief;
        let (x, gap) = (p.s(8.0), p.s(12.0));
        let whole = self.width - 2.0 * x;
        let wide = v.turned && !only;
        let side = if wide { (whole - gap) / 2.0 } else { whole };
        let mut y = gap;
        if only { return y + self.with_computer(p, v, x, y, side) + gap }
        // One under the other, or in two columns when the iPhone lies down.
        let from = y;
        y += self.sound_and_light(p, v, x, y, side) + gap;
        y += self.gestures(p, v, x, y, side) + gap;
        let left = y;
        let x = if wide { y = from; x + side + gap } else { x };
        y += self.with_computer(p, v, x, y, side) + gap;
        y += self.window(p, v, x, y, side) + gap;
        y.max(left)
    }
    fn sound_and_light(&self, p: &mut Page, v: &View, x: f32, y0: f32, w: f32) -> f32 {
        let (gap, high) = (p.s(2.0), p.s(18.0));
        let mut y = y0 + p.heading(T("Sound and light"), x, y0) + gap;
        for (place, sign, name) in [(SOUND, if v.silent() { SPEAKER.1 } else { SPEAKER.0 }, T("Sound")), (LIGHT, "󰃠", T("Light of the iPhone"))] {
            let now = if place == SOUND { v.settings.loud() } else { v.settings.light as f32 / 16.0 };
            let value = if place == LIGHT && now <= 0.0 { v.words.say("lowest").to_owned() } else { v.words.percent(now) };
            let (row, below) = p.row(place, self.cursor == place, (x, y, w), sign, name, (0.0, 0.0), &value, high);
            // The speaker is a button of its own.
            if place == SOUND {
                let r = rect(x + p.s(6.0), y + p.s(1.0), p.s(22.0), below - y - p.s(2.0));
                p.area(r, Spot::Speaker);
                if self.hot == Some(Spot::Speaker) { p.shape(r, (p.t.front(), if self.down == self.hot { 0.22 } else { 0.12 }), p.t.radius, None) }
            }
            p.slider(place, rect(x + p.s(8.0), below, w - 2.0 * p.s(8.0), high), now, self.hot == Some(Spot::Slider(place)) || self.held == Some(place));
            y += row + gap;
        }
        y - gap - y0
    }
    fn gestures(&self, p: &mut Page, v: &View, x: f32, y0: f32, w: f32) -> f32 {
        let (gap, high, now) = (p.s(2.0), p.s(18.0), self.speed(v));
        let y = y0 + p.heading(T("Gestures"), x, y0) + gap;
        let (row, below) = p.row(SPEED, self.cursor == SPEED, (x, y, w), "󰓅", T("Speed"), (0.0, 0.0), &v.words.percent(v.settings.speed), high);
        p.slider(SPEED, rect(x + p.s(8.0), below, w - 2.0 * p.s(8.0), high), now, self.hot == Some(Spot::Slider(SPEED)) || self.held == Some(SPEED));
        y + row - y0
    }
    fn with_computer(&self, p: &mut Page, v: &View, x: f32, y0: f32, w: f32) -> f32 {
        let (gap, right, front) = (p.s(2.0), x + w - p.s(8.0), p.t.front());
        let slot = ((p.s(16.0) * 1.9).round(), p.s(16.0));
        let (only, here) = (self.code_only(v), self.rows(v));
        let mut y = y0 + p.heading(if only { T("The iPhone is locked") } else if self.brief { T("The iPhone's notifications") } else { T("With this computer") }, x, y0) + gap;
        let saved = v.passcode == Passcode::Yes;
        for (place, sign, name) in [(CARDS, if v.told() { BELL.0 } else { BELL.1 }, if self.brief { T("On this computer") } else { T("Notifications") }), (MODES, "󰽥", T("Modes: Sleep, Work…")), (CLIPBOARD, "󰅌", T("Shared clipboard")), (UNLOCK, if saved { "󰌿" } else { "󰌾" }, T("Unlock automatically")), (OTHER, "\u{F011C}", T("Pair another iPhone"))] {
            if !here.contains(&place) { continue }
            let switch = SWITCHES.iter().position(|s| *s == place);
            let (row, _) = p.row(place, self.cursor == place, (x, y, w), sign, name, slot, if switch.is_some() { "" } else if v.words.right_to_left { "󰅁" } else { "󰅂" }, 0.0);
            if let Some(i) = switch { p.switch(right, y + row / 2.0, self.switches[i].at(v.now)) }
            y += row + gap;
            let why = match v.cards { Cards::Waiting => T("Waiting for your iPhone…"), Cards::Refused => T("Your iPhone doesn't share them. On it: Settings › Bluetooth › ⓘ next to this computer."), _ => continue };
            if place != CARDS { continue }
            let from = p.s(30.0);
            let l = p.label(v.words.say(why), hand((p.text * 0.9).round(), front).within(w - from - p.s(8.0)));
            p.text(&l, x + from, y - gap, 0.65);
            y += l.h + p.s(2.0);
        }
        if saved || self.brief && !only || !(self.typing || only) { return y - gap - y0 }
        let (x, w) = (x + p.s(8.0), w - 2.0 * p.s(8.0));
        y += p.s(4.0);
        let words = match v.passcode {
            Passcode::Wrong => T("The saved passcode didn't work. It won't be tried again, so the iPhone doesn't block itself. Type the right one."),
            Passcode::Unsaved => T("The passcode could not be saved in the keyring."),
            _ => T("Type your iPhone's passcode once. It is kept in this computer's encrypted keyring, and anyone using your open session will be able to open the iPhone."),
        };
        let l = p.label(v.words.say(words), hand((p.text * 0.9).round(), front).within(w));
        p.text(&l, x, y, 0.75);
        y += l.h + p.s(8.0);
        let field = rect(x, y, w, p.s(28.0));
        p.area(field, Spot::Field);
        p.shape(field, (front, 0.04), p.t.radius, Some(if self.field { (p.t.accent(), 1.0, 1.0) } else { (front, 0.4, 1.0) }));
        let (r, middle) = (p.text * 0.24, field.y + field.h / 2.0);
        if self.digits.is_empty() { let l = p.label(v.words.say("iPhone passcode"), hand(p.text, front)); p.text(&l, x + p.s(8.0), middle - l.h / 2.0, 0.5) }
        // Never more than how many there are.
        for i in 0..self.digits.len() { p.shape(rect(x + p.s(8.0) + i as f32 * r * 2.6, middle - r, 2.0 * r, 2.0 * r), (front, 1.0), r, None) }
        if self.field { p.shape(rect(x + p.s(8.0) + self.digits.len() as f32 * r * 2.6 - 1.0, middle - p.text * 0.62, 1.0, p.text * 1.24), (p.t.accent(), 1.0), 0.0, None) }
        y += field.h + p.s(8.0);
        let ready = (4..=12).contains(&self.digits.len());
        let save = p.choice(Spot::Save, x, y, v.words.say("Save"), true, ready && self.hot == Some(Spot::Save), ready && self.down == Some(Spot::Save), if ready { 1.0 } else { 0.5 });
        p.choice(Spot::Later, x + save + p.s(8.0), y, v.words.say("Later"), false, self.hot == Some(Spot::Later), self.down == Some(Spot::Later), 1.0);
        y + p.s(22.0) - y0
    }
    fn window(&self, p: &mut Page, v: &View, x: f32, y0: f32, w: f32) -> f32 {
        let (gap, right, front) = (p.s(2.0), x + w - p.s(8.0), p.t.front());
        let mut y = y0 + p.heading(T("Window"), x, y0) + gap;
        let names = [v.words.say("S"), v.words.say("M"), v.words.say("L")];
        let widths = names.map(|n| p.label(n, hand(p.text, front)).w + p.s(16.0));
        let all = widths.iter().sum::<f32>() + 2.0 * p.s(4.0);
        let (row, head) = p.row(SIZE, self.cursor == SIZE, (x, y, w), "󰁌", T("Size"), (all, p.s(22.0)), "", 0.0);
        let mut from = right - all;
        for (i, name) in names.into_iter().enumerate() {
            let s = Spot::Size(i);
            p.choice(s, from, (y + head) / 2.0 - p.s(22.0) / 2.0, name, Self::near(v) == Some(i), self.hot == Some(s), self.down == Some(s), 1.0);
            from += widths[i] + p.s(4.0);
        }
        y += row + gap;
        let worn = FRAMES.iter().position(|f| *f == v.settings.frame).unwrap_or(0);
        // The name of the one under the pointer, or of the one worn.
        let named = if let Some(Spot::Body(i)) = self.hot { i } else { worn };
        let size = p.s(22.0);
        let (row, below) = p.row(DRESS, self.cursor == DRESS, (x, y, w), "󰄜", T("Body"), (0.0, 0.0), v.words.say(BODIES[named].0), size);
        for (i, (_, colour)) in BODIES.iter().enumerate() {
            let r = rect(x + p.s(8.0) + i as f32 * (size + p.s(6.0)), below, size, size);
            let hot = self.hot == Some(Spot::Body(i));
            p.area(r, Spot::Body(i));
            let fill = match colour { 0 => (front, 0.04), 1 => (p.t.accent(), 1.0), c => ([(c >> 16) as f32 / 255.0, (c >> 8 & 255) as f32 / 255.0, (c & 255) as f32 / 255.0], 1.0) };
            p.shape(r, fill, p.t.radius, Some(if i == worn { (p.t.accent(), 1.0, 2.0) } else { (front, if hot { 0.8 } else { 0.4 }, 1.0) }));
            if *colour == 0 { let l = p.label(if i == 0 { "󰄜" } else { "󰜺" }, hand(p.text, front)); if p.real { let r = p.r(r); p.d.sign(&l, r, 1.0) } }
        }
        y + row - y0
    }
}

// ---------------------------------------------------------------- The arrival

/// What the window shows until the iPhone's picture is there: a field of small
/// blocks that waves run through, the name, and a few words.
pub struct Arrival {
    pub time: f32, pub shown: f32, pub gone: f32, calm: Ease,
    last: Option<Instant>,
    busy: bool, leaving: bool,
    button: Rect, pub hot: bool, down: bool,
    /// Where the name goes.
    pub name: Rect,
}
impl Default for Arrival { fn default() -> Self { Self { time: 0.0, shown: 0.0, gone: 0.0, calm: Ease::new(0.0), last: None, busy: true, leaving: false, button: Rect::default(), hot: false, down: false, name: Rect::default() } } }
/// The name's blocks, across and down.
pub const NAME: (f32, f32) = (95.0, 19.0);

/// The button that comes over the iPhone's picture while iOS asks for the
/// passcode, at the top: the keys and the way out are further down.
pub struct Offer { pub on: bool, out: Ease, hot: bool, down: bool, at: Rect }
impl Default for Offer { fn default() -> Self { Self { on: false, out: Ease::new(0.0), hot: false, down: false, at: Rect::default() } } }
impl Offer {
    pub fn covers(&self, x: f32, y: f32) -> bool { self.on && self.at.has(x, y) }
    pub fn over(&mut self, at: Option<(f32, f32)>) { self.hot = at.is_some_and(|(x, y)| self.covers(x, y)) }
    pub fn hot(&self) -> bool { self.hot }
    pub fn press(&mut self) { self.down = self.hot }
    pub fn release(&mut self) -> bool { std::mem::take(&mut self.down) && self.hot }
    pub fn tick(&mut self, now: Instant) { self.out.go(self.on as u8 as f32, if self.on { 180 } else { 120 }, CUBIC, now) }
    pub fn moving(&self, now: Instant) -> bool { self.out.moving(now) }
    #[cfg(test)]
    pub fn button(&self) -> Rect { self.at }
    pub fn draw(&mut self, d: &mut Draw, v: &View) {
        let (out, u, t) = (self.out.at(v.now), v.unit, v.theme);
        if out <= 0.0 { self.at = Rect::default(); return }
        let l = d.label(v.words.say(T("Enter my passcode")), hand((15.0 * u).round().max(11.0), t.on_accent()));
        let (w, h) = (l.w + 34.0 * u, l.h + 16.0 * u);
        self.at = rect(v.phone.x + (v.phone.w - w) / 2.0, v.phone.y + 60.0 * u, w, h);
        let (c, up) = (t.accent(), 8.0 * u * (1.0 - out));
        d.layer(None);
        d.veil = out;
        d.shape(rect(self.at.x, self.at.y - up, w, h), (if self.down && self.hot { c.map(|v| v * 0.8) } else if self.hot { c.map(|v| v + (1.0 - v) * 0.15) } else { c }, 1.0), t.radius, Some((t.back(), 0.5, 1.0)));
        d.text(&l, self.at.x + 17.0 * u, self.at.y - up + 8.0 * u, 1.0);
        d.veil = 1.0;
    }
}

/// What is dropped on the iPhone: that it can be let go there, how far it is, and what
/// became of it. None of it takes the iPhone's screen from the hand but the cross that stops it.
pub struct Parcel { pub over: bool, lit: Ease, now: Option<files::Parcel>, out: Ease, hush: Alarm, hot: bool, down: bool, cross: Rect }
impl Default for Parcel { fn default() -> Self { Self { over: false, lit: Ease::new(0.0), now: None, out: Ease::new(0.0), hush: Alarm::default(), hot: false, down: false, cross: Rect::default() } } }
impl Parcel {
    pub fn say(&mut self, p: files::Parcel) {
        use files::Parcel as P;
        match &p { P::Goes(_) | P::Later | P::Waits => self.hush.stop(), P::There { .. } => self.hush.set(3600), P::Not(words) => self.hush.set((words.len() as u64 * 85).max(4500)) }
        self.now = Some(p);
    }
    /// It is still on its way.
    pub fn goes(&self) -> bool { matches!(self.now, Some(files::Parcel::Goes(_) | files::Parcel::Later | files::Parcel::Waits)) }
    #[cfg(test)]
    pub fn said(&self) -> Option<&files::Parcel> { self.now.as_ref() }
    #[cfg(test)]
    pub fn cross(&self) -> Rect { self.cross }
    pub fn covers(&self, x: f32, y: f32) -> bool { self.cross.has(x, y) }
    pub fn over(&mut self, at: Option<(f32, f32)>) -> bool { let was = self.hot; self.hot = at.is_some_and(|(x, y)| self.covers(x, y)); self.hot != was }
    pub fn press(&mut self) { self.down = self.hot }
    pub fn release(&mut self) -> bool { std::mem::take(&mut self.down) && self.hot }
    pub fn next(&self) -> Option<Instant> { self.hush.0 }
    /// How dark the iPhone gets below.
    pub fn dark(&self, now: Instant) -> f32 { self.lit.at(now) }
    pub fn moving(&self, now: Instant) -> bool { self.lit.moving(now) || self.out.moving(now) }
    pub fn tick(&mut self, now: Instant) {
        self.lit.go(self.over as u8 as f32, if self.over { 160 } else { 120 }, CUBIC, now);
        self.hush.rings(now);
        let shows = self.goes() || self.hush.on();
        self.out.go(shows as u8 as f32, if shows { 200 } else { 160 }, CUBIC, now);
        if !shows && !self.out.moving(now) { self.now = None }
    }
    pub fn draw(&mut self, d: &mut Draw, v: &View) {
        use files::Parcel as P;
        let (p, u, t) = (v.phone, v.unit, v.theme);
        self.cross = Rect::default();
        d.layer(None);
        let out = self.out.at(v.now);
        if let Some(now) = self.now.as_ref().filter(|_| out > 0.0) {
            let words = match now {
                P::Later => v.words.say(T("Waiting for your iPhone…")).to_owned(), P::Goes(_) => v.words.say(T("Sending to the iPhone…")).to_owned(),
                P::Waits => v.words.say(T("Unlock the iPhone: the picture goes as soon as it is open.")).to_owned(), P::Not(why) => v.words.say(why).to_owned(),
                P::There { files: 0, .. } => v.words.say(T("Sent to Photos.")).to_owned(),
                P::There { photos, folder, .. } => v.words.say(if *photos == 0 { T("Sent to Files, in the folder “%1”.") } else { T("Sent to Photos, and to Files in the folder “%1”.") }).replacen("%1", folder, 1),
            };
            let (size, edge, cross) = ((13.5 * u).round().max(11.0), 14.0 * u, (26.0 * u).max(18.0));
            let part = if let P::Goes(part) = now && *part > 0.0 { Some(*part) } else { None };
            let goes = self.goes();
            let aside = if goes { cross + 6.0 * u } else { 0.0 };
            let most = (p.w - 40.0 * u).min(360.0 * u);
            let l = d.label(&words, hand(size, t.front()).within(most - 2.0 * edge - aside));
            let many = part.map(|a| d.label(&v.words.percent(a), hand(size, t.front())));
            let bar = if part.is_some() { 12.0 * u } else { 0.0 };
            // As wide as the longest percentage, or it would shake.
            let w = if part.is_some() { most } else { (l.w + 2.0 * edge + aside).min(most) };
            let h = (l.h + 20.0 * u).max(if goes { cross + 10.0 * u } else { 0.0 }) + bar;
            let r = rect(p.x + (p.w - w) / 2.0, p.bottom() - h - 34.0 * u + 10.0 * u * (1.0 - out), w, h);
            d.veil = out;
            d.shape(r, (t.back(), 1.0), t.radius, Some((t.front(), 0.4, 1.0)));
            let line = r.y + (h - bar - l.h) / 2.0;
            d.text(&l, r.x + edge, line, 1.0);
            if let Some(many) = many { d.text(&many, r.right() - edge - aside - many.w, line, 0.7) }
            if goes {
                self.cross = rect(r.right() - cross - 8.0 * u, r.y + (h - bar - cross) / 2.0, cross, cross);
                if self.hot { let (x, y) = self.cross.middle(); d.dot(x, y, cross / 2.0, (t.front(), if self.down { 0.3 } else { 0.16 }), None) }
                let sign = d.label("󰅖", hand((15.0 * u).round().max(11.0), t.front()));
                d.sign(&sign, self.cross, 0.8);
            }
            if let Some(part) = part {
                let (thick, round) = ((3.0 * u).max(2.0), if t.radius > 0.0 { 1.5 * u } else { 0.0 });
                let all = rect(r.x + edge, r.bottom() - 9.0 * u - thick, w - 2.0 * edge, thick);
                d.shape(all, (t.front(), 0.2), round, None);
                d.shape(rect(all.x, all.y, (all.w * part).max(thick), thick), (t.accent(), 1.0), round, None);
            }
            d.veil = 1.0;
        }
        let lit = self.lit.at(v.now);
        if lit > 0.0 {
            let w = (p.w - 56.0 * u).min(320.0 * u);
            let sign = d.label("󰕒", hand((38.0 * u).round(), t.accent()));
            let what = d.label(v.words.say(T("Drop to send")), hand((18.0 * u).round().max(12.0), t.front()).bold().within(w - 32.0 * u).centred());
            let to = d.label(v.words.say(T("Photos go to Photos, and the rest to Files.")), hand((13.0 * u).round().max(10.0), t.front()).within(w - 32.0 * u).centred());
            let (tall, gap) = (44.0 * u, 12.0 * u);
            let h = tall + what.h + to.h + 2.0 * gap + 44.0 * u;
            let size = 0.96 + 0.04 * lit;
            let r = rect(p.x + (p.w - w) / 2.0, p.y + (p.h - h) / 2.0, w, h);
            (d.stretch, d.around, d.veil) = (size, r.middle(), lit);
            d.shape(r, (t.back(), 1.0), t.radius, Some((t.accent(), 1.0, 2.0)));
            let mut y = r.y + 22.0 * u;
            d.sign(&sign, rect(r.x, y, w, tall), 1.0);
            y += tall + gap;
            d.text(&what, r.x + 16.0 * u, y, 1.0);
            y += what.h + gap;
            d.text(&to, r.x + 16.0 * u, y, 0.75);
            (d.stretch, d.veil) = (1.0, 1.0);
        }
    }
}

impl Arrival {
    pub fn here(&self) -> bool { self.gone < 1.0 }
    pub fn calm(&self, now: Instant) -> f32 { self.calm.at(now) }
    pub fn tick(&mut self, v: &View, sheet: bool) {
        self.leaving = v.open;
        if !self.leaving && self.gone > 0.0 { self.gone = 0.0; self.last = None }
        self.busy = !v.open && !matches!(v.status, Status::Failed(_) | Status::Asleep) && !matches!(v.status, Status::Pairing { step, .. } if step.waits()) && !Self::paused(v) && !sheet;
        self.calm.go(!self.busy as u8 as f32, 400, CUBIC, v.now);
        if !self.moving(v.now) { self.last = None }
    }
    /// It is only drawn while something is under way.
    pub fn moving(&self, now: Instant) -> bool { self.here() && (self.busy || self.leaving || self.shown < 1.0 || self.calm.moving(now)) }
    /// One picture further.
    pub fn step(&mut self, now: Instant) {
        let step = self.last.replace(now).map_or(0.0, |l| (now - l).as_secs_f32().min(0.1));
        self.time += step;
        self.shown = (self.shown + step / 0.9).min(1.0);
        if self.leaving { self.gone = (self.gone + step / 0.45).min(1.0) }
    }
    #[cfg(test)]
    pub fn button(&self) -> Rect { self.button }
    /// The iPhone is there, and was locked or taken in hand: it waits to be wanted again.
    pub fn paused(v: &View) -> bool { v.resting && matches!(v.status, Status::Waking | Status::Ready) }
    /// What its button says, when it has one. The others start again with what there is.
    fn way_on(v: &View) -> Option<&'static str> { match v.status { _ if Self::paused(v) => Some(T("Resume")), Status::Failed(_) => Some(T("Try again")), Status::Asleep => Some(T("Open")), Status::Pairing { step, another: true } if step.part().is_some() => Some(T("Cancel")), _ => None } }
    pub fn over(&mut self, at: Option<(f32, f32)>) { self.hot = at.is_some_and(|(x, y)| self.button.has(x, y)) }
    pub fn press(&mut self) -> bool { self.down = self.hot; self.down }
    pub fn release(&mut self) -> bool { std::mem::take(&mut self.down) && self.hot }

    pub fn failure(why: Why) -> &'static str {
        match why {
            Why::Lost | Why::NotFound => T("Your iPhone can't be found. It has to be on the same Wi-Fi as this computer."),
            Why::Unpaired => T("No iPhone is paired with this computer yet."),
            Why::Stranger => T("Another device answers in your iPhone's place. Nothing was sent to it."),
            Why::Closed => T("The iPhone ended the connection."),
            Why::Image => T("Your iPhone didn't take the developer image. Unlock it, leave its screen on, and try again."),
            Why::NoImage => T("The developer image for iOS is missing from ~/.local/share/omaphone/ddi."),
            Why::Mute => T("Your iPhone is plugged in, but nothing here speaks with it over the cable. The package usbmuxd is needed."),
            Why::Refused => T("Your iPhone refuses to be paired. Unlock it, plug it in again, and try again."),
            Why::Engine | Why::Other => T("The mirror could not start."),
        }
    }
    pub fn words(v: &View) -> &'static str {
        match v.status {
            Status::Failed(why) => Self::failure(why),
            Status::Pairing { step, .. } => step.words(),
            Status::Asleep => T("Closed while the computer slept."),
            Status::Returning => T("Connection lost. Getting your iPhone back…"),
            Status::Preparing => T("Preparing the iPhone, after its restart…"),
            Status::Held => T("Unlock your iPhone and leave its screen on, so that it can finish…"),
            Status::Connecting => T("Connecting…"),
            _ if Self::paused(v) => T("Paused: your iPhone is locked."),
            Status::Waking | Status::Ready => T("Opening your iPhone…"),
            _ => T("Looking for your iPhone…"),
        }
    }

    pub fn draw(&mut self, d: &mut Draw, v: &View) {
        let (p, u, t) = (v.phone, v.unit, v.theme);
        let dot = (p.w * 0.76 * d.scale / NAME.0).floor().max(1.0) / d.scale;
        let (w, h) = (dot * NAME.0, dot * NAME.1);
        self.name = rect(p.x + ((p.w - w) / 2.0).round(), p.y + (p.h * 0.42 - h / 2.0).round(), w, h);
        self.button = Rect::default();
        d.layer(None);
        if !self.here() { return }
        d.veil = 1.0 - (self.gone * 5.0).min(1.0);
        if d.veil <= 0.0 { d.veil = 1.0; return }
        let (width, gap) = (p.w - 72.0 * u, 18.0 * u);
        let mut y = self.name.bottom() + 26.0 * u;
        // A terminal's own way of saying that it is at work.
        // Where it stands, among the things to do by hand.
        if let Status::Pairing { step, .. } = v.status && let Some(part) = step.part() {
            let (long, thick, room) = (22.0 * u, (3.0 * u).max(2.0), 6.0 * u);
            let from = p.x + (p.w - 3.0 * long - 2.0 * room) / 2.0;
            for i in 0..3u8 { let at = if v.words.right_to_left { 2 - i } else { i }; d.shape(rect(from + at as f32 * (long + room), y, long, thick), if i < part { (t.accent(), 1.0) } else { (t.front(), 0.2) }, if t.radius > 0.0 { thick / 2.0 } else { 0.0 }, None) }
            y += thick + gap;
        }
        if self.busy {
            const TURNS: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
            let l = d.label(TURNS[(self.time * 12.5) as usize % 10], hand((22.0 * u).round().max(14.0), t.accent()));
            d.text(&l, p.x + (p.w - l.w) / 2.0, y, 1.0);
            y += l.h + gap;
        }
        let l = d.label(v.words.say(Self::words(v)), hand((14.0 * u).round().max(11.0), t.front()).within(width).centred());
        d.text(&l, p.x + 36.0 * u, y, 1.0);
        y += l.h + gap;
        if let Some(words) = Self::way_on(v) {
            let l = d.label(v.words.say(words), hand((14.0 * u).round().max(12.0), t.on_accent()));
            let (w, h) = (l.w + 32.0 * u, l.h + 16.0 * u);
            self.button = rect(p.x + (p.w - w) / 2.0, y, w, h);
            let c = t.accent();
            d.shape(self.button, (if self.down { c.map(|v| v * 0.8) } else if self.hot { c.map(|v| v + (1.0 - v) * 0.15) } else { c }, 1.0), t.radius, None);
            d.text(&l, self.button.x + 16.0 * u, self.button.y + 8.0 * u, 1.0);
        }
        d.veil = 1.0;
    }
}
