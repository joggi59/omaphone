//! When each picture goes to the screen.
//!
//! The iPhone takes its pictures evenly, sixty a second. The network and the
//! decoder hand them over less evenly, and the screen has turns of its own: shown
//! as soon as it is there, one stays for three turns and the next for one, and
//! what moves stutters. Here each stays for as long as it did there.
//!
//! When one comes late, all that follow are shown that much later, which is less
//! than anybody feels. As soon as nearly all of the last ones would have been in
//! time for it, they are shown a turn sooner again. The first after a rest never
//! waits: it may be the answer to a touch.
//!
//! Once nothing moves any more the iPhone sends the same picture a few times over,
//! ever finer, each 29 ms later than the others: how those follow each other can't
//! be seen, and they tell nothing about those that move.
use std::collections::VecDeque;

/// Nanoseconds, of the monotonic clock.
pub type Ns = i64;
const MS: Ns = 1_000_000;

pub fn now() -> Ns {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    t.tv_sec as Ns * 1000 * MS + t.tv_nsec as Ns
}

/// For the tests, whose desktop has no screen, and so says nothing of its turns:
/// this makes one of it, that takes a picture 120 times a second.
#[cfg(any(test, feature = "trial"))]
pub fn screen(at: Ns, long: Ns) -> (Ns, Ns) { const LONG: Ns = 8_333_333; if long > 0 { (at, long) } else { (at.div_euclid(LONG) * LONG + LONG, LONG) } }

/// How it is done: of the last `kept` pictures, how many of a hundred have to be
/// in time. The first ones after a rest, `start` of them, don't count: the very
/// first is large and comes late, and the others make up for it.
#[derive(Clone, Copy, Debug)]
pub struct Rules { pub kept: usize, pub sure: usize, pub start: usize }
pub const RULES: Rules = Rules { kept: 60, sure: 94, start: 5 };
/// The same under a finger, where the page has to be with the hand: a single hold-up is
/// forgotten a fifth of a second later, instead of a whole one.
pub const CLOSE: Rules = Rules { kept: 12, sure: 90, start: 5 };
/// After that long without a picture, the next one goes at once.
const REST: Ns = 58 * MS;
/// How much later the first that only makes it finer is, at the least.
const HELD: Ns = 20 * MS;
/// Past that many, the oldest are never seen: something held everything up.
const MOST: usize = 6;
/// How long after a turn of the screen the picture for the next one goes: any
/// sooner, and it might still catch the one that is ending.
const EARLY: Ns = MS / 4;
/// How long before its turn a picture has to go. Once one that did was late, it is
/// longer, for as long as that screen is there: tried again, it would be late again.
const SLOW: Ns = 3 * MS;

/// One that waits: when it was taken, whether it has nothing to wait for, and what
/// it is.
struct One<T> { taken: Ns, free: bool, what: T }
/// One that went: when it was taken, when it went, the turn it was for, and when it
/// should show by the two clocks, if they are known.
#[derive(Clone, Copy)]
struct Gone { taken: Ns, sent: Ns, turn: Ns, meant: Option<Ns> }

pub struct Pace<T> {
    /// How it is done while nobody touches it, and under a finger; and whether there is one.
    rules: Rules, close: Rules, touched: bool,
    waiting: VecDeque<One<T>>,
    /// The iPhone's clock as it was last told, and without its end; how many came
    /// since the last rest; and how many of the last ones only made it finer.
    clock: (u32, i64),
    run: usize, finer: usize,
    /// How long after they were taken the last ones were here, but for those that only
    /// waited for the one before; and when the very last one was, and how long after.
    lags: VecDeque<Ns>,
    came: (Ns, Ns),
    /// A turn of the screen, and how long each lasts.
    beat: Option<(Ns, Ns)>,
    slow: Ns,
    /// How long after it was taken a picture shows, while they follow each other.
    delay: Option<Ns>,
    last: Option<Gone>,
}

impl<T> Pace<T> {
    pub fn new(rules: Rules, close: Rules) -> Self { Self { rules, close, touched: false, waiting: VecDeque::new(), clock: (0, 0), run: 0, finer: 0, lags: VecDeque::new(), came: (0, 0), beat: None, slow: SLOW, delay: None, last: None } }

    /// Whether a finger moves what is seen, from now on.
    pub fn under(&mut self, finger: bool) { self.touched = finger }
    /// One more is here. The iPhone's clock counts 24 in a millisecond.
    pub fn add(&mut self, stamp: u32, now: Ns, what: T) {
        let gone = stamp.wrapping_sub(self.clock.0) as i32 as i64;
        self.clock = (stamp, self.clock.1 + gone);
        let taken = self.clock.1 * 125_000 / 3;
        // The two clocks drift apart, or it is another one.
        if !(1..60 * 24_000).contains(&gone) { self.lags.clear() }
        let (lag, (before, was)) = (now - taken, self.came);
        let follows = (1..=REST * 3 / 125_000).contains(&gone);
        // Much later than the one before, and those behind it don't make up for it.
        let finer = follows && if self.finer > 0 { lag > was - HELD / 2 && self.finer < 60 } else { lag > was + HELD && now - before > HELD };
        let free = !follows || finer || self.finer > 0;
        (self.finer, self.run) = (if finer { self.finer + 1 } else { 0 }, if free { 0 } else { self.run + 1 });
        // What was held up comes all at once: that is one wait, not one for each.
        if self.run >= self.rules.start && (lag >= was || now - before > 6 * MS) {
            if self.lags.len() >= self.rules.kept { self.lags.pop_front(); }
            self.lags.push_back(lag);
        }
        self.came = (now, lag);
        self.waiting.push_back(One { taken, free, what });
    }
    /// How long after it was taken a picture can show, for nearly all of them.
    fn need(&self) -> Ns {
        let rules = if self.touched { self.close } else { self.rules };
        let mut lags: Vec<Ns> = self.lags.iter().rev().take(rules.kept).copied().collect();
        let at = (lags.len() * rules.sure).div_ceil(100).max(1) - 1;
        if lags.is_empty() { self.came.1 + self.slow } else { *lags.select_nth_unstable(at).1 + self.slow }
    }

    /// When the first of those that wait goes, and the turn that is for. `None` when
    /// that is at once.
    fn when(&self) -> Option<(Ns, Ns)> {
        let (one, last, (at, long)) = (self.waiting.front()?, self.last?, self.beat?);
        if one.free { return None }
        // The turn of the screen that is the closest, and one of its own.
        let meant = one.taken + self.delay?;
        let turn = (at + (meant - at + long / 2).div_euclid(long) * long).max(last.turn + long);
        // That makes it late by a whole one: it waits for as long as it can for the one
        // after it, which then takes its place. Else a screen that has no more turns than
        // the iPhone has pictures would be late for good.
        let wait = if meant < turn - long / 2 { self.slow + MS } else { long };
        Some((turn - wait.min(long - EARLY), turn))
    }
    /// When to look again.
    pub fn next(&self) -> Option<Ns> { self.waiting.front()?; Some(self.when().map_or(0, |w| w.0)) }

    /// The next one whose time has come, and whether it is to be seen: those that
    /// are not only have their part in the ones after them.
    pub fn due(&mut self, now: Ns) -> Option<(T, bool)> {
        let when = self.when();
        let behind = self.waiting.len().checked_sub(1)?;
        if behind >= MOST { return self.pass() }
        let Some((time, turn)) = when else {
            // The first after a rest, or nothing is known of the screen yet: what is on
            // its way there will tell.
            if now == Ns::MIN { return None }
            self.delay = None;
            let one = self.waiting.pop_front()?;
            self.last = Some(Gone { taken: one.taken, sent: now, turn: now, meant: None });
            return Some((one.what, true));
        };
        if time > now { return None }
        let (long, mut delay) = (self.beat?.1, self.delay?);
        if behind > 0 && self.waiting.front()?.taken + delay < turn - long / 2 { return self.pass() }
        let one = self.waiting.pop_front()?;
        // The first turn it can still have.
        let turn = turn + ((now + self.slow - turn).div_euclid(long) + 1).max(0) * long;
        if turn - (one.taken + delay) > long / 2 { delay = turn - one.taken }
        self.last = Some(Gone { taken: one.taken, sent: now, turn, meant: Some(one.taken + delay) });
        // The next one goes a turn sooner when that would do for nearly all.
        self.delay = Some(if self.need() <= delay - long { delay - long } else { delay });
        Some((one.what, true))
    }
    /// The first of them goes unseen, and the others that much sooner.
    fn pass(&mut self) -> Option<(T, bool)> {
        let one = self.waiting.pop_front()?;
        if let (Some(d), Some(next), Some(last)) = (&mut self.delay, self.waiting.front(), self.last) && let gone = next.taken - one.taken && (1..=REST).contains(&gone) && one.taken + *d > last.turn { *d -= gone }
        if let Some(l) = &mut self.last { l.taken = one.taken }
        Some((one.what, false))
    }
    /// All of them, one by one, and whether it is the last: nobody looks at how they
    /// follow each other.
    pub fn any(&mut self) -> Option<(T, bool)> { let one = self.waiting.pop_front()?; (self.last, self.delay) = (None, None); Some((one.what, self.waiting.is_empty())) }

    /// The screen took a picture, at `at`; its turns are `long` each. `taken` tells
    /// which picture, as `last` did when it went.
    pub fn seen(&mut self, taken: Ns, at: Ns, long: Ns) {
        // Some don't tell how long their turns are.
        if !(2 * MS..=50 * MS).contains(&long) { self.beat = None; return }
        if self.beat.replace((at, long)).is_some_and(|b| (b.1 - long).abs() > MS) { self.slow = SLOW }
        // Of those before the last, all that counts was known in time, but for the first.
        let Some(last) = self.last.as_mut().filter(|l| l.taken == taken) else { self.delay = self.delay.or(Some(at - taken)); return };
        let (turn, had) = (std::mem::replace(&mut last.turn, at), last.turn - last.sent);
        let Some((meant, delay)) = last.meant.zip(self.delay.as_mut()) else { self.delay = Some(at - taken); return };
        let off = at - meant;
        if off.abs() <= long / 2 {
            // Only a little beside: the two clocks drift apart, and it is safest
            // where it shows in the middle of its time.
            *delay += off / 8;
        } else {
            // A turn later than meant: it went too late for the one before.
            *delay += off;
            if at > turn { self.slow = self.slow.max(had + MS / 2).min(long * 3 / 4).max(SLOW.min(long / 2)) }
        }
    }
    /// When the one that went last was taken.
    pub fn last(&self) -> Ns { self.last.map_or(0, |l| l.taken) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench::dice;

    /// A picture: when it was taken, and when it was decoded here.
    type Film = Vec<(Ns, Ns)>;
    const FRAME: f64 = 1e9 / 60.0;

    /// What a screen makes of it: for each picture, when it showed. The desktop takes
    /// what was sent after about `slow`; it shows with the turn that follows, and the
    /// screen tells of it right after. Hyprland lets the next one go then. Others do so
    /// once they took it, `soon`: another one for the same turn takes its place.
    fn play(film: &Film, rules: Option<Rules>, turns: f64, slow: Ns, phase: Ns) -> Vec<Option<Ns>> { show(film, rules, turns, slow, phase, false) }
    fn show(film: &Film, rules: Option<Rules>, turns: f64, slow: Ns, phase: Ns, soon: bool) -> Vec<Option<Ns>> { touch(film, rules.map(|r| (r, r)), turns, slow, phase, soon, |_| false) }
    /// The same, with a finger on some of them.
    fn touch(film: &Film, rules: Option<(Rules, Rules)>, turns: f64, slow: Ns, phase: Ns, soon: bool, finger: impl Fn(usize) -> bool) -> Vec<Option<Ns>> {
        let mut dice = dice(phase as u64 + 9);
        // As measured: a fifth more or less, and one in fifty is much slower.
        let mut slow = move || { let d = dice() % 1000; slow * (800 + (d % 400) as Ns) / 1000 + if d >= 980 { slow } else { 0 } };
        let long = (1e9 / turns) as Ns;
        let (calm, close) = rules.unwrap_or((RULES, CLOSE));
        let mut pace = Pace::<usize>::new(calm, close);
        let mut seen = vec![None; film.len()];
        let (mut next, mut t, mut free, mut sent) = (0, 0, 0, VecDeque::<(usize, Ns, Ns)>::new());
        let after = |t: Ns| (t - phase).div_euclid(long) * long + phase + long;
        while seen.last().unwrap().is_none() && t < film.last().unwrap().1 + 2_000 * MS {
            // The next thing that happens: one comes, one is due, or one was seen.
            let times = [film.get(next).map(|f| f.1), pace.next().map(|d| d.max(free)), sent.front().map(|s| s.2 + MS / 5)];
            t = times.into_iter().flatten().min().unwrap_or(t + long).max(t);
            while film.get(next).is_some_and(|f| f.1 <= t) { pace.under(finger(next)); pace.add((film[next].0 * 3 / 125_000) as u32, film[next].1, next); next += 1 }
            while let Some((i, taken, at)) = sent.pop_front_if(|s| s.2 + MS / 5 <= t) { seen[i] = Some(at); pace.seen(taken, at, long) }
            let mut shows = None;
            if rules.is_none() { while let Some((i, last)) = if t < free { None } else { pace.any() } { assert_eq!(last, pace.next().is_none()); shows = Some(i) } }
            else { while let Some((i, s)) = pace.due(if t < free { Ns::MIN } else { t }) { if s { shows = Some(i); break } } }
            if let Some(i) = shows {
                free = t + slow();
                let at = after(free);
                if !soon { free = at + MS / 5 }
                sent.pop_back_if(|s| s.2 == at);
                sent.push_back((i, pace.last(), at));
            }
        }
        seen
    }

    /// The part of them that stayed as long as they should, those never seen, and
    /// how long it took them, in the middle.
    #[derive(Debug)]
    struct Note { right: f64, never: f64, middle: f64 }
    fn note(film: &[(Ns, Ns)], seen: &[Option<Ns>], turns: f64) -> Note {
        let turn = 1e9 / turns;
        let shown: Vec<(Ns, Ns, Ns)> = film.iter().zip(seen).filter_map(|(f, s)| s.map(|s| (f.0, f.1, s))).collect();
        // On a screen whose turns don't fit, two and three of them in turn are right.
        let steps: Vec<f64> = shown.windows(2).filter(|w| w[1].0 - w[0].0 < 58 * MS).map(|w| ((w[1].2 - w[0].2) as f64 / turn).round() - (w[1].0 - w[0].0) as f64 / turn).map(|s| if s.abs() < 0.95 { 0.0 } else { s }).collect();
        let part = |n: usize, of: usize| 100.0 * n as f64 / of.max(1) as f64;
        let mut took: Vec<Ns> = shown.iter().map(|s| s.2 - s.1).collect();
        took.sort();
        Note { right: part(steps.iter().filter(|s| **s == 0.0).count(), steps.len()), never: part(film.len() - shown.len(), film.len()), middle: took[took.len() / 2] as f64 / 1e6 }
    }

    /// So many pictures, of which some come later than the others.
    fn film(count: usize, seed: u64, wobble: Ns, late: usize, by: Ns) -> Film {
        let (mut dice, mut ready) = (dice(seed), 0);
        (0..count).map(|i| {
            let taken = 1_000 * MS + (i as f64 * FRAME) as Ns;
            let extra = if late > 0 && dice() % 100 < late { by } else { 0 };
            ready = (taken + 9 * MS + (dice() % 1000) as Ns * wobble / 1000 + extra).max(ready + MS);
            (taken, ready)
        }).collect()
    }

    #[test]
    fn each_stays_as_long_as_it_did_there() {
        for turns in [60.0, 75.0, 120.0, 144.0, 240.0] {
            for phase in 0..6 {
                let film = film(900, phase as u64 + 1, 5 * MS, 0, 0);
                let n = note(&film, &play(&film, Some(RULES), turns, MS, phase * MS + 300_000), turns);
                assert!(n.right > 97.0 && n.never < 0.5, "{turns}, {phase}: {n:?}");
                assert!(n.middle < 2e3 / turns + 2.0, "{turns}, {phase}: {n:?}");
            }
        }
    }

    #[test]
    fn what_comes_late_makes_it_wait_once() {
        for phase in 0..8 {
            let film = film(1200, 7, 3 * MS, 4, 11 * MS);
            let (n, was) = (note(&film, &play(&film, Some(RULES), 120.0, MS, phase * MS), 120.0), note(&film, &play(&film, None, 120.0, MS, phase * MS), 120.0));
            assert!(n.right > 92.0 && n.right > was.right && n.never == 0.0, "{phase}: {n:?} instead of {was:?}");
            assert!(n.middle < was.middle + 11.0, "{phase}: {n:?} instead of {was:?}");
        }
    }

    #[test]
    fn the_first_after_a_rest_goes_at_once() {
        // Two bursts, with a second of nothing between them: as after two touches.
        for phase in 0..8 {
            let mut film: Film = film(30, 3, 2 * MS, 10, 12 * MS);
            let more: Film = film.iter().map(|f| (f.0 + 1_500 * MS, f.1 + 1_500 * MS)).collect();
            film.extend(more);
            let (now, was) = (play(&film, Some(RULES), 120.0, MS, phase * MS), play(&film, None, 120.0, MS, phase * MS));
            for i in [0, 30] { assert_eq!(now[i], was[i], "{phase}, {i}") }
        }
    }

    #[test]
    fn a_long_wait_is_caught_up_without_a_jump() {
        // Nothing for 90 ms, then all at once.
        let mut film = film(240, 5, 2 * MS, 0, 0);
        let end = film[100].1 + 90 * MS;
        for f in &mut film[100..106] { f.1 = f.1.max(end) }
        for turns in [60.0, 120.0] {
            let seen = play(&film, Some(RULES), turns, MS, 0);
            let shown: Vec<Ns> = seen.iter().flatten().copied().collect();
            assert!(shown.windows(2).all(|w| w[1] > w[0]), "in order");
            let hidden = seen.iter().filter(|s| s.is_none()).count();
            assert!(if turns > 100.0 { hidden == 0 } else { (3..=6).contains(&hidden) }, "{turns}: {hidden} never seen");
            // A third of a second later nothing is left of it.
            let took = |i: usize| (seen[i].unwrap() - film[i].1) / MS;
            assert!((125..240).filter(|i| seen[*i].is_some()).all(|i| took(i) < 34), "{turns}: {:?}", (100..150).filter(|i| seen[*i].is_some()).map(took).collect::<Vec<_>>());
        }
    }

    #[test]
    fn under_a_finger_a_hold_up_is_soon_forgotten() {
        // One in eight comes 14 ms late for a while, then all are in time.
        let calm = film(400, 11, 4 * MS, 0, 0);
        let mut film = calm.clone();
        for i in (20..100).step_by(8) { film[i].1 += 14 * MS }
        let mut sum = [0.0; 2];
        for phase in 0..8 {
            let [hand, page] = [true, false].map(|on| touch(&film, Some((RULES, CLOSE)), 120.0, MS, phase * MS, false, |_| on));
            let took = |seen: &[Option<Ns>], from: usize| note(&film[from..from + 30], &seen[from..from + 30], 120.0).middle;
            for (k, s) in [&page, &hand].into_iter().enumerate() { sum[k] += took(s, 112) / 8.0 }
            assert!(took(&hand, 112) < 11.5, "{phase}: {}", took(&hand, 112));
            // And it stays even: that is what all of this is for.
            let n = note(&calm, &touch(&calm, Some((RULES, CLOSE)), 120.0, MS, phase * MS, false, |_| true), 120.0);
            assert!(n.right > 93.0 && n.never == 0.0, "{phase}: {n:?}");
        }
        // The page that glides on is still about as late as it was; the one under the hand isn't.
        assert!(sum[0] > sum[1] + 8.0, "{sum:?}");
    }

    /// A film held up once, for that long: how it goes a second later.
    #[test]
    fn a_screen_with_few_turns_finds_its_rhythm_again() {
        for soon in [false, true] { for turns in [60.0, 75.0, 120.0] { for held in [25, 40, 90, 200] { for phase in 0..6 {
            let even = film(420, 5, 3 * MS, 0, 0);
            let mut film = even.clone();
            let end = film[100].1 + held * MS;
            for (k, f) in film[100..].iter_mut().enumerate() { f.1 = f.1.max(end + k as Ns * 3 * MS) }
            let [n, calm] = [&film, &even].map(|f| note(&f[160..], &show(f, Some(RULES), turns, 2 * MS, phase * 2_700_000, soon)[160..], turns));
            assert!(n.right > 95.0 && n.never < 2.0 && n.middle < calm.middle + 9.0, "{turns} turns, held {held} ms, {phase}, {soon}: {n:?} instead of {calm:?}");
        } } } }
    }

    #[test]
    fn nothing_waits_when_nothing_is_known() {
        let mut p = Pace::new(RULES, CLOSE);
        for i in 0..4 { p.add(400 * i, i as Ns * 17 * MS, i); assert_eq!(p.due(i as Ns * 17 * MS), Some((i, true))); }
        assert_eq!((p.due(0), p.next()), (None, None));
        // A screen that doesn't tell how long its turns are.
        p.seen(p.last(), 70 * MS, 0);
        p.add(1600, 71 * MS, 4);
        assert_eq!(p.due(71 * MS), Some((4, true)));
        // Another iPhone, or the clock of this one begins anew.
        p.seen(p.last(), 80 * MS, 8 * MS);
        p.add(77, 90 * MS, 5);
        assert_eq!(p.due(90 * MS), Some((5, true)));
        // Nobody takes them: they don't pile up.
        for i in 0..30 { p.add(477 + 400 * i, 91 * MS, 6 + i) }
        let mut unseen = 0;
        while let Some((_, false)) = p.due(91 * MS) { unseen += 1 }
        assert!(unseen >= 30 - MOST as u32, "{unseen}");
    }

    /// ARRIVALS=<file>: a line for each picture, when it was taken, when it came and
    /// how long it took to decode, in microseconds, then whether it moved and whether
    /// a finger was on it. Tells what each way of showing them makes of that.
    #[test]
    #[ignore]
    fn arrivals() {
        let text = std::fs::read_to_string(std::env::var("ARRIVALS").unwrap()).unwrap();
        let rows: Vec<Vec<Ns>> = text.lines().map(|l| l.split(' ').map(|v| v.parse().unwrap()).collect()).collect();
        let mut ready = 0;
        let film: Film = rows.iter().map(|v| { ready = v[1].max(ready) + v[2]; (v[0] * 1000, ready * 1000) }).collect();
        // WAYS=<kept>,<sure>,<start>;…: other rules than those in use, under a finger.
        let more: Vec<Rules> = std::env::var("WAYS").ok().map_or(vec![RULES, CLOSE], |w| w.split(';').map(|r| { let n: Vec<usize> = r.split(',').map(|n| n.parse().unwrap()).collect(); Rules { kept: n[0], sure: n[1], start: n[2] } }).collect());
        let ways: Vec<(String, Option<(Rules, Rules)>)> = std::iter::once(("at once".into(), None)).chain(more.into_iter().map(|r| (format!("{} % of {}, {}", r.sure, r.kept, r.start), Some((RULES, r))))).collect();
        // DETAIL=1: how long each took from where a finger lands on.
        if std::env::var_os("DETAIL").is_some() {
            let seen = touch(&film, ways.last().unwrap().1, 120.0, 1_500_000, 0, false, |i| rows[i][4] == 1);
            let mut since = 0;
            for i in 1..film.len() {
                if rows[i][4] == 1 && rows[i - 1][4] == 0 { since = i; println!() }
                if since > 0 && i - since < 40 { print!("{}{:.0}{} ", if rows[i][3] == 1 { "" } else { "." }, seen[i].map_or(-1.0, |at| (at - rows[i][1] * 1000) as f64 / 1e6), if rows[i][4] == 1 { "" } else { "'" }) }
            }
            println!();
        }
        for (turns, slow) in [(120.0, 1_500_000), (120.0, 3_000_000), (60.0, 2_000_000)] {
            println!("{turns} turns a second, {:.1} ms to show: right, unseen, and how long they took (middle, ninetieth), for those that glide and for those under a finger", slow as f64 / 1e6);
            for (name, rules) in &ways {
                let (mut steps, mut took, mut unseen, mut all) = ([Vec::new(), Vec::new()], [Vec::new(), Vec::new()], [0; 2], [0; 2]);
                for p in 0..8 {
                    let seen = touch(&film, *rules, turns, slow, p * 1_100_000, false, |i| rows[i][4] == 1);
                    for i in 0..film.len() { if rows[i][3] == 1 { let k = rows[i][4] as usize; all[k] += 1; match seen[i] { Some(at) => took[k].push((at - rows[i][1] * 1000) as f64 / 1e6), None => unseen[k] += 1 } } }
                    let shown: Vec<(usize, Ns)> = seen.iter().enumerate().filter_map(|(i, s)| s.map(|s| (i, s))).collect();
                    for w in shown.windows(2) { let ((a, at), (b, then)) = (w[0], w[1]); let gone = film[b].0 - film[a].0; if rows[b][3] == 1 && rows[a][3] == 1 && gone < REST { steps[rows[b][4] as usize].push(((then - at) - gone) as f64 / 1e9 * turns) } }
                }
                print!("  {name:14}");
                for k in 0..2 {
                    took[k].sort_by(f64::total_cmp);
                    let at = |q: usize| took[k][took[k].len() * q / 100];
                    print!("  {} {:5.1} %  {:4.1} %  {:5.1} {:5.1}", ["glide", "finger"][k], 100.0 * steps[k].iter().filter(|s| s.abs() < 0.95).count() as f64 / steps[k].len() as f64, 100.0 * unseen[k] as f64 / all[k] as f64, at(50), at(90));
                }
                println!();
            }
        }
    }
}
