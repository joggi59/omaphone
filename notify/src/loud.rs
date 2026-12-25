//! How loud the iPhone plays, over the service made for the remote controls of
//! watches (AMS), without the transport. The mirror has it keep quiet while the
//! computer plays its sound instead, and it gets its own loudness back afterwards.
//!
//! All there is to change it are two buttons, one step each, and what they change is up
//! to the iPhone: with nothing playing it may be how loud it rings. So one step goes
//! first, and the others only once it has shown where it belongs.
use std::time::Duration;

use tokio::time::Instant;

pub const SERVICE: &str = "89d3502b-0f36-433a-8ef4-c502ad55f8dc";
pub const COMMAND: &str = "9b3c81d8-57b1-4a8a-b8df-0e56f7ca51c2";
pub const UPDATE: &str = "2f7cabce-808d-411f-9a0c-bb92ba96c102";
/// Of the player: whether it plays, and how loud. Never what.
pub const ASKS: [u8; 3] = [0, 1, 2];
const LOUDER: u8 = 5;
const SOFTER: u8 = 6;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Told { Plays(bool), Loud(f32) }

pub fn told(v: &[u8]) -> Option<Told> {
    if v.len() < 3 || v[0] != 0 { return None }
    let text = std::str::from_utf8(&v[3..]).ok()?;
    match v[1] { 1 => Some(Told::Plays(text.starts_with('1'))), 2 => text.trim().parse().ok().filter(|l| (0.0..=1.0).contains(l)).map(Told::Loud), _ => None }
}

const STEP: f32 = 1.0 / 16.0;
/// How long a step takes to show.
const SHOWS: Duration = Duration::from_millis(700);
fn near(a: f32, b: f32) -> bool { (a - b).abs() < STEP / 2.0 }

/// On its way to a loudness: where it was before the last steps, how many there were, and
/// until when they are waited for.
#[derive(Debug, Clone, Copy)]
struct Aim { to: f32, from: f32, steps: u32, due: Instant, tries: u32 }

#[derive(Default)]
pub struct Loud {
    pub now: Option<f32>, pub plays: bool,
    /// Whether it ever said so.
    says: bool,
    /// Somebody made it louder there, while it was to be quiet.
    pub theirs: bool,
    /// What it gets back.
    pub was: Option<f32>,
    aim: Option<Aim>,
    /// It is to be quiet: known even while it is out of reach.
    hush: bool,
    /// Something surely plays, though the iPhone may not say so.
    sure: bool,
    /// It rings, or somebody talks: its buttons would silence that, or change how loud.
    busy: bool,
    /// It didn't take a step while nothing played: once something does.
    waits: bool,
}

/// This button, so many times.
pub type Press = (u8, u32);

impl Loud {
    pub fn owing(was: Option<f32>) -> Self { Self { was, ..Default::default() } }
    /// It keeps quiet from now on, as soon as it says that it plays, or at once when
    /// something surely does.
    pub fn quiet(&mut self, sure: bool, at: Instant) -> Option<Press> {
        self.sure |= sure;
        if self.hush && self.aim.is_some() { return None }
        (self.hush, self.theirs) = (true, false);
        if self.busy || !self.plays && !self.sure { return None }
        self.waits = false;
        let now = self.now?;
        if self.was.is_none() { if near(now, 0.0) { return None } self.was = Some(now) }
        self.go(0.0, at)
    }
    /// It gets back what it had, unless somebody has changed it there.
    pub fn back(&mut self, at: Instant) -> Option<Press> {
        (self.hush, self.sure) = (false, false);
        if self.busy { return None }
        let was = self.was?;
        let now = self.now?;
        if self.aim.is_none() && !near(now, 0.0) && !self.waits { self.was = None; return None }
        self.go(was, at)
    }
    /// A call begins or ends.
    pub fn busy(&mut self, on: bool, at: Instant) -> Option<Press> {
        if std::mem::replace(&mut self.busy, on) == on { return None }
        if on { self.waits |= self.aim.take().is_some(); return None }
        self.again(at)
    }
    fn again(&mut self, at: Instant) -> Option<Press> { if self.hush { self.quiet(false, at) } else if self.was.is_some() { self.back(at) } else { None } }
    fn go(&mut self, to: f32, at: Instant) -> Option<Press> {
        let now = self.now?;
        if near(now, to) { return self.there(to) }
        self.aim = Some(Aim { to, from: now, steps: 1, due: at + SHOWS, tries: 0 });
        Some((if to > now { LOUDER } else { SOFTER }, 1))
    }
    fn there(&mut self, to: f32) -> Option<Press> { (self.aim, self.waits) = (None, false); if to > 0.0 { self.was = None } None }

    /// What the iPhone says, and what is to be pressed then.
    pub fn told(&mut self, what: Told, at: Instant) -> Option<Press> {
        match what {
            Told::Plays(p) => { let begins = p && !self.plays; (self.plays, self.says) = (p, true); if !begins || self.busy || self.aim.is_some() { None } else if self.hush { self.quiet(false, at) } else if self.waits { self.waits = false; let was = self.was?; self.go(was, at) } else { None } }
            Told::Loud(l) => {
                let before = self.now.replace(l);
                // There again: as it was to be meanwhile.
                if before.is_none() { return self.again(at) }
                let Some(a) = self.aim else {
                    // Somebody made it louder there: then it isn't to be quiet.
                    if self.was.is_some() && before.is_some_and(|b| near(b, 0.0)) && !near(l, 0.0) && !self.waits { (self.was, self.hush, self.sure, self.theirs) = (None, false, false, true) }
                    return None;
                };
                if near(l, a.to) || (a.to > a.from) != (l < a.to) && (l - a.from).abs() > STEP / 2.0 { return self.there(a.to) }
                // It went the right way, by all that was asked for: now the rest.
                let way = if a.to > a.from { l - a.from } else { a.from - l };
                if way < STEP * (a.steps as f32 - 0.5) { return None }
                let steps = ((a.to - l).abs() / STEP).round().max(1.0) as u32;
                self.aim = Some(Aim { from: l, steps, due: at + SHOWS, ..a });
                Some((if a.to > l { LOUDER } else { SOFTER }, steps))
            }
        }
    }

    pub fn alarm(&self) -> Option<Instant> { self.aim.map(|a| a.due) }
    /// Some steps never showed.
    pub fn rang(&mut self, at: Instant) -> Option<Press> {
        let a = self.aim.take_if(|a| a.due <= at)?;
        let now = self.now?;
        if near(now, a.from) {
            // Not one of them: they went to something else, which gets them back. Only
            // the first was sent then, or it had moved before.
            let undo = (if a.to > a.from { SOFTER } else { LOUDER }, a.steps);
            if a.steps > 1 && a.tries < 2 { self.aim = Some(Aim { due: at + SHOWS, steps: 1, tries: a.tries + 1, ..a }); return Some((if a.to > now { LOUDER } else { SOFTER }, 1)) }
            if a.to > 0.0 { self.waits = true } else { self.was = None }
            return (a.steps == 1).then_some(undo);
        }
        if a.tries > 3 { return None }
        // Some of them did.
        let steps = ((a.to - now).abs() / STEP).round().max(1.0) as u32;
        self.aim = Some(Aim { from: now, steps, due: at + SHOWS, tries: a.tries + 1, ..a });
        Some((if a.to > now { LOUDER } else { SOFTER }, steps))
    }
    /// This service ends: nothing will be told any more. What can't be given back now is
    /// at the next start.
    pub fn last(&mut self) -> Option<Press> {
        if !self.plays || !self.now.is_some_and(|n| near(n, 0.0)) { return None }
        Some((LOUDER, (self.was.take()? / STEP).round() as u32))
    }
    /// What the mirror goes by, to know whose a sound is.
    pub fn player(&self) -> usize { if self.theirs { 3 } else if !self.says { 0 } else if self.plays { 2 } else { 1 } }
    /// The link broke: what it is owed isn't forgotten.
    pub fn lost(&mut self) { *self = Self { hush: self.hush, sure: self.sure, busy: self.busy, ..Self::owing(self.was) } }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An iPhone: how loud it plays and rings, and which of the two the buttons change.
    struct Fake { plays: f32, rings: f32, playing: bool, ringer: bool, loses: u32, most: f32 }
    impl Fake {
        fn new(plays: f32) -> Self { Self { plays, rings: 0.5, playing: true, ringer: false, loses: 0, most: plays } }
        fn press(&mut self, (button, times): Press) -> bool {
            let mut moved = false;
            for _ in 0..times {
                if self.loses > 0 { self.loses -= 1; continue }
                let what = if self.playing || !self.ringer { moved = true; &mut self.plays } else { &mut self.rings };
                *what = (*what + if button == LOUDER { STEP } else { -STEP }).clamp(0.0, 1.0);
                self.most = self.most.max(self.plays);
            }
            moved
        }
    }
    /// Until nothing more is pressed. It tells the last loudness only, as over a slow link.
    fn play(l: &mut Loud, f: &mut Fake, first: Option<Press>, at: &mut Instant) {
        let mut press = first;
        for _ in 0..60 {
            press = match press {
                Some(p) => { *at += Duration::from_millis(60); if f.press(p) { l.told(Told::Loud(f.plays), *at) } else { None } }
                None => match l.alarm() { Some(due) => { *at = due; l.rang(due) } None => return },
            }
        }
        panic!("it never ends");
    }
    fn heard(plays: f32) -> (Loud, Fake, Instant) { let mut l = Loud::default(); let at = Instant::now(); l.told(Told::Loud(plays), at); l.told(Told::Plays(true), at); (l, Fake::new(plays), at) }

    #[tokio::test] async fn quiet_and_back_as_it_was() {
        for step in 1..=16 {
            let was = step as f32 * STEP;
            let (mut l, mut f, mut at) = heard(was);
            for _ in 0..3 {
                let p = l.quiet(true, at); play(&mut l, &mut f, p, &mut at);
                assert_eq!((f.plays, l.was), (0.0, Some(was)));
                let p = l.back(at); play(&mut l, &mut f, p, &mut at);
                assert_eq!((f.plays, l.was), (was, None), "from step {step}");
                assert!(f.most <= was, "never louder than it was");
            }
        }
    }
    #[tokio::test] async fn one_that_was_quiet_already_stays_so() {
        let (mut l, _, at) = heard(0.0);
        assert_eq!((l.quiet(true, at), l.was, l.back(at)), (None, None, None));
    }
    /// It changes its mind halfway, again and again.
    #[tokio::test] async fn asked_again_on_the_way() {
        for halfway in 1..5 {
            let (mut l, mut f, mut at) = heard(0.75);
            let mut p = l.quiet(true, at);
            for _ in 0..halfway { let Some(x) = p else { break }; at += Duration::from_millis(60); f.press(x); p = l.told(Told::Loud(f.plays), at) }
            let p = l.back(at); play(&mut l, &mut f, p, &mut at);
            assert_eq!((f.plays, l.was), (0.75, None), "after {halfway}");
        }
    }
    #[tokio::test] async fn steps_that_get_lost() {
        for loses in 1..12 {
            let (mut l, mut f, mut at) = heard(0.5);
            f.press((SOFTER, 0));
            let p = l.quiet(true, at); let p = { at += Duration::from_millis(60); f.press(p.unwrap()); l.told(Told::Loud(f.plays), at) };
            f.loses = loses;
            play(&mut l, &mut f, p, &mut at);
            // Quiet, or given up: as it was then, but for a step when that got lost too.
            match l.was { Some(w) => assert_eq!((f.plays, w), (0.0, 0.5), "{loses}"), None => assert!(f.plays >= 0.5 - STEP, "{loses}: {}", f.plays) }
        }
    }
    /// Nothing plays any more, and the buttons go to how loud it rings.
    #[tokio::test] async fn how_loud_it_rings_is_left_alone() {
        let (mut l, mut f, mut at) = heard(0.5);
        f.ringer = true;
        let p = l.quiet(true, at); play(&mut l, &mut f, p, &mut at);
        f.playing = false; l.told(Told::Plays(false), at);
        let p = l.back(at); play(&mut l, &mut f, p, &mut at);
        assert_eq!((f.plays, f.rings, l.was), (0.0, 0.5, Some(0.5)));
        // As soon as something does.
        f.playing = true;
        let p = l.told(Told::Plays(true), at); play(&mut l, &mut f, p, &mut at);
        assert_eq!((f.plays, f.rings, l.was), (0.5, 0.5, None));
        // Nor when it is to be quiet while nothing plays.
        f.playing = false; l.told(Told::Plays(false), at);
        let p = l.quiet(true, at); play(&mut l, &mut f, p, &mut at);
        assert_eq!((f.plays, f.rings, l.was), (0.5, 0.5, None));
    }
    #[tokio::test] async fn whoever_makes_it_louder_there_is_right() {
        let (mut l, mut f, mut at) = heard(0.5);
        let p = l.quiet(true, at); play(&mut l, &mut f, p, &mut at);
        assert_eq!((l.told(Told::Loud(0.25), at), l.player()), (None, 3));
        assert_eq!((l.was, l.back(at)), (None, None));
    }
    /// It isn't touched before it says that it plays, or something surely does.
    #[tokio::test] async fn it_waits_for_something_to_play() {
        let (mut l, mut f, mut at) = heard(0.5);
        l.told(Told::Plays(false), at);
        assert_eq!((l.quiet(false, at), l.was), (None, None));
        let p = l.told(Told::Plays(true), at); play(&mut l, &mut f, p, &mut at);
        assert_eq!((f.plays, l.was), (0.0, Some(0.5)));
    }
    /// A call comes at any moment: nothing is pressed until it is over.
    #[tokio::test] async fn a_call_is_left_alone() {
        for halfway in 0..5 {
            let (mut l, mut f, mut at) = heard(0.5);
            let mut p = l.quiet(true, at);
            for _ in 0..halfway { let Some(x) = p else { break }; at += Duration::from_millis(60); f.press(x); p = l.told(Told::Loud(f.plays), at) }
            assert_eq!((l.busy(true, at), l.back(at), l.alarm(), l.told(Told::Plays(true), at)), (None, None, None, None));
            let p = l.busy(false, at); play(&mut l, &mut f, p, &mut at);
            assert_eq!((f.plays, l.was), (0.5, None), "after {halfway}");
        }
    }
    /// The link broke meanwhile, or the service started again.
    #[tokio::test] async fn it_is_owed_still() {
        let (mut l, mut f, mut at) = heard(0.5);
        let p = l.quiet(true, at); play(&mut l, &mut f, p, &mut at);
        l.lost();
        assert_eq!((l.back(at), l.was), (None, Some(0.5)));
        let p = l.told(Told::Loud(0.0), at); play(&mut l, &mut f, p, &mut at);
        assert_eq!((f.plays, l.was), (0.5, None));
        // Still to be quiet when it is there again: it is, and is owed the same.
        let p = l.quiet(true, at); play(&mut l, &mut f, p, &mut at);
        l.lost();
        let p = l.told(Told::Loud(0.0), at); play(&mut l, &mut f, p, &mut at);
        assert_eq!((f.plays, l.was), (0.0, Some(0.5)));
        let p = l.back(at); play(&mut l, &mut f, p, &mut at);
        assert_eq!((f.plays, l.was), (0.5, None));
    }
    #[test] fn reads_what_it_is_told() {
        assert_eq!(told(b"\0\x02\x000.4375"), Some(Told::Loud(0.4375)));
        assert_eq!(told(b"\0\x01\x001,1.0,12.5"), Some(Told::Plays(true)));
        assert_eq!(told(b"\0\x01\x000,0.0,12.5"), Some(Told::Plays(false)));
        for v in [&b""[..], b"\0\x02", b"\0\x02\0", b"\0\x02\0loud", b"\0\x02\x007", b"\x02\x02\0a song", b"\0\0\0Music"] { assert_eq!(told(v), None, "{v:?}") }
    }
}
