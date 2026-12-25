//! The iPhone's own light. It mirrors only with its screen on, so that one goes
//! down to its lowest meanwhile, and gets its light back at the end.
//!
//! All there is to change it are the two keys of a keyboard, one step each, and
//! all there is to see is how bright it is now. It fades from one step to the
//! next: what is read right after a step is still about the one before.
use std::{future::Future, time::Duration};

use tokio::time::sleep;

type Done = Result<(), idevice::IdeviceError>;
const fn ms(n: u64) -> Duration { Duration::from_millis(n) }

pub trait Lamp {
    /// How bright it is. `None` when it can't tell.
    fn read(&mut self) -> impl Future<Output = Option<i64>>;
    fn steps(&mut self, up: bool, count: u64) -> impl Future<Output = Done>;
}

/// Once it stays the same. A screen that has just come on tells nothing, then
/// grows to its light.
pub async fn settled(l: &mut impl Lamp, wait: u64) -> Option<i64> { still(l, wait, 1000).await }
/// Once it changes by less than one part in so many.
async fn still(l: &mut impl Lamp, wait: u64, part: u64) -> Option<i64> {
    let mut last = l.read().await?;
    for _ in 0..12 {
        sleep(ms(wait)).await;
        let now = l.read().await?;
        if now != 0 && now.abs_diff(last) * part <= last.unsigned_abs() { return Some(now) }
        last = now;
    }
    Some(last)
}
/// Whether they are the same but for one part in so many.
fn near(a: i64, b: i64, part: u64) -> bool { a.abs_diff(b) * part < b.unsigned_abs() }

/// More than its lowest, whatever the day.
const LOW: i64 = 600;

/// Down to its lowest, which has to show: keys may get lost.
pub async fn lowest(l: &mut impl Lamp, was: Option<i64>) -> Result<bool, idevice::IdeviceError> {
    for _ in 0..3 {
        l.steps(false, 17).await?;
        // It was as low already, or can't tell.
        let Some(was) = was.filter(|w| *w > LOW) else { return Ok(true) };
        for _ in 0..5 {
            sleep(ms(80)).await;
            match l.read().await { Some(now) if now < was * 9 / 10 => return Ok(true), Some(_) => {} None => break }
        }
    }
    Ok(false)
}

/// Down again, should it have come back up by itself. Where it was found then.
pub async fn hold(l: &mut impl Lamp) -> Result<Option<i64>, idevice::IdeviceError> {
    let Some(now) = l.read().await.filter(|n| *n > LOW) else { return Ok(None) };
    l.steps(false, 17).await?;
    Ok(Some(now))
}

/// So many steps above its lowest, and how bright it is there.
pub type Step = (u64, i64);

/// Back to where it was, or as near as the steps allow, which is told. From its
/// lowest, it closes in from both sides, and lets each fade end before it believes
/// it. Most often it is as many steps as the last time, and when it was as bright
/// then, it is enough that it goes there.
pub async fn back(l: &mut impl Lamp, before: i64, last: Option<Step>) -> Result<Option<Step>, idevice::IdeviceError> {
    let low = match l.read().await {
        Some(n) if (1..=LOW).contains(&n) => n,
        _ => { l.steps(false, 17).await?; let Some(n) = settled(l, 40).await.filter(|n| *n > 0) else { return Ok(None) }; n }
    };
    let (mut at, mut now, mut under, mut over) = (0u64, low, (0u64, low), None::<Step>);
    let guess = last.map_or(8, |s| s.0.clamp(1, 16));
    if last.is_some_and(|s| near(s.1, before, 160)) {
        l.steps(true, guess).await?;
        sleep(ms(60)).await;
        let Some(n) = still(l, 40, 100).await else { return Ok(None) };
        if near(n, before, 80) { return Ok(Some((guess, before))) }
        let Some(n) = settled(l, 40).await else { return Ok(None) };
        (at, now) = (guess, n);
    }
    for _ in 0..7 {
        if near(now, before, 200) { break }
        if now < before { under = (at, now) } else { over = Some((at, now)) }
        let to = match over {
            // It can't be less bright, nor more.
            Some((0, _)) => break,
            None if at == 16 => break,
            None if at == 0 => guess,
            // About a tenth more with each.
            None => (at + ((before - now) * 10 / now).max(1) as u64).min(16),
            // Between two steps: the nearer one.
            Some(o) if o.0 - under.0 == 1 => if before - under.1 < o.1 - before { under.0 } else { o.0 },
            Some(o) => (under.0 + ((before - under.1) as f64 / (o.1 - under.1).max(1) as f64 * (o.0 - under.0) as f64).round() as u64).clamp(under.0 + 1, o.0 - 1),
        };
        let last = over.is_some_and(|o| o.0 - under.0 == 1);
        l.steps(to > at, to.abs_diff(at)).await?;
        at = to;
        if last { now = if at == under.0 { under.1 } else { over.map_or(now, |o| o.1) }; break }
        sleep(ms(60)).await;
        match settled(l, 40).await { Some(n) => now = n, None => return Ok(None) }
    }
    Ok(Some((at, now)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::Instant;

    /// Seventeen steps, uneven as the real ones, and a fade. All of them are less
    /// bright when there is less `day`.
    struct Fake { at: usize, from: f64, since: Instant, deaf: usize, fade: f64, sent: usize, day: f64 }
    impl Fake {
        fn new(at: usize, fade: f64) -> Self { Self { at, from: Self::of(at), since: Instant::now(), deaf: 0, fade, sent: 0, day: 1.0 } }
        fn of(at: usize) -> f64 { [1.0, 900.0, 2600.0, 5000.0, 8000.0, 11500.0, 15200.0, 18900.0, 22046.0, 25400.0, 28300.0, 30900.0, 33200.0, 35000.0, 36300.0, 36994.0, 37582.0][at] }
        fn shown(&self) -> f64 { self.from + (Self::of(self.at) - self.from) * (self.since.elapsed().as_secs_f64() / self.fade).min(1.0) }
    }
    impl Lamp for Fake {
        async fn read(&mut self) -> Option<i64> { sleep(ms(55)).await; Some((self.shown() * self.day).round().max(1.0) as i64) }
        async fn steps(&mut self, up: bool, count: u64) -> Done {
            for _ in 0..count { sleep(ms(24)).await; self.sent += 1; if self.deaf > 0 { self.deaf -= 1; continue } (self.from, self.since) = (self.shown(), Instant::now()); self.at = if up { (self.at + 1).min(16) } else { self.at.saturating_sub(1) } }
            Ok(())
        }
    }

    #[tokio::test(start_paused = true)]
    async fn given_back_as_it_was_time_after_time() {
        for fade in [0.001, 0.15, 0.3, 0.6] {
            for at in [1, 4, 8, 12, 15, 16] {
                let (mut l, mut last) = (Fake::new(at, fade), None);
                for turn in 0..10 {
                    // It gets dark outside, once.
                    let same = turn != 0 && turn != 6;
                    if turn == 6 { l.day = 0.7 }
                    // Somebody has made it a little brighter.
                    if turn == 8 && at < 16 { l.steps(true, 1).await.unwrap(); sleep(ms(3000)).await }
                    let at = l.at;
                    let was = settled(&mut l, 40).await.unwrap();
                    assert!(lowest(&mut l, Some(was)).await.unwrap());
                    sleep(ms(3000)).await;
                    assert_eq!(l.at, 0);
                    let began = Instant::now();
                    last = back(&mut l, was, last).await.unwrap();
                    // The iPhone is waiting to be locked, and isn't kept waiting twice.
                    let (all, step) = ((fade * 1000.0) as u64, 24 * at as u64);
                    let most = match turn { 0 => 4200, 8 => all * 3 + step + if at > 4 { 900 } else { 1700 }, _ => all + step + if same { 500 } else { 650 } };
                    assert!(began.elapsed() < ms(most), "turn {turn}: {:?}, from {at} with a fade of {fade} s", began.elapsed());
                    assert_eq!(l.at, at, "turn {turn}, a fade of {fade} s");
                    sleep(ms(3000)).await;
                }
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn lost_keys_are_pressed_again() {
        let mut l = Fake::new(15, 0.3);
        l.deaf = 17;
        assert!(lowest(&mut l, Some(36994)).await.unwrap());
        assert_eq!((l.at, l.sent), (0, 34));
        // One that hears nothing isn't pressed for ever.
        l.at = 15; l.from = Fake::of(15); l.deaf = 1000; l.sent = 0;
        assert!(!lowest(&mut l, Some(36994)).await.unwrap());
        assert_eq!(l.sent, 51);
    }

    #[tokio::test(start_paused = true)]
    async fn one_that_comes_back_up_goes_down_again() {
        let mut l = Fake::new(0, 0.3);
        assert_eq!((hold(&mut l).await.unwrap(), l.sent), (None, 0));
        l.at = 8; l.from = Fake::of(8);
        assert_eq!(hold(&mut l).await.unwrap(), Some(22046));
        assert_eq!(l.at, 0);
    }

    /// The day has changed its light meanwhile: the nearest step will do.
    #[tokio::test(start_paused = true)]
    async fn between_two_steps() {
        let mut l = Fake::new(0, 0.3);
        back(&mut l, 23000, None).await.unwrap();
        assert_eq!(l.at, 8);
        let mut l = Fake::new(0, 0.3);
        // What was right the last time no longer is.
        back(&mut l, 24900, Some((4, 24900))).await.unwrap();
        assert_eq!(l.at, 9);
        let mut l = Fake::new(0, 0.3);
        back(&mut l, 60_000, None).await.unwrap();
        assert_eq!(l.at, 16);
    }
}
