//! The way from the network to the decoder. The iPhone sends its picture sixty
//! times a second, also when nothing moves: the decoder isn't woken for those.
use std::{sync::{Arc, atomic::{AtomicU64, Ordering::{Acquire, Relaxed, Release}}, mpsc::{Receiver, Sender, channel}}, time::Instant};

/// When a picture was taken, by the iPhone's own clock, which counts 24 in a
/// millisecond; and when it came.
#[derive(Clone, Copy, Debug)]
pub struct Times { pub stamp: u32, pub came: Instant }

/// A picture as it came; how many more times the last one came; or that those that follow
/// have nothing to do with it.
pub enum Coded { Picture(Vec<u8>, Times), Again(u32), Anew }

/// How many pictures were sent; which one the decoder let go last, because it
/// said what the one before did; where the number was in that one; and which was the
/// last that nothing could be made of.
#[derive(Default)]
struct Both { sent: AtomicU64, calm: AtomicU64, number: AtomicU64, failed: AtomicU64 }

/// Where a picture has its number: the first of four bytes, and which of their
/// bits.
pub type Number = (u32, u32);

#[derive(Clone)]
pub struct Pictures { to: Sender<Coded>, both: Arc<Both>, last: Vec<u8>, again: u32 }
pub struct Coming { from: Receiver<Coded>, both: Arc<Both>, seen: u64 }

pub fn way() -> (Pictures, Coming) {
    let ((to, from), both) = (channel(), Arc::<Both>::default());
    (Pictures { to, both: both.clone(), last: Vec::new(), again: 0 }, Coming { from, both, seen: 0 })
}

/// The same but for their number.
fn same(a: &[u8], b: &[u8], number: Number) -> bool {
    let at = number.0 as usize;
    let word = |d: &[u8]| u32::from_be_bytes(d[at..at + 4].try_into().unwrap()) & !number.1;
    a.len() == b.len() && a.len() >= at + 4 && a[..at] == b[..at] && word(a) == word(b) && a[at + 4..] == b[at + 4..]
}

impl Pictures {
    pub fn sent(&self) -> u64 { self.both.sent.load(Relaxed) }
    /// Another session begins. Its first picture has to be shown, even if it is the very one
    /// the last session ended with.
    pub fn anew(&self) { let _ = self.to.send(Coded::Anew); }
    /// Nothing could be made of one that came after the first so many.
    pub fn failed(&self, after: u64) -> bool { self.both.failed.load(Relaxed) > after }
    /// False when nobody takes them any more.
    pub fn send(&mut self, picture: Vec<u8>, stamp: u32) -> bool {
        if self.both.calm.load(Acquire) == self.both.sent.load(Relaxed) && { let n = self.both.number.load(Relaxed); same(&self.last, &picture, ((n >> 32) as u32, n as u32)) } { self.again += 1; return true }
        let again = std::mem::take(&mut self.again);
        if again > 0 && self.to.send(Coded::Again(again)).is_err() { return false }
        self.last.clear();
        if picture.len() < 4096 { self.last.extend_from_slice(&picture) }
        self.both.sent.fetch_add(1, Relaxed);
        self.to.send(Coded::Picture(picture, Times { stamp, came: Instant::now() })).is_ok()
    }
}

impl Coming {
    /// Nothing could be made of the last one.
    pub fn failed(&self) { self.both.failed.store(self.seen, Relaxed) }
    pub fn next(&mut self) -> Option<Coded> { let c = self.from.recv().ok()?; self.seen += matches!(c, Coded::Picture(..)) as u64; Some(c) }
    #[cfg(test)]
    pub fn already(&mut self) -> Option<Coded> { let c = self.from.try_recv().ok()?; self.seen += matches!(c, Coded::Picture(..)) as u64; Some(c) }
    /// The last one said nothing new, and the same one never will.
    pub fn calm(&self, number: Number) { self.both.number.store((number.0 as u64) << 32 | number.1 as u64, Relaxed); self.both.calm.store(self.seen, Release) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_that_comes_again_wakes_nobody() {
        let (mut to, mut from) = way();
        // The number is in eleven bits, the last of a byte and what follows.
        let number = (6, 0x01FF_C000);
        let picture = |n: u32, what: u8| [&[0, 0, 0, 1, 2, 1][..], &(0xA400_3400 | n << 14).to_be_bytes(), &[what; 40]].concat();
        let next = |from: &mut Coming| from.already().map(|c| match c { Coded::Picture(p, _) => (p[10] as u32, false), Coded::Again(n) => (n, true), Coded::Anew => unreachable!() });
        for n in 0..5 { assert!(to.send(picture(n, 7), 400 * n)); }
        // It has to say so of the last one sent, not of an earlier one.
        assert_eq!(next(&mut from), Some((7, false)));
        from.calm(number);
        assert!(to.send(picture(5, 7), 2000));
        for _ in 0..5 { assert_eq!(next(&mut from), Some((7, false))) }
        from.calm(number);
        for n in 6..100 { assert!(to.send(picture(n, 7), 400 * n)); }
        assert_eq!(next(&mut from), None);
        // Another one: first how many were left out, then itself.
        assert!(to.send(picture(100, 8), 40_000) && to.send(picture(101, 8), 40_400));
        assert_eq!([next(&mut from), next(&mut from), next(&mut from), next(&mut from)], [Some((94, true)), Some((8, false)), Some((8, false)), None]);
        // Shorter, of another kind, or different right beside the number.
        let one = picture(1, 7);
        assert!(same(&one, &picture(2000, 7), number) && !same(&one, &one[..49], number) && !same(&[], &[], number));
        for i in 0..one.len() * 8 { let mut other = picture(3, 7); other[i / 8] ^= 0x80 >> (i % 8); assert_eq!(same(&one, &other, number), (55..66).contains(&i), "{i}") }
        drop(from);
        assert!(!to.send(picture(102, 9), 40_800));
    }
}
