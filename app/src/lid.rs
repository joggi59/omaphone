//! The slider that iOS shows at the top of its screen as its light goes down, for the mirror.
//! It is on its way out as it comes, and nobody needs to see it. The window opens once it is
//! gone. When it comes later, the top of the picture stays as it was for that long: but never
//! over an app that has just opened, nor where a hand is.
use std::{sync::Arc, time::{Duration, Instant}};

use crate::{decoder::Picture, paint::Box4};

/// How much of the iPhone's length it covers, from its top, in squares of the decoder.
pub const PART: f32 = 0.2;
const SIDE: i32 = 64;
/// The longest the window waits with the iPhone ready behind it.
const MOST: Duration = Duration::from_millis(2400);

#[derive(Default)]
pub struct Lid {
    /// It is there until then, as far as is known.
    until: Option<Instant>,
    /// Since when the window waits for it.
    waits: Option<Instant>,
    /// Since when it lies there, over which part of the picture, and how that was; and what
    /// came below it.
    on: Option<(Instant, Box4, Arc<Picture>)>, below: Option<Box4>,
    /// The last picture.
    last: Option<Arc<Picture>>,
}

/// Where it lies in the upright picture of an iPhone that is held like this.
pub fn place((w, h): (i32, i32), turn: u8) -> Box4 {
    let deep = ((w.max(h) as f32 * PART / SIDE as f32).ceil() as i32 * SIDE).min(w.min(h) / 2 * 2);
    match turn % 4 { 1 => [0, 0, deep, h], 3 => { let x = (w - deep) / 2 * 2; [x, 0, w - x, h] } _ => [0, 0, w, deep] }
}
fn both(a: Box4, b: Box4) -> Option<Box4> {
    let (x, y) = (a[0].max(b[0]), a[1].max(b[1]));
    let (w, h) = ((a[0] + a[2]).min(b[0] + b[2]) - x, (a[1] + a[3]).min(b[1] + b[3]) - y);
    (w > 0 && h > 0).then_some([x, y, w, h])
}
/// What of `a` lies beside `b`.
fn beside(a: Box4, b: Box4) -> Vec<Box4> {
    let Some([x, y, w, h]) = both(a, b) else { return vec![a] };
    [[a[0], a[1], a[2], y - a[1]], [a[0], y + h, a[2], a[1] + a[3] - y - h], [a[0], y, x - a[0], h], [x + w, y, a[0] + a[2] - x - w, h]].into_iter().filter(|b| b[2] > 0 && b[3] > 0).collect()
}
/// Another app is there, or a page that moved: a tenth of what is beside it isn't the same any
/// more. The top of the one before doesn't belong there. What the encoder alone changes is less.
fn other(a: &Picture, b: &Picture, lid: Box4) -> bool {
    let (w, h) = b.size(0);
    let (mut all, mut apart) = (0, 0);
    for y in (8..h).step_by(16) {
        let (one, two) = (a.line(0, y), b.line(0, y));
        for x in (4..w).step_by(8).filter(|x| both([*x, y, 1, 1], lid).is_none()) { all += 1; apart += (one[x as usize].abs_diff(two[x as usize]) > 10) as i32 }
    }
    apart * 10 > all
}

impl Lid {
    /// Told of it.
    pub fn until(&mut self, t: Instant) { self.until = self.until.max(Some(t)) }
    #[cfg(test)]
    pub fn on(&self) -> bool { self.on.is_some() }
    pub fn next(&self) -> Option<Instant> { self.until.filter(|_| self.on.is_some()) }
    pub fn over(&self, now: Instant) -> bool { self.on.is_some() && self.until.is_none_or(|u| u <= now) }

    /// When the window may open. Nothing when it may now.
    pub fn holds(&mut self, now: Instant) -> Option<Instant> {
        let until = self.until.filter(|u| *u > now)?;
        let end = until.min(*self.waits.get_or_insert(now) + MOST);
        (end > now).then_some(end)
    }
    /// It opens, or won't.
    pub fn opens(&mut self, opens: bool, now: Instant) {
        if let Some(w) = self.waits.take() && opens { eprintln!("omaphone: opened {:.1} s later, once the slider of the iPhone's light had left", (now - w).as_secs_f32()) }
        self.forget();
    }
    fn forget(&mut self) { (self.on, self.below) = (None, None) }

    /// It is laid there.
    pub fn lay(&mut self, turn: u8, shows: (i32, i32), now: Instant) {
        if self.on.is_none() && let Some(last) = self.last.clone() { (self.on, self.below) = (Some((now, place(shows, turn), last)), None) }
    }

    /// A picture comes, with what changed in it. What of that can be shown.
    pub fn comes(&mut self, p: &Arc<Picture>, changed: Vec<Box4>, now: Instant) -> Vec<Box4> {
        self.last = Some(p.clone());
        let Some((_, lid, was)) = &self.on else { return changed };
        let (lid, size) = (*lid, p.size(0));
        if was.size(0) != size { self.forget(); return vec![[0, 0, size.0, size.1]] }
        let moved = other(was, p, lid);
        for b in changed.iter().filter_map(|b| both(*b, lid)) { self.below = Some(self.below.map_or(b, |a| { let (x, y) = (a[0].min(b[0]), a[1].min(b[1])); [x, y, (a[0] + a[2]).max(b[0] + b[2]) - x, (a[1] + a[3]).max(b[1] + b[3]) - y] })) }
        let rest = changed.into_iter().flat_map(|b| beside(b, lid));
        if moved { self.told(now, true); self.on = None; return rest.chain([lid]).collect() }
        rest.collect()
    }

    /// It is taken away: the picture that is there now, and the part to show again.
    pub fn lift(&mut self, now: Instant) -> Option<(Arc<Picture>, Box4)> {
        let early = self.until.is_some_and(|u| u > now);
        self.told(now, early);
        let (_, lid, _) = self.on.take()?;
        Some((self.last.clone()?, lid))
    }
    /// For the journal: when, where and how large, and never what.
    fn told(&mut self, now: Instant, early: bool) {
        let (Some((since, ..)), Some([x, y, w, h])) = (&self.on, self.below.take()) else { return };
        let (across, down) = self.last.as_ref().map_or((0, 0), |p| p.size(0));
        eprintln!("omaphone: the slider of the iPhone's light was kept out of sight for {:.1} s{}: {w} by {h} at {x}, {y} of {across} by {down}", (now - *since).as_secs_f32(), if early { ", then seen" } else { "" });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_the_top_however_it_lies() {
        assert_eq!(place((1320, 2868), 0), [0, 0, 1320, 576]);
        assert_eq!(place((1320, 2868), 1), [0, 0, 576, 2868]);
        assert_eq!(place((1320, 2868), 3), [744, 0, 576, 2868]);
        // In the size of a small window.
        assert_eq!(place((678, 1473), 0), [0, 0, 678, 320]);
        // Colours may come by pairs of pixels.
        for size in [(1179, 2556), (685, 1488), (750, 1334)] { for turn in 0..4 { let [x, y, w, h] = place(size, turn); assert!(x % 2 == 0 && y % 2 == 0 && x + w <= size.0 && y + h <= size.1, "{size:?} {turn}") } }
    }

    fn area(all: &[Box4]) -> i32 { all.iter().map(|b| b[2] * b[3]).sum() }
    #[test]
    fn all_but_what_it_covers() {
        let lid = [0, 0, 100, 50];
        assert_eq!(beside([0, 60, 100, 10], lid), [[0, 60, 100, 10]]);
        assert!(beside([10, 10, 20, 20], lid).is_empty());
        assert_eq!(beside([10, 40, 20, 20], lid), [[10, 50, 20, 10]]);
        assert_eq!(beside([90, 40, 20, 20], lid), [[90, 50, 20, 10], [100, 40, 10, 10]]);
        for a in [[3, 7, 200, 90], [0, 0, 100, 50], [99, 49, 2, 2], [50, 0, 10, 200]] {
            let (rest, cut) = (beside(a, lid), both(a, lid).map_or(0, |b| area(&[b])));
            assert_eq!(area(&rest) + cut, area(&[a]));
            assert!(rest.iter().all(|r| both(*r, lid).is_none()) && rest.iter().enumerate().all(|(i, r)| rest[..i].iter().all(|s| both(*r, *s).is_none())), "{rest:?}");
        }
    }

    #[test]
    fn it_opens_once_that_is_gone() {
        let (mut l, t) = (Lid::default(), Instant::now());
        let ms = Duration::from_millis;
        assert_eq!(l.holds(t), None);
        l.until(t + ms(900));
        assert_eq!(l.holds(t), Some(t + ms(900)));
        // Another one meanwhile; an earlier end changes nothing.
        l.until(t + ms(1500)); l.until(t + ms(100));
        assert_eq!(l.holds(t + ms(900)), Some(t + ms(1500)));
        assert_eq!(l.holds(t + ms(1500)), None);
        // Never forever.
        l.until(t + ms(9000));
        assert_eq!((l.holds(t + ms(1500)), l.holds(t + MOST)), (Some(t + MOST), None));
    }
}
