//! The iPhone's glass: turns the mouse and the touchpad into fingers.
//!
//!   one click            a tap, held or dragged as a finger would be
//!   two-finger slide     a finger that slides under the pointer, further when
//!                        they go faster. Another takes over when it runs out
//!                        of glass, and it leaves at their speed, so the iPhone
//!                        glides on by itself
//!   the same, starting   the iPhone's own edge gestures: home from the bottom,
//!   near an edge         back from the left, notifications from the top
//!   three fingers up     home, or the open apps when they rest on the way
//!   three fingers left   back in the app; they pull the page, so coming back
//!                        before letting go changes nothing
//!   three fingers right  forward, in the apps that have it
//!   three fingers down   the window's own settings, which follow them; up
//!                        puts them away
//!   pinch, Ctrl+wheel    two fingers, to zoom and turn
//!   a click on the home bar  home
//!   a right click            the window's own controls, under the pointer
use std::{collections::VecDeque, time::{Duration, Instant}};

use crate::{draw::Alarm, phone::{Button, Order, Side}};

// How far a finger on the glass goes for one that creeps on the touchpad, how
// much is added for one that flies, and the speed, in points a second, at which
// two thirds of that are there. Omarchy's own setting may halve what comes.
const SLIDE: f32 = 2.7;
const FURTHER: f32 = 1.2;
const QUICK: f32 = 1500.0;
/// What fingers that only rest on the touchpad may do: about half a point.
const LEAST: f32 = 1.6;
/// The iPhone only follows a finger that has gone ten of its points. The first
/// step covers them at once, so the page moves with the hand from the start.
const DEAF: f32 = 10.5;
/// The same as `SLIDE`, for three fingers.
const SWIPE: f32 = 2.4;
/// The shortest tap, in milliseconds: on a touchpad, one begins as it ends. The
/// iPhone never missed one of this length, and doesn't answer a shorter one sooner.
const TAP: u64 = 16;
// The bands where a slide starts at the very edge, which is where iOS looks for
// its own gestures.
const BOTTOM: f32 = 0.93;
const TOP: f32 = 0.055;
const EDGE: f32 = 0.07;
/// Where a finger from a side lands: apps look for it in the first thirteen of
/// the iPhone's points, and this is less than two.
const BORDER: f32 = 0.004;

type Spot = (f32, f32);

/// A move of two fingers: when, how far they went, and how far that took the one
/// on the glass.
#[derive(Clone, Copy)]
struct Step { at: u32, far: f32, by: Spot }

#[derive(Debug)]
pub enum Out { Say(Order), Pull(f32), LetGo }

#[derive(Clone, Copy, PartialEq, Default, Debug)]
enum Swipe { #[default] None, Unsure, Upward, Back, Forward, Settings }

#[derive(Default)]
pub struct Glass {
    /// Its size in the window's points, held as the picture is read, and how
    /// many quarters to the right that is from upright.
    pub size: (f32, f32),
    pub turn: u8,
    /// The size of the iPhone's points there, and how fast the user wants it to
    /// follow: 1 as it comes.
    pub unit: f32,
    pub speed: f32,
    /// The settings are out: three fingers up are for them.
    pub covered: bool,
    /// The iPhone takes no finger now: only the settings do.
    pub mute: bool,
    pub out: Vec<Out>,
    down: bool, moved: bool, near: bool, since_down: Option<Instant>,
    start: Spot, edge_start: Spot,
    touching: bool, edge: Option<Side>, side: bool, last: Spot,
    pair: Option<[f32; 4]>,
    /// Two fingers have one on the glass, where the pointer is; and what they did
    /// before their way was clear.
    sliding: bool, finger: Spot, aim: Spot, held: Spot, trail: VecDeque<Step>,
    owed: Spot,
    slide_end: Alarm, wheel: Alarm, tap: Alarm,
    swipe: Swipe, swiped: Spot, last_swipe: Spot, since: Option<Instant>,
    fling: Alarm, fling_by: Spot, fling_left: u8,
    pinching: bool, centre: Spot, spread: f32, angle: f32, pinch_end: Alarm,
}

fn far(a: Spot, b: Spot) -> f32 { (a.0 - b.0).hypot(a.1 - b.1) }
#[cfg(not(feature = "trial"))]
fn tap() -> u64 { TAP }
/// The trials say how long, to find out how short it can be.
#[cfg(feature = "trial")]
fn tap() -> u64 { crate::trial::tap().unwrap_or(TAP) }
/// Where a sliding finger can be, and where it can land.
fn within(p: Spot) -> Spot { (p.0.clamp(0.01, 0.99), p.1.clamp(0.03, 0.97)) }
fn landing(p: Spot) -> Spot { (p.0.clamp(0.1, 0.9), p.1.clamp(0.15, 0.85)) }

impl Glass {
    fn say(&mut self, o: Order) { self.out.push(Out::Say(o)) }
    fn part(&self, x: f32, y: f32) -> Spot { ((x / self.size.0.max(1.0)).clamp(0.0, 1.0), (y / self.size.1.max(1.0)).clamp(0.0, 1.0)) }
    fn on_phone(&self, p: Spot) -> Spot { match self.turn % 4 { 3 => (1.0 - p.1, p.0), 1 => (p.1, 1.0 - p.0), 2 => (1.0 - p.0, 1.0 - p.1), _ => p } }

    fn put(&mut self, p: Spot) {
        let p = self.on_phone(p);
        self.touching = true;
        self.last = (p.0.clamp(0.0, 1.0), p.1.clamp(0.0, 1.0));
        let (x, y) = self.last;
        self.say(match self.edge { Some(e) => Order::Edge(e, x, y), None => Order::Touch(x, y) })
    }
    /// The top and the bottom are the iPhone's own, which has to be told. It would
    /// keep a finger from one of its sides for itself just as well, when going back
    /// and forward is for the app to see: there it is a finger like any other,
    /// that lands on the very border.
    fn put_from_edge(&mut self, p: Spot) {
        self.lift();
        if p.1 > 0.0 && p.1 < 1.0 { (self.side, self.finger) = (true, (p.0.clamp(BORDER, 1.0 - BORDER), p.1)); return self.put(self.finger) }
        let q = self.on_phone(p);
        self.edge = if q.1 >= 1.0 { Some(Side::Bottom) } else if q.1 <= 0.0 { Some(Side::Top) } else if q.0 <= 0.0 { Some(Side::Left) } else if q.0 >= 1.0 { Some(Side::Right) } else { None };
        self.put(p)
    }
    fn lift(&mut self) {
        let (x, y) = self.last;
        let edge = self.edge.take();
        self.side = false;
        if std::mem::take(&mut self.touching) { self.say(match edge { Some(e) => Order::EdgeLift(e, x, y), None => Order::Lift(x, y) }) }
    }
    fn two(&mut self, a: Spot, b: Spot) {
        let c = |v: f32| v.clamp(0.01, 0.99);
        self.lift();
        let p = [c(a.0), c(a.1), c(b.0), c(b.1)];
        self.pair = Some(p);
        self.say(Order::Two(p));
    }
    fn lift_two(&mut self) { if let Some(p) = self.pair.take() { self.say(Order::TwoLift(p)) } }
    /// Whether a finger is on it now.
    pub fn busy(&self) -> bool { self.touching || self.pair.is_some() || self.down }

    /// The iPhone is gone, or locked: no finger is left on it.
    pub fn clear(&mut self) { *self = Self { size: self.size, turn: self.turn, covered: self.covered, unit: self.unit, speed: self.speed, ..Default::default() } }
    /// Nobody sees any more what lies under them: all fingers leave it, where they are.
    pub fn leave(&mut self) {
        self.lift();
        self.lift_two();
        let out = std::mem::take(&mut self.out);
        self.clear();
        self.out = out;
    }
    /// What was about to end by itself ends now.
    fn settle(&mut self) { if self.tap.on() || self.fling.on() { self.tap.stop(); self.fling.stop(); self.lift() } }

    pub fn press(&mut self, x: f32, y: f32) {
        self.end_slide();
        let mut p = self.part(x, y);
        (self.start, self.down, self.moved, self.since_down) = (p, true, false, Some(Instant::now()));
        // A drag that starts within a few pixels of an edge starts at the edge.
        // It isn't known yet to be one: a tap there stays a tap.
        if p.1 > 0.985 { p.1 = 1.0 } else if p.1 < 0.01 { p.1 = 0.0 } else if p.0 < 0.02 { p.0 = 0.0 } else if p.0 > 0.98 { p.0 = 1.0 }
        self.near = p != self.start;
        self.edge_start = p;
        if !self.near { self.put(p) }
    }
    pub fn motion(&mut self, x: f32, y: f32) {
        if !self.down { return }
        let p = self.part(x, y);
        if far(p, self.start) > 0.01 { self.moved = true }
        if !self.moved { return }
        if std::mem::take(&mut self.near) { self.put_from_edge(self.edge_start) }
        self.put(p)
    }
    pub fn release(&mut self) {
        if !std::mem::take(&mut self.down) { return }
        let near = std::mem::take(&mut self.near);
        // The bar at the bottom: the home button does it, and no finger is left
        // there meanwhile.
        if !self.moved && self.start.1 > 0.975 && (self.start.0 - 0.5).abs() < 0.2 { self.lift(); return self.say(Order::Press(Button::Home)) }
        // On a touchpad a tap begins as it ends, and the iPhone may miss one that
        // short: it stays down a moment.
        let (long, least) = (self.since_down.map_or(0, |t| t.elapsed().as_millis() as u64), tap());
        if near { self.put(self.start); self.tap.set(least) } else if long < least { self.tap.set(least - long) } else { self.lift() }
    }
    pub fn cancel(&mut self) { if std::mem::take(&mut self.down) { self.near = false; self.lift() } }

    /// By so much of the glass, from where the pointer is.
    fn slide(&mut self, mut by: Spot) {
        if !self.sliding {
            self.settle();
            // The very first move may go astray, and one that small isn't seen.
            // Nothing touches the glass before its way is clear: a finger that
            // came and went on the spot would be a tap.
            by = (self.held.0 + by.0, self.held.1 + by.1);
            let ((w, h), at) = (self.size, self.aim);
            let (x, y) = (by.0 * w, by.1 * h);
            let far = x.hypot(y);
            if far < LEAST { self.held = by; return }
            (self.held, self.sliding) = ((0.0, 0.0), true);
            // Which way it leaves also tells whether it is an edge gesture.
            let upright = y.abs() >= x.abs();
            let edge = if upright && y < 0.0 && at.1 > BOTTOM { Some((at.0, 1.0)) } else if upright && y > 0.0 && at.1 < TOP { Some((at.0, 0.0)) } else if !upright && x > 0.0 && at.0 < EDGE { Some((0.0, at.1)) } else if !upright && x < 0.0 && at.0 > 1.0 - EDGE { Some((1.0, at.1)) } else { None };
            if let Some(from) = edge { self.finger = from; self.put_from_edge(from) } else {
                let first = 1.0 + DEAF * self.unit / far;
                by = (by.0 * first, by.1 * first);
                let next = (at.0 + by.0, at.1 + by.1);
                self.finger = if at == within(at) && next == within(next) { at } else { landing(at) };
                self.put(self.finger)
            }
        }
        self.go_on(by)
    }
    /// One step further. A finger that runs out of glass is joined by another,
    /// where the pointer is, and leaves it the rest, as two thumbs do: a long
    /// scroll never stops, nor loses its speed.
    fn go_on(&mut self, by: Spot) {
        let next = (self.finger.0 + by.0, self.finger.1 + by.1);
        // One that comes from an edge is alone to the end: a second would undo
        // what it began.
        let alone = self.edge.is_some() || self.side;
        let most = if alone { (next.0.clamp(0.0, 1.0), next.1.clamp(0.0, 1.0)) } else { within(next) };
        self.finger = if most == next || alone { most } else {
            let to = landing(self.aim);
            let (a, b) = (self.on_phone(most), self.on_phone(to));
            self.last = b;
            self.say(Order::Relay([a.0, a.1, b.0, b.1]));
            within((to.0 + next.0 - most.0, to.1 + next.1 - most.1))
        };
        self.put(self.finger)
    }
    fn end_slide(&mut self) {
        self.settle();
        self.slide_end.stop();
        self.wheel.stop();
        (self.owed, self.held) = ((0.0, 0.0), (0.0, 0.0));
        self.trail.clear();
        if std::mem::take(&mut self.sliding) { self.lift() }
    }
    /// Two fingers on the touchpad; `None` when they leave it. `at` is its own
    /// clock, in milliseconds.
    pub fn slid(&mut self, x: f32, y: f32, by: Option<(f32, f32)>, ctrl: bool, at: u32) {
        if self.down || (self.pinching && !ctrl) { return }
        let Some(by) = by else { return self.let_go(at) };
        self.aim = self.part(x, y);
        if ctrl { return self.zoom(self.aim, by.1 * 12.0) }
        let by = self.paced(by, at);
        self.slide(by);
        // A touchpad says when the fingers leave it. This covers what doesn't.
        self.slide_end.set(2000);
    }
    /// A hand that creeps is followed closely, one that flies takes the page much
    /// further. Its speed is that of a moment: moves come in bunches.
    fn paced(&mut self, by: (f32, f32), at: u32) -> Spot {
        let far = by.0.hypot(by.1);
        while self.trail.front().is_some_and(|s| at.wrapping_sub(s.at) > 64) { self.trail.pop_front(); }
        let (gone, long) = self.trail.iter().map(|s| (s, at.wrapping_sub(s.at))).filter(|(_, ago)| *ago < 40).fold((far, 8), |(gone, long), (s, ago)| (gone + s.far, long.max(ago + 8)));
        let gain = SLIDE * self.speed * (1.0 + FURTHER * (1.0 - (-gone * 1000.0 / long as f32 / QUICK).exp()));
        let by = (by.0 * gain / self.size.0, by.1 * gain / self.size.1);
        self.trail.push_back(Step { at, far, by });
        by
    }
    /// The iPhone glides on at the speed a finger leaves with. Those on a touchpad
    /// slow down as they lift, which isn't meant: what still moved leaves at the
    /// best pace of its last moments. What rested is let go where it is.
    fn let_go(&mut self, at: u32) {
        let Some(last) = self.trail.back().map(|s| s.at).filter(|l| self.sliding && at.wrapping_sub(*l) <= 60) else { return self.end_slide() };
        let long = last.wrapping_sub(self.trail[0].at) + 8;
        let pace = |ms: u32| { let (x, y) = self.trail.iter().filter(|s| last.wrapping_sub(s.at) < ms).fold((0.0, 0.0), |(x, y), s| (x + s.by.0, y + s.by.1)); let ms = ms.min(long) as f32; (x / ms, y / ms) };
        let speed = |v: Spot| (v.0 * self.size.0).hypot(v.1 * self.size.1);
        let (now, lately) = (pace(24), pace(64));
        let (x, y) = if speed(now) > speed(lately) { now } else { lately };
        self.slide_end.stop();
        self.trail.clear();
        self.sliding = false;
        (self.fling_by, self.fling_left) = ((x * 8.0, y * 8.0), 3);
        self.flung()
    }
    /// A mouse wheel jumps by notches: the finger walks each one instead.
    pub fn wheeled(&mut self, x: f32, y: f32, by: (f32, f32), ctrl: bool) {
        if self.down || (self.pinching && !ctrl) { return }
        self.aim = self.part(x, y);
        if ctrl { return self.zoom(self.aim, by.1 * 120.0) }
        let notch = 150.0 * self.speed;
        self.owed = (self.owed.0 + by.0 * notch / self.size.0, self.owed.1 + by.1 * notch / self.size.1);
        if !self.wheel.on() { self.wheel.set(0) }
    }
    fn zoom(&mut self, at: Spot, by: f32) {
        if !self.pinching { self.pinch_begin(at) }
        self.pinch_by(1.0018f32.powf(by), 0.0);
        self.pinch_end.set(180);
    }

    pub fn swipe(&mut self) { self.settle(); (self.swipe, self.swiped, self.last_swipe) = (Swipe::Unsure, (0.0, 0.0), (0.0, 0.0)) }
    pub fn swipe_by(&mut self, dx: f32, dy: f32) {
        if self.swipe == Swipe::None { return }
        self.swiped = (self.swiped.0 + dx, self.swiped.1 + dy);
        self.last_swipe = (self.last_swipe.0 * 0.5 + dx * 0.5, self.last_swipe.1 * 0.5 + dy * 0.5);
        self.since = Some(Instant::now());
        let (x, y) = self.swiped;
        let mut landed = false;
        if self.swipe == Swipe::Unsure && x.hypot(y) > 8.0 {
            let across = x.abs() > y.abs();
            if across && self.mute { self.swipe = Swipe::None; return }
            self.swipe = if across { if x < 0.0 { Swipe::Back } else { Swipe::Forward } } else if y < 0.0 && !self.covered { Swipe::Upward } else { Swipe::Settings };
            self.end_slide();
            // Where the iPhone's own gestures start: its edges.
            if self.swipe == Swipe::Upward { self.put_from_edge((0.5, 1.0)) } else if across { self.put_from_edge((if self.swipe == Swipe::Back { 0.0 } else { 1.0 }, 0.5)); landed = true }
        }
        let ((w, h), far) = (self.size, SWIPE * self.speed);
        self.finger = match self.swipe {
            Swipe::Upward => (0.5 + x / w, 1.0 + y * far / h),
            // The iPhone's finger goes the other way: back pulls the page to the
            // right.
            Swipe::Back => ((-x * far / w).max(0.0), 0.5),
            Swipe::Forward => (1.0 - (x * far / w).max(0.0), 0.5),
            Swipe::Settings => return self.out.push(Out::Pull(dy)),
            _ => return,
        };
        // An app looks at where the finger landed: it is seen there first, and
        // goes on with the next move.
        if !landed { self.put(self.finger) }
    }
    /// The iPhone looks at how fast the finger leaves: one that slows down first
    /// opens the list of apps instead of going home. Three fingers on a touchpad
    /// do slow down before they lift, so what still moved is given its speed
    /// back. What rested, or was on its way back, is let go where it is.
    pub fn swipe_end(&mut self) {
        let moving = self.since.take().is_some_and(|t| t.elapsed() < Duration::from_millis(110));
        let (x, y) = self.last_swipe;
        let (onward, by) = match std::mem::take(&mut self.swipe) {
            Swipe::Settings => return self.out.push(Out::LetGo),
            Swipe::Upward => (-y, (0.0, -0.07)), Swipe::Back => (-x, (0.09, 0.0)), Swipe::Forward => (x, (-0.09, 0.0)),
            _ => return,
        };
        if !moving || onward <= 0.0 {
            // One that only landed goes where the hand took it: on the spot, it
            // would be a tap.
            if self.side { self.put(self.finger) }
            return self.lift()
        }
        (self.fling_by, self.fling_left) = (by, 5);
        self.flung();
    }
    fn flung(&mut self) {
        self.go_on(self.fling_by);
        self.fling_left -= 1;
        if self.fling_left == 0 { self.fling.stop(); self.lift() } else { self.fling.set(8) }
    }

    pub fn pinch(&mut self, x: f32, y: f32) { self.settle(); self.centre = self.part(x, y); let at = self.centre; self.pinch_begin(at) }
    fn pinch_begin(&mut self, at: Spot) {
        self.end_slide();
        (self.pinching, self.spread, self.angle) = (true, 1.0, 0.0);
        // Both fingers need room to move apart and together.
        self.centre = (at.0.clamp(0.25, 0.75), at.1.clamp(0.2, 0.8));
        self.pinch_by(1.0, 0.0)
    }
    pub fn pinch_by(&mut self, scale: f32, degrees: f32) {
        if !self.pinching { return }
        self.spread = (self.spread * scale).clamp(0.18, 5.0);
        self.angle += degrees;
        let (w, h) = self.size;
        let (reach, angle) = (0.16 * w * self.spread, (self.angle - 52.0).to_radians());
        let arm = (reach * angle.cos() / w, reach * angle.sin() / h);
        let (a, b) = (self.on_phone((self.centre.0 - arm.0, self.centre.1 - arm.1)), self.on_phone((self.centre.0 + arm.0, self.centre.1 + arm.1)));
        self.two(a, b)
    }
    pub fn pinch_end(&mut self) { self.pinch_end.stop(); if std::mem::take(&mut self.pinching) { self.lift_two() } }

    pub fn next(&self) -> Option<Instant> { [self.slide_end, self.wheel, self.tap, self.fling, self.pinch_end].iter().filter_map(|a| a.0).min() }
    pub fn tick(&mut self, now: Instant) {
        if self.slide_end.rings(now) { self.end_slide() }
        if self.pinch_end.rings(now) { self.pinch_end() }
        if self.tap.rings(now) { self.lift() }
        if self.fling.rings(now) { self.flung() }
        if self.wheel.rings(now) {
            if self.owed.0.abs() + self.owed.1.abs() < 0.002 { return self.end_slide() }
            let part = (self.owed.0 * 0.3, self.owed.1 * 0.3);
            self.owed = (self.owed.0 - part.0, self.owed.1 - part.1);
            self.wheel.set(8);
            self.slide(part);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn glass() -> Glass { Glass { size: (400.0, 800.0), unit: 1.0, speed: 1.0, ..Default::default() } }
    /// What was said, as short words.
    fn said(g: &mut Glass) -> Vec<String> {
        g.out.drain(..).map(|o| match o {
            Out::Say(Order::Touch(x, y)) => format!("c {x:.2} {y:.2}"), Out::Say(Order::Lift(x, y)) => format!("r {x:.2} {y:.2}"),
            Out::Say(Order::Relay(p)) => format!("l {:.2} {:.2} {:.2} {:.2}", p[0], p[1], p[2], p[3]),
            Out::Say(Order::Edge(s, x, y)) => format!("e {s:?} {x:.2} {y:.2}"), Out::Say(Order::EdgeLift(s, x, y)) => format!("f {s:?} {x:.2} {y:.2}"),
            Out::Say(Order::Two(p)) => format!("m {:.2} {:.2} {:.2} {:.2}", p[0], p[1], p[2], p[3]), Out::Say(Order::TwoLift(_)) => "n".into(),
            Out::Say(o) => format!("{o:?}"), Out::Pull(v) => format!("pull {v}"), Out::LetGo => "let go".into(),
        }).collect()
    }
    fn wait(g: &mut Glass) { while let Some(t) = g.next() { g.tick(t) } }

    fn orders(g: &mut Glass) -> Vec<Order> { g.out.drain(..).filter_map(|o| match o { Out::Say(o) => Some(o), _ => None }).collect() }
    /// How far down each step of the finger went, in points, whoever does it.
    fn steps(o: &[Order], high: f32) -> Vec<f32> {
        let (mut at, mut all) = (None, Vec::new());
        for o in o {
            let to = match o { Order::Touch(_, y) | Order::Edge(_, _, y) => *y, Order::Relay(p) => { all.push((p[1] - at.unwrap()) * high); at = Some(p[3]); continue } _ => continue };
            if let Some(from) = at { all.push((to - from) * high) }
            at = Some(to);
        }
        all
    }
    /// Two fingers over the middle, so many steps of so much every 8 ms, then away.
    fn swept(g: &mut Glass, many: u32, by: f32, rest: u32) -> Vec<Order> {
        let (x, y) = (g.size.0 / 2.0, g.size.1 / 2.0);
        for i in 0..many { g.slid(x, y, Some((0.0, by)), false, i * 8) }
        g.slid(x, y, None, false, (many - 1) * 8 + rest);
        wait(g);
        orders(g)
    }

    #[test]
    fn a_click_is_a_tap() {
        let mut g = glass();
        g.press(200.0, 400.0); g.motion(201.0, 400.0); g.release();
        // One that ends as it begins stays down for a moment.
        assert_eq!(said(&mut g), ["c 0.50 0.50"]);
        assert!(g.next().is_some_and(|t| t <= Instant::now() + Duration::from_millis(TAP)));
        wait(&mut g);
        assert_eq!(said(&mut g), ["r 0.50 0.50"]);
        // A longer one is let go at once.
        g.press(200.0, 400.0);
        g.since_down = Some(Instant::now() - Duration::from_millis(80));
        g.release();
        assert_eq!(said(&mut g), ["c 0.50 0.50", "r 0.50 0.50"]);
        // Two in a row are two.
        for _ in 0..2 { g.press(200.0, 400.0); g.release() }
        wait(&mut g);
        assert_eq!(said(&mut g), ["c 0.50 0.50", "r 0.50 0.50", "c 0.50 0.50", "r 0.50 0.50"]);
    }
    #[test]
    fn a_drag_follows_the_pointer() { let mut g = glass(); g.press(200.0, 400.0); g.motion(200.0, 200.0); g.release(); wait(&mut g); assert_eq!(said(&mut g), ["c 0.50 0.50", "c 0.50 0.25", "r 0.50 0.25"]) }
    #[test]
    fn a_drag_from_a_side_is_the_apps_to_see() { let mut g = glass(); g.press(2.0, 400.0); assert!(said(&mut g).is_empty()); g.motion(100.0, 400.0); g.release(); wait(&mut g); assert_eq!(said(&mut g), ["c 0.00 0.50", "c 0.25 0.50", "r 0.25 0.50"]) }
    #[test]
    fn a_tap_near_an_edge_stays_a_tap() { let mut g = glass(); g.press(4.0, 400.0); g.release(); wait(&mut g); assert_eq!(said(&mut g), ["c 0.01 0.50", "r 0.01 0.50"]) }
    #[test]
    fn a_click_on_the_home_bar_goes_home() { let mut g = glass(); g.press(200.0, 785.0); g.release(); assert_eq!(said(&mut g), ["c 0.50 0.98", "r 0.50 0.98", "Press(Home)"]) }
    #[test]
    fn two_fingers_take_the_page_along_from_the_start() {
        let mut g = glass();
        // Less than a point is nothing yet, and nothing touches the glass.
        g.slid(200.0, 400.0, Some((0.0, -0.3)), false, 0);
        assert!(orders(&mut g).is_empty());
        // It lands where the pointer is, and what the iPhone ignores is covered
        // at once: ten of its points, here as large as the window's.
        g.slid(200.0, 400.0, Some((0.0, -0.7)), false, 8);
        let o = orders(&mut g);
        assert!(matches!(o[..], [Order::Touch(0.5, 0.5), Order::Touch(0.5, _)]), "{o:?}");
        let first = -steps(&o, 800.0)[0];
        assert!((first - DEAF - 1.0 * SLIDE).abs() < 0.3, "{first}");
        // At rest it is let go where it is, without a glide.
        g.slid(200.0, 400.0, None, false, 200);
        assert!(matches!(orders(&mut g)[..], [Order::Lift(..)]));
        // Fingers that come and go on the spot are no tap.
        g.slid(200.0, 400.0, Some((0.4, 0.2)), false, 300);
        g.slid(200.0, 400.0, None, false, 304);
        wait(&mut g);
        assert!(orders(&mut g).is_empty());
    }
    #[test]
    fn a_hand_that_flies_takes_the_page_further() {
        let gone = |by: f32, speed: f32| { let mut g = Glass { speed, ..glass() }; -steps(&swept(&mut g, 6, by, 300), 800.0).iter().sum::<f32>() - DEAF };
        // By how much the hand's own way is multiplied, as it goes faster.
        let by = [0.5, 3.0, 10.0].map(|v| gone(-v, 1.0) / (6.0 * v));
        assert!((2.7..2.9).contains(&by[0]) && (3.2..3.6).contains(&by[1]) && (4.2..4.8).contains(&by[2]), "{by:?}");
        assert!((gone(-3.0, 2.0) / gone(-3.0, 1.0) - 2.0).abs() < 0.01);
    }
    #[test]
    fn it_glides_on_at_the_speed_of_the_fingers() {
        let mut g = glass();
        let s = steps(&swept(&mut g, 8, -6.0, 12), 800.0);
        // Three steps after the fingers, as long as theirs.
        assert!(s.len() == 11 && s[8..].iter().all(|v| (v - s[7]).abs() < 1.0) && s[7] < -12.0, "{s:?}");
        // The hand slows down as it lifts: its best pace counts.
        for (i, by) in [-6.0, -6.0, -6.0, -6.0, -2.0, -1.0].into_iter().enumerate() { g.slid(200.0, 400.0, Some((0.0, by)), false, 1000 + i as u32 * 8) }
        g.slid(200.0, 400.0, None, false, 1050);
        wait(&mut g);
        let s = steps(&orders(&mut g), 800.0);
        assert!(s.len() == 9 && s[8] < 3.0 * s[5], "{s:?}");
    }
    #[test]
    fn a_long_slide_passes_from_finger_to_finger() {
        let mut g = glass();
        let o = swept(&mut g, 40, -14.0, 12);
        // It lands once and leaves once; in between, others take over where the
        // pointer is.
        assert!(matches!(o[0], Order::Touch(0.5, 0.5)) && o.iter().filter(|o| matches!(o, Order::Lift(..))).count() == 1, "{o:?}");
        let relays: Vec<_> = o.iter().filter_map(|o| match o { Order::Relay(p) => Some(*p), _ => None }).collect();
        assert!(relays.len() >= 3 && relays.iter().all(|r| *r == [0.5, 0.03, 0.5, 0.5]), "{relays:?}");
        // Nothing of the way is lost, whoever covers it.
        let far = -steps(&o, 800.0).iter().sum::<f32>();
        let mut alone = Glass { size: (400.0, 80000.0), ..glass() };
        let whole = -steps(&swept(&mut alone, 40, -14.0, 12), 80000.0).iter().sum::<f32>();
        assert!(whole > 1500.0 && (far - whole).abs() < 1.0, "{far} {whole}");
    }
    #[test]
    fn a_slide_near_a_border_has_room() {
        // Under the pointer there is no room for it: it starts a little further.
        let mut g = glass();
        g.slid(200.0, 48.0, Some((0.0, -8.0)), false, 0);
        let s = said(&mut g);
        assert!(s[0] == "c 0.50 0.15" && !s.iter().any(|s| s.starts_with('l')), "{s:?}");
    }
    #[test]
    fn forgotten_fingers_leave_by_themselves() { let mut g = glass(); g.slid(200.0, 400.0, Some((0.0, -40.0)), false, 0); wait(&mut g); assert!(said(&mut g).last().unwrap().starts_with('r')) }
    #[test]
    fn a_slide_up_from_the_bottom_goes_home() {
        let mut g = glass();
        g.slid(200.0, 780.0, Some((0.0, -40.0)), false, 0);
        g.slid(200.0, 780.0, None, false, 8);
        wait(&mut g);
        let s = said(&mut g);
        assert!(s[0] == "e Bottom 0.50 1.00" && s.last().unwrap().starts_with("f Bottom 0.50 0.") && s.iter().all(|s| !s.starts_with('l')), "{s:?}");
        // It leaves with the speed of the hand too, and never out of the glass.
        let to = |s: &String| s.rsplit(' ').next().unwrap().parse::<f32>().unwrap();
        assert!(to(s.last().unwrap()) < to(&s[1]), "{s:?}");
    }
    #[test]
    fn three_fingers_up_go_home_with_their_speed() {
        let mut g = glass();
        g.swipe();
        for _ in 0..5 { g.swipe_by(0.0, -20.0) }
        g.swipe_end();
        wait(&mut g);
        let s = said(&mut g);
        assert_eq!(s[0], "e Bottom 0.50 1.00");
        assert_eq!(s.last().unwrap(), "f Bottom 0.50 0.35");
        // At rest, they are let go where they are.
        g.swipe();
        for _ in 0..5 { g.swipe_by(0.0, -20.0) }
        g.since = Some(Instant::now() - Duration::from_millis(200));
        g.swipe_end();
        assert_eq!(said(&mut g).last().unwrap(), "f Bottom 0.50 0.70");
    }
    #[test]
    fn three_fingers_left_go_back_and_right_forward() {
        let mut g = glass();
        g.swipe(); g.swipe_by(-30.0, 2.0); g.swipe_by(-30.0, 0.0); g.swipe_end(); wait(&mut g);
        let s = said(&mut g);
        assert_eq!((s[0].as_str(), s.last().unwrap().as_str()), ("c 0.00 0.50", "r 0.81 0.50"));
        g.swipe(); g.swipe_by(30.0, 2.0); g.swipe_end(); wait(&mut g);
        assert_eq!(said(&mut g)[0], "c 1.00 0.50");
        // However far the hand goes, one finger goes all the way, and alone.
        for (by, end) in [(-60.0, "r 1.00 0.50"), (60.0, "r 0.00 0.50")] {
            g.swipe(); for _ in 0..8 { g.swipe_by(by, 0.0) } g.swipe_end(); wait(&mut g);
            let s = said(&mut g);
            assert!(s.iter().all(|s| !s.starts_with('l')) && s.iter().filter(|s| s.starts_with('r')).count() == 1 && s.last().unwrap() == end, "{s:?}");
        }
        // It is seen at the border before it goes anywhere, and one that stops
        // right there is no tap.
        g.swipe(); g.swipe_by(-12.0, 0.0);
        assert_eq!(said(&mut g), ["c 0.00 0.50"]);
        std::thread::sleep(Duration::from_millis(120));
        g.swipe_end(); wait(&mut g);
        assert_eq!(said(&mut g), ["c 0.07 0.50", "r 0.07 0.50"]);
        // On its side, the glass still has its own top and bottom.
        g.turn = 1;
        g.swipe(); g.swipe_by(-30.0, 0.0); g.swipe_end(); wait(&mut g);
        assert!(said(&mut g).iter().all(|s| !s.starts_with('e')));
        g.swipe(); g.swipe_by(0.0, -30.0); g.swipe_end(); wait(&mut g);
        assert!(said(&mut g)[0].starts_with("e Right 1.00"));
    }
    #[test]
    fn three_fingers_down_pull_the_settings() { let mut g = glass(); g.swipe(); g.swipe_by(0.0, 12.0); g.swipe_by(0.0, 5.0); g.swipe_end(); assert_eq!(said(&mut g), ["pull 12", "pull 5", "let go"]); g.covered = true; g.swipe(); g.swipe_by(0.0, -12.0); assert_eq!(said(&mut g), ["pull -12"]) }
    #[test]
    fn a_wheel_walks_its_notch() { let mut g = glass(); g.wheeled(200.0, 400.0, (0.0, -1.0), false); wait(&mut g); let s = said(&mut g); assert!(s.len() > 8, "{s:?}"); let far = (0.5 - s[s.len() - 2].rsplit(' ').next().unwrap().parse::<f32>().unwrap()) * 800.0; assert!((far - 150.0 - DEAF).abs() < 6.0 && s.last().unwrap().starts_with('r'), "{far} {s:?}") }
    #[test]
    fn a_pinch_has_two_fingers() { let mut g = glass(); g.pinch(200.0, 400.0); g.pinch_by(1.5, 0.0); g.pinch_end(); let s = said(&mut g); assert_eq!((s.len(), s[2].as_str()), (3, "n")); g.wheeled(200.0, 400.0, (0.0, 1.0), true); wait(&mut g); let s = said(&mut g); assert!(s[0].starts_with('m') && s.last().unwrap() == "n") }
    #[test]
    fn turned_the_finger_still_lands_where_it_points() {
        for (turn, at) in [(1, "c 0.25 0.90"), (2, "c 0.90 0.75"), (3, "c 0.75 0.10")] { let mut g = Glass { turn, ..glass() }; g.press(40.0, 200.0); assert_eq!(said(&mut g), [at], "{turn}") }
    }
}
