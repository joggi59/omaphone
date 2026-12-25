//! Types on the iPhone what is typed here, each key once and none lost.
//!
//! A key that stays down is one that is held, and iOS repeats it. Were it told when a
//! key goes down here and when it comes up, a network that stops in between would write
//! a letter ten times, or have whole words deleted. So each is pressed and let go at
//! once there, and one that is held here is pressed again from here. iOS also loses some
//! of those that come all at once, as they do when the network goes on: none leaves
//! before the last one has arrived.
//!
//! And half a message is never sent. When something typed gets lost all the same, nothing
//! more is written before whoever types has seen it.
use std::{cell::Cell, future::Future, rc::Rc, time::Duration};

use tokio::time::{Instant, sleep, sleep_until};

type Done = Result<(), idevice::IdeviceError>;
const fn ms(n: u64) -> Duration { Duration::from_millis(n) }

pub const COMMAND: u16 = 0xE3;
pub const OPTION: u16 = 0xE2;
const ENTER: u16 = 0x28;
const ESCAPE: u16 = 0x29;
const BACK: u16 = 0x2A;
const CAPS: u16 = 0x39;
const PAD: u16 = 0x58;
const SPACE: u16 = 0x2C;
const RIGHT: u16 = 0x4F;
const LEFT: u16 = 0x50;
/// On a French keyboard it writes nothing until the next one: ^.
const DEAD: u16 = 0x2F;

/// How long a key is down there, and how long there is none before the next one.
const HOLD: Duration = ms(15);
const GAP: Duration = ms(15);
/// The same for the two arrows of `settle`, which write nothing: the picture hardly has the
/// time to show them. iOS 27.3 took them one after the other without any wait for the network.
const ARROW: Duration = ms(4);
/// A chord takes its time, as on the iPhone's own keyboards.
const EACH: Duration = ms(18);
/// One that is held counts again after this long, then so often.
const HELD: Duration = ms(400);
const AGAIN: Duration = ms(60);
/// Where a finger has just left the glass, iOS's own keyboard may be coming up. It
/// loses what is typed meanwhile, but for the first key.
const COMES: Duration = ms(600);
/// So long what is typed waits for the picture, or for the network.
const PATIENCE: Duration = Duration::from_secs(8);
/// After a wait longer than this, what was held up on its way here is still to come: that
/// it is locked by now, or that its picture stands still. It gets a moment to tell.
const SLOW: Duration = ms(250);
const NEWS: Duration = ms(200);
/// Whoever sees that something is missing stops for that long. And reads what is said of
/// it for that long before the answer.
const STOP: Duration = ms(1000);
const READ: Duration = ms(400);
/// After that long, nobody thinks of it any more.
const LATER: Duration = Duration::from_secs(60);

/// Those that change what the others write: they are held there for as long as here.
fn changes(key: u16) -> bool { key >= 0xE0 || key == CAPS }
/// Those that write or do something by themselves.
pub fn writes(key: u16) -> bool { !changes(key) }

/// Where something is meant to go: to an iPhone that is locked, or to one that is open, and
/// how often that was led elsewhere before, by its buttons or to another app.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Place { pub locked: bool, pub visit: u32 }

pub trait Iphone {
    fn key(&self, key: u16, down: bool) -> impl Future<Output = Done>;
    /// How much it was sent in all, and whether it has as much as that.
    fn sent(&self) -> u64;
    fn has(&self, all: u64) -> bool;
    /// Whether its picture stands still for somebody who looks at it.
    fn still(&self) -> bool;
    /// Where what is typed goes now.
    fn place(&self) -> Place;
    /// When a finger last left its glass, or something else was opened.
    fn tapped(&self) -> Option<Instant>;
    /// Nothing that was typed waits any more.
    fn rests(&self) {}
}

/// What became of one that was typed: it is written, or it is missing. Or it would send
/// what has a hole in it, and has to be typed once more.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Went { There, Nowhere, Asks }

/// Whether something typed got lost. It outlives the session, which may end by it.
#[derive(Default, Clone, Copy)]
pub enum Hole {
    #[default]
    None,
    /// What is typed without a stop was meant to come after it, and is forgotten too. Since
    /// when none came.
    Open(Instant),
    /// It was seen, or so it seems: they went on after a stop. The first Enter asks.
    Seen(Instant),
    Asked(Instant),
}
impl Hole {
    pub fn open() -> Self { Self::Open(Instant::now()) }
    pub fn is_open(self) -> bool { matches!(self, Self::Open(_)) }
    /// One more is typed: an Enter? And is the iPhone in sight?
    fn takes(&mut self, enter: bool, sight: bool) -> Went {
        let now = Instant::now();
        let (next, went) = match *self {
            Self::Open(last) if !sight || now < last + STOP => (Self::open(), Went::Nowhere),
            Self::Open(_) if !enter => (Self::Seen(now), Went::There),
            // Nobody can read yet what is asked.
            Self::Seen(_) | Self::Asked(_) if enter && !sight => (Self::Seen(now), Went::Asks),
            Self::Seen(t) if now >= t + LATER => (Self::None, Went::There),
            Self::Seen(_) if !enter => (Self::Seen(now), Went::There),
            Self::Open(_) | Self::Seen(_) => (Self::Asked(now), Went::Asks),
            // Not an answer yet.
            Self::Asked(t) if enter && now < t + READ => (*self, Went::Asks),
            Self::Asked(t) if !enter && now < t + STOP => (Self::open(), Went::Nowhere),
            Self::Asked(_) | Self::None => (Self::None, Went::There),
        };
        *self = next;
        went
    }
}

/// What was typed last. iOS's own keyboard follows what is typed here, and corrects it, but
/// loses its way over an apostrophe or an accent. From then on it takes the end of one word
/// and the start of the next for a single one, and puts the first back in its place at each
/// space: "c'est là que j'ai passé mes vacances" became "c'est là j'ai passé" (seen on iOS
/// 27.3). Once the cursor has moved it reads again what is really there.
#[derive(Default, Clone, Copy)]
struct Wrote {
    /// How many are right before the cursor for sure, and whether the last one is part of a word.
    before: u32, word: bool,
    /// iOS may have lost its way since.
    astray: bool, visit: u32, at: Option<Instant>,
}

pub struct Typist<I> {
    pub to: I, hole: Rc<Cell<Hole>>, wrote: Wrote,
    /// Those that change the others and are down there.
    with: Vec<u16>,
    /// The one that is held, when it counts again, and where.
    held: Option<(u16, Instant, Place)>,
    /// How much was sent with the last one, and from when on the next may go. When the last one was
    /// typed, and whether that was on the lock screen.
    last: Option<(u64, Instant)>, hand: Option<(Instant, bool)>,
}

impl<I: Iphone> Typist<I> {
    pub fn new(to: I, hole: Rc<Cell<Hole>>) -> Self { Self { to, hole, wrote: Wrote::default(), with: Vec::new(), held: None, last: None, hand: None } }

    /// It is missing there.
    pub fn nowhere(&self) -> Went { self.hole.set(Hole::open()); Went::Nowhere }
    /// Whether all of it is there by now.
    pub fn arrived(&self) -> bool { self.last.is_none_or(|(all, _)| self.to.has(all)) }

    /// Waits for the turn of one that was meant for this `place`: the last one is there, and
    /// the picture goes on. Or tells why it can't be: that takes too long, or it is another
    /// place by now. The journal hears of it, and of long waits, but never of what is typed.
    async fn turn(&self, place: Place) -> Result<(), &'static str> {
        if let Some(t) = self.to.tapped() { sleep_until(t + COMES).await }
        let (began, mut picture) = (Instant::now(), false);
        loop {
            let from = Instant::now();
            loop {
                let still = self.to.still();
                if !still && self.arrived() { break }
                picture |= still;
                if began.elapsed() > PATIENCE { return Err(if picture { "the picture stood still for too long" } else { "the network stopped for too long" }) }
                sleep(ms(3)).await;
            }
            if from.elapsed() < SLOW { break }
            sleep(NEWS).await;
        }
        if began.elapsed() > STOP { eprintln!("omaphone: what is typed waited {} ms for the {}", began.elapsed().as_millis(), if picture { "picture" } else { "network" }) }
        if let Some((_, next)) = self.last { sleep_until(next).await }
        if self.to.place() == place { Ok(()) } else { Err("the iPhone went elsewhere meanwhile") }
    }
    /// Whether this one may be written, once it is its turn.
    async fn may(&mut self, key: u16, place: Place) -> Went {
        // Whoever goes on typing hasn't seen yet that it got locked meanwhile, or opened.
        let (now, was) = (Instant::now(), self.hand);
        self.hand = Some((now, place.locked));
        if was.is_some_and(|(t, locked)| locked != place.locked && now < t + STOP) { return self.nowhere() }
        let mut hole = self.hole.get();
        let went = hole.takes(matches!(key, ENTER | PAD), !self.to.still());
        self.hole.set(hole);
        if went == Went::There && let Err(why) = self.turn(place).await { eprintln!("omaphone: something typed is lost: {why}"); return self.nowhere() }
        went
    }
    async fn press(&mut self, key: u16) -> Done { self.press_for(key, HOLD, GAP).await }
    async fn press_for(&mut self, key: u16, hold: Duration, gap: Duration) -> Done {
        #[cfg(feature = "trial")]
        crate::mark!("TYPED {}", if matches!(key, LEFT | RIGHT) { "an arrow" } else { "one" });
        self.to.key(key, true).await?;
        sleep(hold).await;
        self.to.key(key, false).await?;
        self.last = Some((self.to.sent(), Instant::now() + gap));
        Ok(())
    }

    /// It has the last one, and had time for it.
    async fn had(&self) {
        let end = Instant::now() + PATIENCE;
        while !self.arrived() && Instant::now() < end { sleep(ms(3)).await }
        if let Some((_, next)) = self.last { sleep_until(next).await }
    }
    async fn change(&mut self, key: u16, down: bool) -> Done {
        self.had().await;
        self.to.key(key, down).await?;
        self.last = Some((self.to.sent(), Instant::now() + GAP));
        Ok(())
    }
    /// Whether what was typed last is still right before the cursor: no finger was there since.
    fn goes_on(&self, place: Place) -> bool { self.wrote.visit == place.visit && self.to.tapped().is_none_or(|t| self.wrote.at.is_some_and(|at| t < at)) }
    fn wrote(&mut self, key: u16, place: Place) {
        let (on, shift, other) = (self.goes_on(place), self.with.iter().any(|k| matches!(k, 0xE1 | 0xE5)), self.with.iter().any(|k| !matches!(k, 0xE1 | 0xE5)));
        let w = &mut self.wrote;
        if w.visit != place.visit { w.astray = false }
        if !on { w.before = 0 }
        (w.before, w.word) = match key {
            BACK => (w.before.saturating_sub(1), true),
            DEAD => (w.before, false),
            SPACE => (w.before + 1, false),
            0x04..=0x27 | 0x2D..=0x38 | 0x64 if !other => (w.before + 1, true),
            _ => (0, false),
        };
        // Where a French keyboard has its accents and its apostrophe, and others theirs.
        w.astray |= other || matches!(key, 0x1E..=0x27 if !shift) || matches!(key, DEAD | 0x34);
        (w.visit, w.at) = (place.visit, Some(Instant::now()));
    }
    /// One to the left and back: it changes nothing, but iOS finds its way again. Only where
    /// that is sure: right after what was typed here, so that nothing is selected.
    async fn settle(&mut self, place: Place) -> Result<bool, idevice::IdeviceError> {
        let w = self.wrote;
        if !(w.astray && w.word && w.before > 0) || place.locked || !self.goes_on(place) || self.with.iter().any(|k| !matches!(k, 0xE1 | 0xE5)) { return Ok(true) }
        // With Shift they would select.
        let shifts = self.with.clone();
        for s in &shifts { self.change(*s, false).await? }
        // Never one without the other.
        for arrow in [LEFT, RIGHT] { self.had().await; self.press_for(arrow, ARROW, ARROW).await? }
        for s in &shifts { self.change(*s, true).await? }
        Ok(match self.turn(place).await { Ok(()) => true, Err(why) => { eprintln!("omaphone: something typed is lost: {why}"); false } })
    }

    /// A key goes down here, or comes up.
    pub async fn key(&mut self, key: u16, down: bool, place: Place) -> Result<Went, idevice::IdeviceError> {
        // It writes nothing by itself, and is let go in any case.
        if changes(key) {
            if key != CAPS { self.with.retain(|k| *k != key); if down { self.with.push(key) } }
            self.change(key, down).await?;
            return Ok(Went::There);
        }
        if !down { if self.held.is_some_and(|h| h.0 == key) { self.held = None } return Ok(Went::There) }
        self.held = None;
        let (from, went) = (Instant::now(), self.may(key, place).await);
        if went != Went::There { return Ok(went) }
        if key == SPACE && !self.settle(place).await? { return Ok(self.nowhere()) }
        self.press(key).await?;
        self.wrote(key, place);
        // Nobody wants a message sent twice, nor a wrong passcode.
        if !matches!(key, ENTER | PAD | ESCAPE) && (!place.locked || key == BACK) { self.held = Some((key, from + HELD, place)) }
        Ok(went)
    }
    /// Comes back when the one that is held counts once more.
    pub async fn due(&self) -> bool {
        match self.held { Some((_, at, place)) => { sleep_until(at).await; self.turn(place).await.is_ok() } None => std::future::pending().await }
    }
    pub async fn again(&mut self, due: bool) -> Done {
        let Some((key, _, place)) = self.held.take().filter(|_| due) else { return Ok(()) };
        self.press(key).await?;
        self.wrote(key, place);
        self.held = Some((key, Instant::now() + AGAIN, place));
        Ok(())
    }
    /// A key with another one held.
    pub async fn chord(&mut self, with: u16, key: u16, place: Place) -> Result<Went, idevice::IdeviceError> {
        if !(0x04..=0x65).contains(&key) { return Ok(Went::There) }
        self.held = None;
        let went = self.may(key, place).await;
        if went != Went::There { return Ok(went) }
        // It may select, or lead to another field. By words, it stays in this one.
        self.wrote = Wrote { astray: self.wrote.astray && with == OPTION, visit: self.wrote.visit, ..Wrote::default() };
        for (k, down) in [(with, true), (key, true), (key, false), (with, false)] { self.to.key(k, down).await?; sleep(EACH).await }
        self.last = Some((self.to.sent(), Instant::now() + GAP));
        Ok(went)
    }
}

#[cfg(test)]
pub mod tests {
    use std::{cell::RefCell, rc::Rc};

    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    use super::*;

    /// An iPhone at the end of a network that stops at times. What is sent meanwhile comes
    /// all at once when it goes on. It writes what is typed the way iOS does.
    #[derive(Clone, Default)]
    pub struct Fake(pub Rc<RefCell<Room>>);
    #[derive(Default)]
    pub struct Room { pub sent: Vec<(Instant, u16, bool)>, pub stops: Vec<(Instant, Instant)>, pub blind: Vec<(Instant, Instant)>, pub tapped: Option<Instant>, pub locks: Option<Instant>, pub visit: u32, pub rests: u32 }
    const WAY: Duration = ms(6);
    fn within(all: &[(Instant, Instant)], t: Instant) -> Option<Instant> { all.iter().find(|s| t >= s.0 && t < s.1).map(|s| s.1) }
    impl Room {
        fn comes(&self, t: Instant) -> Instant { within(&self.stops, t + WAY).unwrap_or(t + WAY) }
        /// Those that changed the others when each was sent, as iOS heard it: of the keys
        /// that come within five milliseconds, only the first counts.
        fn shifted(&self) -> Vec<(u16, bool)> {
            let (mut shift, mut wrote, mut last) = (false, Vec::new(), None::<Instant>);
            for (t, k, down) in &self.sent {
                let t = self.comes(*t);
                if !changes(*k) && !down { continue }
                if last.is_some_and(|l| t < l + ms(5)) { continue }
                last = Some(t);
                if changes(*k) { shift = *down } else { wrote.push((*k, shift)) }
            }
            wrote
        }
        /// Which keys counted, and when: one that is still down after 0.4 s is repeated
        /// ten times a second.
        pub fn wrote(&self) -> Vec<u16> {
            let all: Vec<_> = self.sent.iter().map(|(t, k, d)| (self.comes(*t), *k, *d)).collect();
            let (mut wrote, mut last) = (Vec::new(), None::<Instant>);
            for (i, (t, k, down)) in all.iter().enumerate() {
                if !down || changes(*k) { continue }
                if last.is_some_and(|l| *t < l + ms(5)) { continue }
                last = Some(*t);
                wrote.push(*k);
                let up = all[i..].iter().find(|e| e.1 == *k && !e.2).map_or(*t + ms(10_000), |e| e.0);
                let mut again = *t + ms(400);
                while again < up { wrote.push(*k); again += ms(100) }
            }
            wrote
        }
    }
    impl Iphone for Fake {
        async fn key(&self, key: u16, down: bool) -> Done { self.0.borrow_mut().sent.push((Instant::now(), key, down)); Ok(()) }
        fn sent(&self) -> u64 { self.0.borrow().sent.len() as u64 }
        fn has(&self, all: u64) -> bool { let r = self.0.borrow(); r.sent.iter().filter(|s| r.comes(s.0) + WAY <= Instant::now()).count() as u64 >= all }
        fn still(&self) -> bool { within(&self.0.borrow().blind, Instant::now()).is_some() }
        fn tapped(&self) -> Option<Instant> { self.0.borrow().tapped }
        fn place(&self) -> Place { let r = self.0.borrow(); Place { locked: r.locks.is_some_and(|t| t <= Instant::now()), visit: r.visit } }
        fn rests(&self) { self.0.borrow_mut().rests += 1 }
    }
    /// As the session does it.
    async fn types(fake: Fake, mut keys: UnboundedReceiver<(u16, bool, Place)>) -> bool {
        let mut t = Typist::new(fake, Rc::default());
        loop {
            tokio::select! {
                biased;
                k = keys.recv() => match k { Some((k, down, place)) => if t.key(k, down, place).await.unwrap() != Went::There { return false }, None => return true },
                due = t.due() => t.again(due).await.unwrap(),
            }
        }
    }
    /// Those keys, each at its time in milliseconds, and how long it is down.
    async fn play(keys: &[(u64, u16, u64)], room: impl FnOnce(Instant, &mut Room)) -> (bool, Fake, Instant) {
        let (fake, start) = (Fake::default(), Instant::now());
        room(start, &mut fake.0.borrow_mut());
        let mut all: Vec<_> = keys.iter().flat_map(|(at, k, long)| [(*at, *k, true), (at + long, *k, false)]).collect();
        all.sort_by_key(|a| a.0);
        let ((to, from), there) = (unbounded_channel(), fake.clone());
        let hand = async move { for (at, k, down) in all { sleep_until(start + ms(at)).await; let _ = to.send((k, down, there.place())); } sleep(ms(20)).await };
        let (went, ()) = tokio::join!(types(fake.clone(), from), hand);
        (went, fake, start)
    }

    /// "une phrase", a letter each 90 ms, each held for as long as the next one comes, and
    /// a letter taken back.
    fn phrase() -> Vec<(u64, u16, u64)> { [0x18, 0x11, 0x08, 0x2C, 0x13, 0x0B, 0x15, BACK, 0x15, 0x04, 0x16, 0x08].into_iter().enumerate().map(|(i, k)| (i as u64 * 90, k, 110)).collect() }
    fn keys(p: &[(u64, u16, u64)]) -> Vec<u16> { p.iter().map(|k| k.1).collect() }

    /// Wherever the network stops, and for however long, each key counts once and in its
    /// turn. Told as they come, some were lost, or repeated.
    #[tokio::test(start_paused = true)]
    async fn each_key_once() {
        let (phrase, mut wrong) = (phrase(), 0);
        for from in (0..1200).step_by(7) {
            for long in [150, 700, 1900] {
                let stops = |start: Instant, r: &mut Room| r.stops.push((start + ms(from), start + ms(from + long)));
                let (went, fake, _) = play(&phrase, stops).await;
                let wrote = fake.0.borrow().wrote();
                // Only when it stops within the 15 ms that a key is down.
                let parted = fake.0.borrow().sent.chunks(2).any(|c| { let r = fake.0.borrow(); r.comes(c[1].0) - r.comes(c[0].0) > ms(400) });
                assert!(went && (parted || wrote == keys(&phrase)), "stops at {from} for {long}: {wrote:?}");
                // As it was before.
                let start = Instant::now();
                let mut old = Room::default();
                stops(start, &mut old);
                old.sent = phrase.iter().flat_map(|(at, k, long)| [(start + ms(*at), *k, true), (start + ms(at + long), *k, false)]).collect();
                old.sent.sort_by_key(|s| s.0);
                wrong += (old.wrote() != keys(&phrase)) as u32;
            }
        }
        assert!(wrong > 300, "{wrong}");
    }

    /// On a good network nothing waits, and a fast hand is followed.
    #[tokio::test(start_paused = true)]
    async fn at_once() {
        let (_, fake, start) = play(&phrase(), |_, _| ()).await;
        let r = fake.0.borrow();
        assert_eq!(r.wrote(), keys(&phrase()));
        assert!(r.sent.iter().filter(|s| s.2).enumerate().all(|(i, s)| s.0 == start + ms(90 * i as u64)));
        assert!(r.sent.chunks(2).all(|c| c[0].1 == c[1].1 && c[1].0 - c[0].0 == HOLD));
        drop(r);
        // All at once: some thirty a second.
        let (_, fake, start) = play(&(0..30).map(|i| (0, 4 + i, 5)).collect::<Vec<_>>(), |_, _| ()).await;
        let r = fake.0.borrow();
        assert_eq!(r.wrote(), (4..34).collect::<Vec<_>>());
        assert!(r.sent.last().unwrap().0 - start < ms(1050), "{:?}", r.sent.last().unwrap().0 - start);
    }

    /// Held here, it is repeated from here, and stops when it is let go: also while the
    /// network stops, or the picture.
    #[tokio::test(start_paused = true)]
    async fn held() {
        let count = async |long, room: &dyn Fn(Instant, &mut Room)| { let (_, fake, _) = play(&[(0, BACK, long)], |s, r| room(s, r)).await; fake.0.borrow().wrote().len() };
        assert_eq!(count(390, &|_, _| ()).await, 1);
        assert!((9..=11).contains(&count(1000, &|_, _| ()).await));
        // One was on its way when that was found out.
        assert_eq!(count(1000, &|s, r| r.stops.push((s + ms(30), s + ms(5000)))).await, 2);
        assert_eq!(count(1000, &|s, r| r.blind.push((s + ms(30), s + ms(5000)))).await, 1);
        // A message isn't sent twice, and another key takes its place.
        assert_eq!(play(&[(0, ENTER, 2000)], |_, _| ()).await.1.0.borrow().wrote().len(), 1);
        assert_eq!(play(&[(0, BACK, 3000), (200, 4, 50)], |_, _| ()).await.1.0.borrow().wrote(), [BACK, 4]);
    }

    /// Nothing is typed blindly, nor lost: it waits until the picture is back. After a long
    /// time all of it is forgotten.
    #[tokio::test(start_paused = true)]
    async fn seen_first() {
        let (went, fake, start) = play(&phrase(), |s, r| r.blind.push((s + ms(200), s + ms(2600)))).await;
        assert!(went && fake.0.borrow().wrote() == keys(&phrase()));
        assert!(fake.0.borrow().sent.iter().all(|s| s.0 < start + ms(200) || s.0 >= start + ms(2600)));
        let (went, fake, _) = play(&phrase(), |s, r| r.blind.push((s + ms(200), s + ms(12_000)))).await;
        assert!(!went && fake.0.borrow().wrote() == keys(&phrase()[..3]));
        // Nor is it typed on the lock screen that came meanwhile, whatever stopped, and
        // however soon that is over.
        for (from, long, network) in [(200, 2400, false), (200, 2400, true), (160, 900, true)] {
            for locks in (from..from + long + 100).step_by(50) {
                let (went, fake, start) = play(&phrase(), |s, r| { let stop = (s + ms(from), s + ms(from + long)); if network { r.stops.push(stop) } else { r.blind.push(stop) } r.locks = Some(s + ms(locks)) }).await;
                let r = fake.0.borrow();
                assert!(!went && r.sent.iter().all(|k| k.0 < start + ms(locks)), "{from} {long} {network} {locks}: {:?}", r.wrote());
            }
        }
        // The network goes on, and only then is it seen that the picture stands still.
        let (went, fake, start) = play(&phrase(), |s, r| { r.stops.push((s + ms(230), s + ms(1500))); r.blind.push((s + ms(1600), s + ms(4000))) }).await;
        assert!(went && fake.0.borrow().wrote() == keys(&phrase()));
        assert!(fake.0.borrow().sent.iter().all(|s| s.0 < start + ms(300) || s.0 >= start + ms(4000)), "{:?}", fake.0.borrow().sent.iter().map(|s| s.0 - start).collect::<Vec<_>>());
    }

    /// One that is held is let go when the iPhone gets locked: digits by the dozen would be
    /// wrong passcodes. And none is repeated there at all.
    #[tokio::test(start_paused = true)]
    async fn never_held_on_its_lock_screen() {
        for key in [0x1E, BACK] {
            let (_, fake, start) = play(&[(0, key, 5000)], |s, r| r.locks = Some(s + ms(1000))).await;
            let r = fake.0.borrow();
            assert!((9..=11).contains(&r.wrote().len()) && r.sent.iter().all(|s| s.0 < start + ms(1000)), "{:?}", r.wrote());
        }
        let count = async |key| play(&[(0, key, 1000)], |s, r| r.locks = Some(s)).await.1.0.borrow().wrote().len();
        assert_eq!(count(0x59).await, 1);
        assert!((9..=11).contains(&count(BACK).await));
    }

    /// Who types without looking goes on when the iPhone gets locked: nothing of that is
    /// taken for a passcode. After a stop, it is one.
    #[tokio::test(start_paused = true)]
    async fn nothing_goes_on_there() {
        for locks in (70..1000).step_by(70) {
            let (fake, start) = (Fake::default(), Instant::now());
            fake.0.borrow_mut().locks = Some(start + ms(locks));
            let mut t = Typist::new(fake.clone(), Rc::default());
            for i in 0..20 { let _ = t.key(4 + i, true, fake.place()).await.unwrap(); sleep(ms(120)).await }
            assert!(fake.0.borrow().sent.iter().all(|k| !k.2 || k.0 < start + ms(locks)), "{locks}");
            let wrote = fake.0.borrow().wrote().len();
            sleep(ms(1000)).await;
            for i in 0..6 { assert_eq!(t.key(0x59 + i, true, fake.place()).await.unwrap(), Went::There); sleep(ms(120)).await }
            assert_eq!(fake.0.borrow().wrote().len(), wrote + 6);
        }
        // What waits for the picture was meant for the app that was there before.
        let fake = Fake::default();
        fake.0.borrow_mut().blind.push((Instant::now(), Instant::now() + ms(2000)));
        let mut t = Typist::new(fake.clone(), Rc::default());
        let (there, _) = tokio::join!(t.key(4, true, Place::default()), async { sleep(ms(900)).await; fake.0.borrow_mut().visit = 1 });
        assert_eq!(there.unwrap(), Went::Nowhere);
    }

    /// Once something got lost, all is forgotten until there is a stop, and the first Enter
    /// asks. Whoever goes on without looking is never taken for somebody who answers.
    #[tokio::test(start_paused = true)]
    async fn no_half_message() {
        use Went::*;
        let mut hole = Hole::default();
        assert_eq!((hole.takes(false, true), hole.takes(true, true)), (There, There));
        hole = Hole::open();
        for _ in 0..40 { sleep(ms(150)).await; assert_eq!((hole.takes(false, true), hole.takes(true, true)), (Nowhere, Nowhere)); }
        // A stop counts only when the iPhone is in sight.
        sleep(ms(3000)).await;
        assert_eq!(hole.takes(false, false), Nowhere);
        sleep(ms(1100)).await;
        assert_eq!((hole.takes(false, true), hole.takes(false, true), hole.takes(true, true)), (There, There, Asks));
        // Pressed twice in a row, it is no answer. After a moment it is.
        sleep(ms(100)).await;
        assert_eq!(hole.takes(true, true), Asks);
        sleep(ms(500)).await;
        assert_eq!((hole.takes(true, true), hole.takes(true, true)), (There, There));
        // They go on to the next message without a look at this one.
        hole = Hole::open();
        sleep(ms(1500)).await;
        assert_eq!(hole.takes(true, true), Asks);
        for _ in 0..10 { sleep(ms(200)).await; assert_eq!(hole.takes(false, true), Nowhere); }
        assert_eq!(hole.takes(true, true), Nowhere);
        // They mend it first.
        sleep(ms(1500)).await;
        assert_eq!(hole.takes(true, true), Asks);
        sleep(ms(1500)).await;
        assert_eq!((hole.takes(false, true), hole.takes(true, true)), (There, There));
        // Long after, nobody thinks of it any more. A long message isn't long after.
        hole = Hole::open();
        sleep(ms(1500)).await;
        for _ in 0..200 { assert_eq!(hole.takes(false, true), There); sleep(ms(400)).await; }
        assert_eq!(hole.takes(true, true), Asks);
        sleep(ms(1500)).await;
        assert_eq!((hole.takes(true, true), hole.takes(true, true)), (There, There));
        hole = Hole::open();
        sleep(ms(1500)).await;
        assert_eq!(hole.takes(false, true), There);
        sleep(LATER).await;
        assert_eq!(hole.takes(true, true), There);
        // Where nobody can read what is asked, nobody answers.
        for first in [true, false] {
            hole = Hole::open();
            sleep(ms(1500)).await;
            assert_eq!(hole.takes(false, true), There);
            if first { assert_eq!(hole.takes(true, true), Asks) }
            for _ in 0..3 { sleep(ms(900)).await; assert_eq!(hole.takes(true, false), Asks); }
            sleep(ms(900)).await;
            assert_eq!(hole.takes(true, true), Asks);
            sleep(ms(900)).await;
            assert_eq!(hole.takes(true, true), There);
        }
    }

    /// Right after a tap, iOS's own keyboard comes up.
    #[tokio::test(start_paused = true)]
    async fn after_a_tap() {
        let (_, fake, start) = play(&phrase(), |s, r| r.tapped = Some(s)).await;
        let r = fake.0.borrow();
        assert_eq!((r.wrote(), r.sent[0].0), (keys(&phrase()), start + COMES));
    }

    /// Shift is down there for as long as here, around what it changes.
    #[tokio::test(start_paused = true)]
    async fn capitals() {
        for stop in [None, Some((60, 900)), Some((130, 1500))] {
            let (_, fake, _) = play(&[(0, 0xE1, 150), (50, 4, 120), (200, 5, 60), (300, 0xE1, 200), (330, 6, 20), (360, 7, 200)], |s, r| if let Some((a, b)) = stop { r.stops.push((s + ms(a), s + ms(b))) }).await;
            assert_eq!(fake.0.borrow().shifted(), [(4, true), (5, false), (6, true), (7, true)], "{stop:?}");
        }
    }

    /// On a French keyboard, as whoever types there presses them: every 90 ms, each for 60.
    /// Capitals are held with Shift, which comes up only after the space that follows.
    fn french(text: &str) -> Vec<(u64, u16, u64)> {
        let (mut all, mut at) = (Vec::new(), 0);
        for c in text.chars() {
            let low = c.to_ascii_lowercase();
            let key = match low { ' ' => SPACE, 'é' => 0x1F, '\'' => 0x21, 'è' => 0x24, 'ç' => 0x26, 'à' => 0x27, 'ù' => 0x34, '^' => DEAD, 'm' => 0x33, ',' => 0x10, '<' => BACK, 'a' => 0x14, 'q' => 0x04, 'z' => 0x1A, 'w' => 0x1D, _ => 4 + (low as u8 - b'a') as u16 };
            if c.is_ascii_uppercase() { all.push((at, 0xE1, 200)); at += 30 }
            all.push((at, key, 60));
            at += 90;
        }
        all
    }
    /// What an iPhone writes of it that loses its way as iOS 27.3 does: after an apostrophe
    /// or an accent, a word that is over without the cursor having moved takes the next one
    /// with it. The keys stand for what they write. Shift with an arrow would select.
    fn text(room: &Room) -> (Vec<u16>, usize) {
        let (mut text, mut at, mut astray, mut word, mut moved, mut shift) = (vec![9999u16; 3], 0usize, false, 0usize, true, false);
        text.clear();
        for (_, k, down) in &room.sent {
            if *k == 0xE1 { shift = *down }
            if !down || changes(*k) { continue }
            match *k {
                LEFT | RIGHT => { assert!(!shift, "it selects"); at = if *k == LEFT { at.saturating_sub(1) } else { (at + 1).min(text.len()) }; moved = true }
                BACK => if at > 0 { at -= 1; text.remove(at); },
                SPACE => {
                    // The word goes, and the space takes its place.
                    if astray && !moved && word > 1 { while at > 0 && text[at - 1] != SPACE { at -= 1; text.remove(at); } if at > 0 { at -= 1; text.remove(at); } }
                    text.insert(at, SPACE); at += 1; word += 1;
                    if moved { word = 1 }
                    moved = false;
                }
                k => { astray |= matches!(k, 0x1E..=0x27 | 0x34); text.insert(at, k); at += 1 }
            }
        }
        (text, at)
    }

    /// Whole sentences with all their words, however good the network. Where nothing led iOS
    /// astray, nothing but what is typed goes there.
    #[tokio::test(start_paused = true)]
    async fn no_word_is_taken_back() {
        let hard = ["c'est là que j'ai passé mes vacances avec mon frère", "puis l'été où ça ira très bien, là j'aime déjà marcher longtemps", "C'est à Aix où j'étais", "l'h^otel d'à c^oté est oui<<<< fermé  là"];
        for sentence in hard {
            for stop in [None, Some((700, 900)), Some((1300, 2500))] {
                let keys_ = french(sentence);
                let (went, fake, _) = play(&keys_, |s, r| if let Some((a, long)) = stop { r.stops.push((s + ms(a), s + ms(a + long))) }).await;
                let mut meant = Vec::new();
                for k in keys_.iter().map(|k| k.1).filter(|k| !changes(*k)) { if k == BACK { meant.pop(); } else { meant.push(k) } }
                let r = fake.0.borrow();
                assert!(went && text(&r) == (meant.clone(), meant.len()), "{sentence} {stop:?}: {:?}", r.sent.iter().filter(|s| s.2).map(|s| s.1).collect::<Vec<_>>());
                // Told just what was typed, it loses some.
                let bare = Room { sent: r.sent.iter().filter(|s| !matches!(s.1, LEFT | RIGHT)).copied().collect(), ..Room::default() };
                assert!(text(&bare).0.len() < meant.len(), "{sentence}");
            }
        }
        let plain = french("je vais prendre une photo du chat, puis le train");
        let (_, fake, _) = play(&plain, |_, _| ()).await;
        assert_eq!(fake.0.borrow().wrote(), keys(&plain));
    }

    /// The cursor is never moved where something may be selected, or where it may stand at
    /// the start: only right after what was typed there. Nor on the lock screen.
    #[tokio::test(start_paused = true)]
    async fn moves_nothing_else() {
        let arrows = |f: &Fake| f.0.borrow().sent.iter().filter(|s| s.2 && matches!(s.1, LEFT | RIGHT)).count();
        let hands = async |then: &dyn Fn(&mut Room), key: Option<u16>| {
            let fake = Fake::default();
            let mut t = Typist::new(fake.clone(), Rc::default());
            for k in french("c'est là") { t.key(k.1, true, fake.place()).await.unwrap(); t.key(k.1, false, fake.place()).await.unwrap(); sleep(ms(90)).await }
            assert_eq!(arrows(&fake), 2);
            then(&mut fake.0.borrow_mut());
            match key { Some(COMMAND) => { t.chord(COMMAND, 0x14, fake.place()).await.unwrap(); } Some(k) => { t.key(k, true, fake.place()).await.unwrap(); t.key(k, false, fake.place()).await.unwrap(); } None => () }
            sleep(ms(1500)).await;
            let before = arrows(&fake);
            t.key(SPACE, true, fake.place()).await.unwrap();
            arrows(&fake) - before
        };
        assert_eq!(hands(&|_| (), None).await, 2);
        assert_eq!(hands(&|r| r.tapped = Some(Instant::now()), None).await, 0);
        assert_eq!(hands(&|r| r.visit = 1, None).await, 0);
        assert_eq!(hands(&|r| r.locks = Some(Instant::now()), None).await, 0);
        for key in [COMMAND, LEFT, ENTER, ESCAPE, SPACE, DEAD] { assert_eq!(hands(&|_| (), Some(key)).await, 0, "{key:x}") }
        // Option by itself does nothing, but with it a space is another one, and an arrow goes by words.
        assert_eq!(hands(&|_| (), Some(OPTION)).await, 2);
        let fake = Fake::default();
        let mut t = Typist::new(fake.clone(), Rc::default());
        for k in french("là") { t.key(k.1, true, fake.place()).await.unwrap(); sleep(ms(90)).await }
        for k in [OPTION, SPACE] { t.key(k, true, fake.place()).await.unwrap(); }
        assert_eq!(arrows(&fake), 0);
        // All of it was taken back.
        let fake = Fake::default();
        let mut t = Typist::new(fake.clone(), Rc::default());
        for k in french("là<< ") { t.key(k.1, true, fake.place()).await.unwrap(); t.key(k.1, false, fake.place()).await.unwrap(); sleep(ms(90)).await }
        assert_eq!(arrows(&fake), 0);
    }

    /// A chord is whole, waits its turn, and leaves nothing held.
    #[tokio::test(start_paused = true)]
    async fn chords() {
        let fake = Fake::default();
        let mut t = Typist::new(fake.clone(), Rc::default());
        assert_eq!([t.key(4, true, Place::default()).await.unwrap(), t.chord(COMMAND, 6, Place::default()).await.unwrap(), t.key(5, true, Place::default()).await.unwrap()], [Went::There; 3]);
        let sent: Vec<_> = fake.0.borrow().sent.iter().map(|s| (s.1, s.2)).collect();
        assert_eq!(sent, [(4, true), (4, false), (COMMAND, true), (6, true), (6, false), (COMMAND, false), (5, true), (5, false)]);
        // Not a key at all.
        assert!(t.chord(COMMAND, 0, Place::default()).await.unwrap() == Went::There && fake.0.borrow().sent.len() == 8);
    }
    /// Whoever types at a normal pace waits for nothing, and hardly for the arrows at a space:
    /// for the network, twice, and 8 ms.
    #[tokio::test(start_paused = true)]
    async fn hardly_waits() {
        for (each, sentence) in [(90, "je vais prendre une photo du chat"), (90, "c'est là que j'ai passé mes vacances"), (120, "puis l'été où ça ira très bien")] {
            let typed: Vec<_> = french(sentence).into_iter().map(|(at, k, long)| (at / 90 * each, k, long)).collect();
            let (_, fake, start) = play(&typed, |_, _| ()).await;
            let r = fake.0.borrow();
            let went = r.sent.iter().filter(|s| s.2 && !matches!(s.1, LEFT | RIGHT)).map(|s| s.0 - start);
            for ((at, k, _), went) in typed.iter().zip(went) { let late = went - ms(*at); assert!(late <= if *k == SPACE { ms(35) } else { ms(0) }, "{sentence}: {k:x} is {late:?} late") }
        }
    }
}
