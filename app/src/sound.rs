//! The iPhone's sound, played here.
//!
//! The network brings it unevenly, and the speakers never wait. A reserve
//! stands between them, as small as the network allows: it is measured all the
//! time, and a period of the sound is played twice, or skipped, where that
//! can't be heard. When nothing is left the sound goes on by itself for a
//! moment and fades, instead of breaking off.
//!
//! The iPhone sends silence too, all the time: the output opens with the first
//! real sound and closes a while after the last one, so nothing holds the
//! speakers awake.
use std::{ffi::{c_int, c_void}, sync::{Arc, atomic::{AtomicU32, AtomicU64, Ordering::{Acquire, Relaxed, Release}}}};

unsafe extern "C" {
    fn ear_open() -> *mut c_void;
    fn ear_close(e: *mut c_void);
    fn ear_read(e: *mut c_void, data: *mut u8, size: c_int, to: *mut f32, most: c_int) -> c_int;
    fn mouth_open(fill: extern "C" fn(*mut c_void, *mut f32, u32), mind: *mut c_void) -> *mut c_void;
    fn mouth_close(m: *mut c_void);
}

type Pair = [f32; 2];
const RATE: usize = 48000;
/// Packets of silence before the output closes: 5 s.
const QUIET: u32 = 500;

/// Holds two thirds of a second. One side writes, the other reads.
struct Ring { data: Box<[AtomicU64]>, written: AtomicU32, read: AtomicU32, volume: AtomicU32, holes: AtomicU32 }

impl Ring {
    const SIZE: usize = 32768;
    fn new() -> Self { Self { data: (0..Self::SIZE).map(|_| AtomicU64::new(0)).collect(), written: 0.into(), read: 0.into(), volume: 1f32.to_bits().into(), holes: 0.into() } }
    fn level(&self) -> usize { self.written.load(Acquire).wrapping_sub(self.read.load(Acquire)) as usize }
    fn push(&self, sound: &[Pair]) {
        if self.level() + sound.len() > Self::SIZE { return }
        let at = self.written.load(Relaxed);
        for (i, p) in sound.iter().enumerate() { self.data[(at as usize + i) % Self::SIZE].store((p[0].to_bits() as u64) << 32 | p[1].to_bits() as u64, Relaxed) }
        self.written.store(at.wrapping_add(sound.len() as u32), Release);
    }
    fn peek(&self, i: usize) -> Pair { let v = self.data[(self.read.load(Relaxed) as usize + i) % Self::SIZE].load(Relaxed); [f32::from_bits((v >> 32) as u32), f32::from_bits(v as u32)] }
    fn skip(&self, n: usize) { self.read.store(self.read.load(Relaxed).wrapping_add(n as u32), Release) }
}

fn mix(a: Pair, b: Pair, t: f32) -> Pair { [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t] }

/// The period that repeats best at the start of `sound`, in pairs, and how well.
fn period(sound: &[Pair]) -> (usize, f32) {
    const STEP: usize = 4;
    let mut thin = [0f32; 400];
    let n = (sound.len() / STEP).min(400);
    for i in 0..n { thin[i] = (0..STEP).map(|k| { let p = sound[i * STEP + k]; p[0] + p[1] }).sum() }
    let span = 120;
    let own: f32 = thin[..span].iter().map(|v| v * v).sum();
    let (mut best, mut score) = (120, -1.0);
    for lag in 40..(n - span) {
        let (mut both, mut far) = (0.0, 1e-9);
        for i in 0..span { both += thin[i] * thin[i + lag]; far += thin[i + lag] * thin[i + lag] }
        let s = both / (own * far + 1e-12).sqrt();
        if s > score { score = s; best = lag }
    }
    // Too faint to be heard either way.
    (best * STEP, if own < 1e-3 { 1.0 } else { score })
}

/// The reading side: it lives on PipeWire's thread, and never waits.
struct Reader {
    ring: Arc<Ring>,
    started: bool,
    /// What was played last, to go on from it.
    past: [Pair; 1600],
    /// How far into a hole, and the period that fills it.
    hole: usize,
    loops: usize,
    fade: usize,
    /// The least that was left over, for each quarter of the last seconds.
    least: [usize; 16],
    slot: usize,
    left: usize,
    /// How much has to be left over: more after a hole, for a while.
    guard: f32,
    since: usize,
    volume: f32,
}

impl Reader {
    fn new(ring: Arc<Ring>) -> Self { Self { ring, started: false, past: [[0.0; 2]; 1600], hole: 0, loops: 480, fade: 0, least: [usize::MAX; 16], slot: 0, left: RATE / 4, guard: 0.008 * RATE as f32, since: 0, volume: 0.0 } }

    fn remember(&mut self, sound: &[Pair]) {
        let n = sound.len().min(1600);
        self.past.copy_within(n.., 0);
        self.past[1600 - n..].copy_from_slice(&sound[sound.len() - n..]);
    }

    fn fill(&mut self, to: &mut [Pair]) {
        let need = to.len();
        let level = self.ring.level();
        if !self.started {
            if level < need + self.guard as usize + RATE / 100 { to.fill([0.0; 2]); return }
            // What waited while the output opened is late already.
            let much = need + self.guard as usize + RATE / 50;
            if level > much { self.ring.skip(level - much) }
            self.started = true;
            self.fade = 144;
            self.least = [usize::MAX; 16];
        }
        // Far too much came at once: it goes on from what is recent.
        let level = self.ring.level();
        let far = need + self.guard as usize + RATE / 4;
        if self.hole == 0 && level > far {
            self.lose();
            self.hole = 1;
            self.ring.skip(level - need - self.guard as usize - RATE / 50);
        }
        let mut done = 0;
        while done < need {
            let level = self.ring.level();
            let want = need - done;
            if self.hole > 0 || level < want.min(240) + 1 {
                // Coming back takes a few milliseconds of both.
                if self.hole > 0 && level >= want + 240 { self.mend(&mut to[done..], &mut done); continue }
                let n = if self.hole == 0 { level.min(want) } else { 0 };
                for i in 0..n { to[done + i] = self.ring.peek(i) }
                self.ring.skip(n);
                self.remember_part(&to[done..done + n]);
                done += n;
                self.invent(&mut to[done..]);
                break;
            }
            let n = if done == 0 { self.fit(to, level) } else { 0 };
            if n > 0 { done += n; continue }
            let n = want.min(level);
            for i in 0..n { to[done + i] = self.ring.peek(i) }
            self.ring.skip(n);
            self.remember_part(&to[done..done + n]);
            done += n;
        }
        self.measure(need);
        let volume = f32::from_bits(self.ring.volume.load(Relaxed));
        for p in to {
            // No step is heard when it changes.
            self.volume += (volume - self.volume) * 0.004;
            let mut v = self.volume;
            if self.fade > 0 { v *= 1.0 - self.fade as f32 / 144.0; self.fade -= 1 }
            p[0] *= v;
            p[1] *= v;
        }
    }

    fn remember_part(&mut self, part: &[Pair]) { if !part.is_empty() { let mut copy = [[0.0f32; 2]; 1600]; let n = part.len().min(1600); copy[..n].copy_from_slice(&part[part.len() - n..]); self.remember(&copy[..n]) } }

    /// Finds the period to go on with.
    fn lose(&mut self) {
        let mut back = [[0f32; 2]; 1600];
        for (i, p) in back.iter_mut().enumerate() { *p = self.past[1599 - i] }
        self.loops = period(&back).0;
    }

    /// Nothing came: the last period goes on, ever fainter.
    fn invent(&mut self, to: &mut [Pair]) {
        if self.hole == 0 {
            self.ring.holes.fetch_add(1, Relaxed);
            self.lose();
            // The network does this: more is kept from now on.
            self.guard = (self.guard + 0.010 * RATE as f32).min(0.100 * RATE as f32);
            self.since = 0;
        }
        for p in to { *p = self.loose(self.hole); self.hole += 1 }
        // Nothing for a third of a second: it starts afresh.
        if self.hole > RATE / 3 { self.started = false; self.hole = 0 }
    }
    fn loose(&self, i: usize) -> Pair {
        let n = self.loops;
        let k = i % n;
        let mut v = self.past[1600 - n + k];
        // Where the period meets itself, both are mixed.
        let soft = 96.min(n / 2);
        if k >= n - soft && 1600 >= 2 * n { v = mix(v, self.past[1600 - 2 * n + k], (k - (n - soft)) as f32 / soft as f32) }
        let g = (1.0 - (i as f32 - 480.0).max(0.0) / 2400.0).max(0.0);
        [v[0] * g, v[1] * g]
    }
    fn mend(&mut self, to: &mut [Pair], done: &mut usize) {
        let n = 240.min(to.len());
        for (i, p) in to[..n].iter_mut().enumerate() { *p = mix(self.loose(self.hole + i), self.ring.peek(i), (i as f32 + 0.5) / n as f32) }
        self.ring.skip(n);
        self.hole = 0;
        self.remember_part(&to[..n]);
        *done += n;
    }

    /// Plays a period twice when too little is left, or skips one when too much
    /// is. Gives back how much it played.
    fn fit(&mut self, to: &mut [Pair], level: usize) -> usize {
        let need = to.len();
        let recent = self.least[self.slot].min(self.least[(self.slot + 15) % 16]);
        let long = *self.least.iter().min().unwrap();
        let few = recent != usize::MAX && (recent as f32) < self.guard * 0.5;
        let many = long != usize::MAX && long as f32 > self.guard + 0.012 * RATE as f32;
        if !(few || many) || self.since < RATE / 10 || level < 1600 { return 0 }
        let mut ahead = [[0f32; 2]; 1600];
        for (i, p) in ahead.iter_mut().enumerate() { *p = self.ring.peek(i) }
        let (n, sure) = period(&ahead);
        if sure < 0.9 && !(few && recent < 96) || n > need || (few && 2 * n > need) || (many && (2 * n > ahead.len() || level < need + n + self.guard as usize)) { return 0 }
        self.since = 0;
        self.least = [usize::MAX; 16];
        let t = |i: usize| (i as f32 + 0.5) / n as f32;
        let played = if many {
            // From here to one period further.
            for i in 0..n { to[i] = mix(ahead[i], ahead[i + n], t(i)) }
            self.ring.skip(2 * n);
            n
        } else {
            // On into the next period, then back to where that one started.
            for i in 0..n { to[i] = ahead[i]; to[n + i] = mix(ahead[n + i], ahead[i], t(i)) }
            self.ring.skip(n);
            2 * n
        };
        self.remember_part(&to[..played]);
        played
    }

    fn measure(&mut self, played: usize) {
        self.since += played;
        self.least[self.slot] = self.least[self.slot].min(self.ring.level());
        if self.left <= played { self.left = RATE / 4; self.slot = (self.slot + 1) % 16; self.least[self.slot] = usize::MAX } else { self.left -= played }
        // A calm network earns its trust back, a millisecond every six seconds.
        self.guard = (self.guard - played as f32 * 0.001 / 6.0).max(0.008 * RATE as f32);
    }
}

extern "C" fn fill(mind: *mut c_void, to: *mut f32, pairs: u32) {
    let (reader, to) = unsafe { (&mut *mind.cast::<Reader>(), std::slice::from_raw_parts_mut(to.cast::<Pair>(), pairs as usize)) };
    // Whatever the size of the turn, the work is done by pieces it can hold.
    for part in to.chunks_mut(1440) { reader.fill(part) }
}

struct Output { mouth: *mut c_void, reader: *mut Reader }
unsafe impl Send for Output {}
impl Drop for Output { fn drop(&mut self) { unsafe { mouth_close(self.mouth); drop(Box::from_raw(self.reader)) } } }

pub struct Sound { ear: *mut c_void, ring: Arc<Ring>, out: Option<Output>, silent: u32, room: Vec<Pair> }
unsafe impl Send for Sound {}
impl Drop for Sound { fn drop(&mut self) { self.out = None; unsafe { ear_close(self.ear) } } }

/// Sets how loud it is, from anywhere.
#[derive(Clone)]
pub struct Volume(Arc<Ring>);
impl Volume {
    /// Loudness is heard on a curve; a slider that isn't bent does all its work
    /// in its first quarter.
    pub fn set(&self, v: f32) { self.0.volume.store(loudness(v).to_bits(), Relaxed) }
    #[cfg(test)]
    pub fn is(&self, v: f32) -> bool { f32::from_bits(self.0.volume.load(Relaxed)) == loudness(v) }
}
/// The same curve as the one it had so far.
fn loudness(v: f32) -> f32 { let v = v.clamp(0.0, 1.0); if v > 0.99 { 1.0 } else { -(1.0 - v).ln() / 100f32.ln() } }

impl Sound {
    pub fn new() -> Self { Self { ear: unsafe { ear_open() }, ring: Arc::new(Ring::new()), out: None, silent: QUIET, room: vec![[0.0; 2]; 2048] } }
    pub fn volume(&self) -> Volume { Volume(self.ring.clone()) }
    pub fn playing(&self) -> bool { self.out.is_some() }
    pub fn stop(&mut self) { self.out = None; self.silent = QUIET }
    pub fn read(&mut self, packet: &[u8]) -> usize {
        if self.ear.is_null() || packet.is_empty() { return 0 }
        let mut data = Vec::with_capacity(packet.len() + 64);
        data.extend_from_slice(packet);
        data.resize(packet.len() + 64, 0);
        unsafe { ear_read(self.ear, data.as_mut_ptr(), packet.len() as c_int, self.room.as_mut_ptr().cast(), 2048) as usize }
    }
    /// One packet. Says whether the output opened or closed with it. `ours` hears whether
    /// there is something in it, and knows whether it is to be played here.
    pub fn push(&mut self, packet: &[u8], ours: impl FnOnce(bool) -> bool) -> bool {
        let n = self.read(packet);
        if n == 0 { return false }
        let heard = self.room[..n].iter().any(|p| p[0].abs() > 0.0002 || p[1].abs() > 0.0002);
        // The iPhone plays it itself.
        if !ours(heard) { self.silent = QUIET; return self.out.take().is_some() }
        // Turned off, the output closes as after a silence.
        let heard = heard && f32::from_bits(self.ring.volume.load(Relaxed)) > 0.0;
        self.silent = if heard { 0 } else { self.silent.saturating_add(1) };
        if self.silent > QUIET { return self.out.take().is_some() }
        let opens = self.out.is_none() && heard;
        if opens {
            let reader = Box::into_raw(Box::new(Reader::new(self.ring.clone())));
            self.ring.read.store(self.ring.written.load(Relaxed), Relaxed);
            let mouth = unsafe { mouth_open(fill, reader.cast()) };
            if mouth.is_null() { unsafe { drop(Box::from_raw(reader)) } return false }
            self.out = Some(Output { mouth, reader });
        }
        if self.out.is_some() { self.ring.push(&self.room[..n]) }
        opens
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays a tone that arrives as `late` says, in milliseconds for each
    /// packet of 10, to an output that asks for `turn` pairs at a time.
    fn play(seconds: usize, turn: usize, late: impl Fn(usize) -> f64) -> (Vec<f32>, u32, Vec<usize>) { hum(220.0, seconds, turn, late) }
    fn hum(hertz: f32, seconds: usize, turn: usize, late: impl Fn(usize) -> f64) -> (Vec<f32>, u32, Vec<usize>) {
        let ring = Arc::new(Ring::new());
        ring.volume.store(1f32.to_bits(), Relaxed);
        let mut r = Reader::new(ring.clone());
        r.volume = 1.0;
        let tone = |i: usize| { let t = i as f32 / RATE as f32; let v = 0.4 * (t * hertz * std::f32::consts::TAU).sin() + 0.2 * (t * 3.0 * hertz * std::f32::consts::TAU).sin(); [v, v] };
        let mut when: Vec<(f64, usize)> = (0..seconds * 100).map(|i| (i as f64 * 0.01 + late(i) / 1e3, i)).collect();
        // In order, as the tunnel gives them.
        for i in 1..when.len() { when[i].0 = when[i].0.max(when[i - 1].0) }
        let (mut out, mut next, mut levels) = (Vec::new(), 0, Vec::new());
        for n in 0..seconds * RATE / turn {
            let now = n as f64 * turn as f64 / RATE as f64;
            while next < when.len() && when[next].0 <= now { let i = when[next].1; ring.push(&(0..480).map(|k| tone(i * 480 + k)).collect::<Vec<_>>()); next += 1 }
            let mut to = vec![[0f32; 2]; turn];
            r.fill(&mut to);
            out.extend(to.iter().map(|p| p[0]));
            levels.push(ring.level());
        }
        (out, ring.holes.load(Relaxed), levels)
    }
    /// The largest step from one sample to the next. The tone's own is 0.036.
    fn roughest(sound: &[f32]) -> f32 { sound.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max) }

    #[test]
    fn a_calm_network_keeps_little() {
        let (out, holes, levels) = play(20, 480, |i| (i * 7 % 5) as f64);
        assert_eq!(holes, 0);
        assert!(roughest(&out) < 0.045, "{}", roughest(&out));
        let end = &levels[levels.len() - 300..];
        let mean = end.iter().sum::<usize>() / end.len();
        assert!(mean < RATE * 30 / 1000, "{mean}");
    }
    #[test]
    fn a_rough_network_is_smoothed() {
        // Every second the packets are held for 60 ms, then all come at once.
        let (out, holes, _) = play(40, 512, |i| if i % 100 < 6 { 60.0 - (i % 100) as f64 * 10.0 } else { (i * 13 % 7) as f64 });
        assert!(holes < 12, "{holes}");
        assert!(roughest(&out) < 0.09, "{}", roughest(&out));
        // Once it knows, there is no hole any more.
        let (_, before, _) = play(20, 512, |i| if i % 100 < 6 { 60.0 - (i % 100) as f64 * 10.0 } else { (i * 13 % 7) as f64 });
        assert!(holes - before <= 2, "{before} then {holes}");
    }
    #[test]
    fn a_long_hole_fades_and_starts_again() {
        let (out, holes, _) = play(6, 480, |i| if (200..260).contains(&i) { 600.0 - (i - 200) as f64 * 10.0 } else { 0.0 });
        assert_eq!(holes, 1);
        assert!(roughest(&out) < 0.09, "{}", roughest(&out));
        assert!(out[RATE * 9 / 4..RATE * 5 / 2].iter().all(|v| v.abs() < 1e-3));
        assert!(out[RATE * 7 / 2..].iter().any(|v| v.abs() > 0.3));
    }
    #[test]
    fn a_burst_is_caught_up() {
        // Held for 300 ms: it isn't silent for good, and doesn't stay late.
        let (out, holes, levels) = play(12, 480, |i| if (300..330).contains(&i) { 300.0 - (i - 300) as f64 * 10.0 } else { 0.0 });
        assert_eq!(holes, 1);
        assert!(roughest(&out) < 0.09, "{}", roughest(&out));
        assert!(*levels.last().unwrap() < RATE * 60 / 1000, "{}", levels.last().unwrap());
    }
    #[test]
    fn turns_of_any_size() {
        for turn in [128, 256, 1024, 1440] { let (out, _, _) = play(10, turn, |i| (i * 11 % 9) as f64); assert!(roughest(&out) < 0.09, "{turn}: {}", roughest(&out)); }
        // A period longer than half of what is looked at, when too much is left.
        for (turn, hertz) in [(1024, 45.0), (1440, 45.0), (1440, 50.0), (1024, 58.0)] {
            let (out, _, levels) = hum(hertz, 30, turn, |i| if i < 500 && i % 100 < 6 { 60.0 - (i % 100) as f64 * 10.0 } else { 0.0 });
            assert!(roughest(&out) < 0.09, "{turn}, {hertz}: {}", roughest(&out));
            println!("{turn}, {hertz}: {} ms are left", levels.last().unwrap() * 1000 / RATE);
        }
    }
    #[test]
    fn reads_the_iphones_packets() {
        let data = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/tone.eld")).unwrap();
        let mut s = Sound::new();
        let (mut at, mut most, mut count) = (0, 0f32, 0);
        while at + 2 <= data.len() { let n = u16::from_be_bytes([data[at], data[at + 1]]) as usize; at += 2; let got = s.read(&data[at..(at + n).min(data.len())]); count += got; most = s.room[..got].iter().fold(most, |m, p| m.max(p[0].abs())); at += n }
        assert!(count > 4000, "{count}");
        assert!(most > 0.05 && most < 1.0, "{most}");
    }
    #[test]
    fn turned_off_it_isnt_played() {
        let data = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/tone.eld")).unwrap();
        let mut s = Sound::new();
        s.volume().set(0.0);
        let (mut at, mut any) = (0, false);
        while at + 2 <= data.len() { let n = u16::from_be_bytes([data[at], data[at + 1]]) as usize; at += 2; assert!(!s.push(&data[at..(at + n).min(data.len())], |heard| { any |= heard; true }) && !s.playing()); at += n }
        // Whose it is stays known.
        assert!(any && s.ring.level() == 0);
        s.volume().set(1.0);
        assert!(!s.push(&data[2..2 + u16::from_be_bytes([data[0], data[1]]) as usize], |_| false) && !s.playing() && s.ring.level() == 0, "nor the iPhone's own");
    }
    #[test]
    fn the_volume_is_bent() { assert!(loudness(0.0) == 0.0 && loudness(1.0) == 1.0 && loudness(0.5) < 0.2 && loudness(0.5) > 0.1) }
}
