//! When to call the iPhone, and what for. What was copied last counts, wherever that was.
//! No clock runs while nothing is copied.
use std::time::{Duration, Instant};

use crate::advert::Said;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Do { Pull, Push }
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum End {
    /// What was copied there is here now, or the other way round.
    Done,
    /// Nothing new was there.
    Same,
    Failed,
    /// The mirror is open, and does all this itself.
    Mirror,
}

/// Several copies in a row are one, and so are two of the iPhone's words.
const CALM: Duration = Duration::from_millis(400);
const APART: Duration = Duration::from_millis(1500);
/// How long a copy waits for the iPhone to be opened.
const KEPT: Duration = Duration::from_secs(600);
/// Heard open this long ago, it still is.
const FRESH: Duration = Duration::from_secs(20);
const TRIES: u32 = 3;

#[derive(Clone, Copy)]
struct Wish { since: Instant, at: Instant, tries: u32 }

#[derive(Default)]
pub struct Turn { last: Option<(bool, u16)>, open: Option<Instant>, there: Option<Wish>, here: Option<Wish>, busy: Option<(Do, Instant)>, ended: Option<Instant> }

impl Turn {
    /// The iPhone says something. What it held when it was first heard is no news.
    pub fn heard(&mut self, s: Said, now: Instant) {
        if let Some(c) = s.copied {
            if self.last.replace(c).is_some_and(|l| l != c) && c.0 {
                let at = self.ended.map_or(now, |e| now.max(e + APART));
                self.there = Some(Wish { since: now, at, tries: 0 });
            }
        }
        if let Some(o) = s.open { self.open = o.then_some(now) }
    }
    /// Something was copied here. When it `may` not go there, nothing older does either.
    pub fn copied(&mut self, may: bool, now: Instant) { self.here = may.then_some(Wish { since: now, at: now + CALM, tries: 0 }) }

    fn open(&self, now: Instant) -> bool { self.open.is_some_and(|o| now < o + FRESH) }

    pub fn next(&mut self, now: Instant) -> Option<Do> {
        if self.busy.is_some() { return None }
        self.here.take_if(|h| now >= h.since + KEPT);
        let what = if self.there.is_some_and(|t| t.at <= now) { Do::Pull } else if self.here.is_some_and(|h| h.at <= now) && self.open(now) { Do::Push } else { return None };
        self.busy = Some((what, now));
        Some(what)
    }
    /// When to look again. While the iPhone is closed, its own word is enough.
    pub fn alarm(&self, now: Instant) -> Option<Instant> {
        if self.busy.is_some() { return None }
        [self.there.map(|t| t.at), self.here.filter(|_| self.open(now)).map(|h| h.at)].into_iter().flatten().min()
    }
    /// Whether what comes from there is newer than what was copied here.
    pub fn wins(&self) -> bool { match (self.there, self.here) { (Some(t), Some(h)) => t.since > h.since, _ => true } }

    pub fn done(&mut self, end: End, now: Instant) {
        let Some((what, began)) = self.busy.take() else { return };
        self.ended = Some(now);
        let wins = self.wins();
        let wish = if what == Do::Pull { &mut self.there } else { &mut self.here };
        // Another copy came meanwhile: that one is still to be fetched, or sent.
        let newer = wish.is_some_and(|w| w.since > began);
        match end {
            _ if newer => if let Some(w) = wish { w.at = w.at.max(now) },
            End::Failed if wish.is_some_and(|w| w.tries + 1 < TRIES) => if let Some(w) = wish { w.tries += 1; w.at = now + Duration::from_secs(2 << w.tries) },
            _ => *wish = None,
        }
        match end { End::Done if what == Do::Pull && wins && !newer => self.here = None, End::Mirror => (self.here, self.there) = (None, None), _ => {} }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Clock(Turn, Instant);
    impl Clock {
        fn new() -> Self { let mut c = Self(Turn::default(), Instant::now()); c.says(false, 1, true); c }
        fn says(&mut self, flag: bool, n: u16, open: bool) { self.0.heard(Said { copied: Some((flag, n)), open: Some(open) }, self.1) }
        fn after(&mut self, ms: u64) -> Option<Do> { self.1 += Duration::from_millis(ms); self.0.next(self.1) }
        fn ends(&mut self, e: End) { self.1 += Duration::from_millis(700); self.0.done(e, self.1) }
    }
    #[test]
    fn copied_there() {
        let mut c = Clock::new();
        assert_eq!((c.after(0), c.0.alarm(c.1)), (None, None));
        c.says(true, 2, true);
        assert_eq!(c.after(0), Some(Do::Pull));
        assert_eq!(c.after(9), None, "one at a time");
        // Heard again and again, it is the same one.
        c.says(true, 2, true);
        c.ends(End::Done);
        c.says(true, 2, true);
        assert_eq!((c.after(5000), c.0.alarm(c.1)), (None, None));
        // The next one, while the first is fetched: it isn't lost, nor fetched at once.
        c.says(true, 3, true);
        assert_eq!(c.after(0), Some(Do::Pull));
        c.after(100); c.says(true, 4, true);
        c.ends(End::Done);
        assert_eq!(c.after(1600), Some(Do::Pull));
        c.ends(End::Same);
        // Something else it does, once nothing is copied any more.
        c.says(false, 5, true);
        assert_eq!(c.after(9000), None);
    }
    #[test]
    fn what_it_held_at_first_is_no_news() {
        let mut t = Turn::default(); let now = Instant::now();
        t.heard(Said { copied: Some((true, 7)), open: Some(true) }, now);
        assert_eq!(t.next(now), None);
    }
    #[test]
    fn copied_here() {
        let mut c = Clock::new();
        // Three in a row are one.
        for _ in 0..3 { c.0.copied(true, c.1); assert_eq!(c.after(100), None) }
        assert_eq!(c.after(400), Some(Do::Push));
        c.ends(End::Done);
        assert_eq!((c.after(9000), c.0.alarm(c.1)), (None, None));
        // Closed: it waits without any clock, and goes when it is opened.
        c.says(false, 2, false); c.0.copied(true, c.1);
        assert_eq!((c.after(60_000), c.0.alarm(c.1)), (None, None));
        c.says(false, 3, true);
        assert_eq!(c.after(0), Some(Do::Push));
        c.ends(End::Done);
        // Opened far too late, or not to be told.
        c.says(false, 3, false); c.0.copied(true, c.1); c.after(601_000); c.says(false, 4, true);
        assert_eq!(c.after(0), None);
        c.0.copied(true, c.1); c.0.copied(false, c.1);
        assert_eq!(c.after(1000), None);
        // Not heard for a while: it may be anywhere.
        c.after(30_000); c.0.copied(true, c.1);
        assert_eq!(c.after(1000), None);
    }
    #[test]
    fn the_last_one_counts() {
        // Here, then there.
        let mut c = Clock::new();
        c.says(false, 2, false); c.0.copied(true, c.1); c.after(1000); c.says(true, 3, true);
        assert_eq!(c.after(0), Some(Do::Pull)); assert!(c.0.wins()); c.ends(End::Done);
        assert_eq!(c.after(5000), None, "the older one doesn't go there");
        // The same, but nothing new was there: what was copied here goes.
        c.says(false, 4, false); c.0.copied(true, c.1); c.after(1000); c.says(true, 5, true);
        assert_eq!(c.after(0), Some(Do::Pull)); c.ends(End::Same);
        assert_eq!(c.after(0), Some(Do::Push)); c.ends(End::Done);
        // There, then here while it is fetched.
        c.after(2000); c.says(true, 6, true);
        assert_eq!(c.after(0), Some(Do::Pull)); c.after(50); c.0.copied(true, c.1);
        assert!(!c.0.wins()); c.ends(End::Done);
        assert_eq!(c.after(500), Some(Do::Push));
    }
    #[test]
    fn it_does_not_answer() {
        let mut c = Clock::new();
        c.says(true, 2, true);
        assert_eq!(c.after(0), Some(Do::Pull)); c.ends(End::Failed);
        assert_eq!(c.after(3900), None); assert_eq!(c.after(200), Some(Do::Pull)); c.ends(End::Failed);
        assert_eq!(c.after(8100), Some(Do::Pull)); c.ends(End::Failed);
        assert_eq!((c.after(60_000), c.0.alarm(c.1)), (None, None), "not for ever");
        // The mirror was opened meanwhile.
        c.says(true, 3, true); c.0.copied(true, c.1);
        assert_eq!(c.after(0), Some(Do::Pull)); c.ends(End::Mirror);
        assert_eq!(c.after(5000), None);
    }
}
