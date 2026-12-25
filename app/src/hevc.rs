//! What a picture says before it is decoded.
//!
//! The iPhone sends sixty pictures a second even when nothing moves. They are
//! then the same to the last byte, but for their number. Built on the same
//! pictures, the same bytes give the same picture again: once that was seen a
//! few times, the following ones never reach the decoder. The next one to
//! differ then has to be told that these never existed, which takes a few bits
//! of its header.
//!
//! The iPhone also asks to keep its last eleven pictures, should some get lost
//! on the way. In the tunnel none ever does, and it only builds on the last
//! two: the others are let go.

use crate::coded::Number;

/// Reads bits, most significant first, from data without its escape bytes.
struct Bits<'a> { data: &'a [u8], at: usize }
impl Bits<'_> {
    fn bit(&mut self) -> Option<u32> { let b = *self.data.get(self.at / 8)? >> (7 - self.at % 8) & 1; self.at += 1; Some(b as u32) }
    fn flag(&mut self) -> Option<bool> { self.bit().map(|b| b == 1) }
    fn take(&mut self, n: u32) -> Option<u32> { (0..n).try_fold(0, |v, _| Some(v << 1 | self.bit()?)) }
    fn skip(&mut self, n: usize) -> Option<()> { self.at += n; (self.at <= self.data.len() * 8).then_some(()) }
    /// A number written with as many zeros first as it has digits.
    fn ue(&mut self) -> Option<u32> { let mut zeros = 0; while self.bit()? == 0 { zeros += 1; if zeros > 31 { return None } } Some((1u32 << zeros) - 1 + self.take(zeros)?) }
}

/// The start of the data, without the bytes that keep it from looking like a
/// start mark.
fn plain(data: &[u8], most: usize) -> Vec<u8> {
    let (mut out, mut zeros) = (Vec::with_capacity(data.len().min(most)), 0);
    for &b in data {
        if out.len() >= most { break }
        if zeros >= 2 && b == 3 { zeros = 0; continue }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        out.push(b);
    }
    out
}

#[derive(Clone, Default, Debug)]
struct Sequence { poc_bits: u32, sao: bool, sets: Vec<Vec<(i32, bool)>>, motion: bool }
#[derive(Clone, Default, Debug)]
struct Rules { sequence: u32, output: bool, extra: u32, refs: u32 }

impl Sequence {
    /// Its number, when its pictures are of a kind that can be shown.
    fn opens(b: &mut Bits) -> Option<u32> {
        b.take(4)?;
        let layers = b.take(3)?;
        b.bit()?;
        if layers != 0 { return None }
        b.skip(96)?;
        let id = b.ue()?;
        // The colours have half the detail of the light, or all of it.
        match b.ue()? { 1 => {} 3 if !b.flag()? => {} _ => return None }
        b.ue()?; b.ue()?;
        if b.flag()? { for _ in 0..4 { b.ue()?; } }
        (b.ue()? == 0 && b.ue()? == 0).then_some(id) // eight bits
    }
    fn read(nal: &[u8]) -> Option<(u32, Self)> {
        let data = plain(&nal[2..], 1024);
        let mut b = Bits { data: &data, at: 0 };
        let id = Self::opens(&mut b)?;
        let mut s = Self { poc_bits: b.ue()? + 4, ..Default::default() };
        b.bit()?;
        for _ in 0..9 { b.ue()?; }
        if b.flag()? { return None } // scaling lists
        b.bit()?;
        s.sao = b.flag()?;
        if b.flag()? { return None } // raw samples
        let count = b.ue()?;
        if count > 64 || s.poc_bits > 16 { return None }
        for i in 0..count {
            // A set may be told by what it changes in another: never seen here.
            if i > 0 && b.flag()? { return None }
            let set = Self::set(&mut b)?;
            s.sets.push(set);
        }
        if b.flag()? { return None } // pictures kept for long
        s.motion = b.flag()?;
        Some((id, s))
    }
    fn set(b: &mut Bits) -> Option<Vec<(i32, bool)>> {
        let (before, after) = (b.ue()?, b.ue()?);
        if after != 0 || before > 16 { return None }
        let mut at = 0;
        (0..before).map(|_| { at -= b.ue()? as i32 + 1; Some((at, b.flag()?)) }).collect()
    }
}

impl Rules {
    fn read(nal: &[u8]) -> Option<(u32, Self)> {
        let data = plain(&nal[2..], 1024);
        let mut b = Bits { data: &data, at: 0 };
        let id = b.ue()?;
        let sequence = b.ue()?;
        b.bit()?;
        let (output, extra) = (b.flag()?, b.take(3)?);
        b.take(2)?;
        Some((id, Self { sequence, output, extra, refs: b.ue()? + 1 }))
    }
}

/// The start of a picture that builds on others: its number, the pictures it
/// keeps, how many of them it builds on. The set is one of the sequence's, told
/// by its place, or one of its own, told in full.
struct Header { poc: u32, poc_at: usize, set: Vec<(i32, bool)>, set_at: usize, set_bits: u32, own: bool, refs: u32 }

fn header(nal: &[u8], sequence: &Sequence, rules: &Rules) -> Option<Header> {
    let data = plain(&nal[2..], 64);
    let mut b = Bits { data: &data, at: 0 };
    if !b.flag()? { return None } // one part per picture
    b.ue()?;
    b.skip(rules.extra as usize)?;
    if b.ue()? != 1 { return None } // built on earlier pictures only
    if rules.output { b.bit()?; }
    let poc_at = b.at;
    let poc = b.take(sequence.poc_bits)?;
    let own = !b.flag()?;
    let set_at = b.at;
    let set = if own {
        if !sequence.sets.is_empty() && b.flag()? { return None }
        Sequence::set(&mut b)?
    } else {
        let bits = u32::BITS - (sequence.sets.len() as u32).saturating_sub(1).leading_zeros();
        sequence.sets.get(b.take(bits)? as usize)?.clone()
    };
    let set_bits = (b.at - set_at) as u32;
    if sequence.motion { b.bit()?; }
    if sequence.sao { b.take(2)?; }
    let refs = if b.flag()? { b.ue()? + 1 } else { rules.refs };
    Some(Header { poc, poc_at, set, set_at, set_bits, own, refs })
}

/// Where each part of a picture starts and ends, without its start marks.
pub fn parts(data: &[u8]) -> Vec<(usize, usize)> {
    let (mut found, mut i) = (Vec::<(usize, usize)>::new(), 0);
    while i + 3 <= data.len() {
        if data[i + 2] > 1 { i += 3; continue }
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            if let Some(last) = found.last_mut() { last.1 = if i > last.0 && data[i - 1] == 0 { i - 1 } else { i } }
            found.push((i + 3, data.len()));
            i += 3;
            // A coded picture has no start mark inside: nothing to look for.
            if i < data.len() && data[i] >> 1 & 63 < 32 { break }
        } else { i += 1 }
    }
    found
}

/// Whether a picture needs no other.
pub fn whole(data: &[u8]) -> bool { parts(data).iter().any(|p| data.get(p.0).is_some_and(|b| (16..=23).contains(&(b >> 1 & 63)))) }

/// Whether what begins with this picture can be shown here. Nothing when it doesn't
/// tell yet.
pub fn readable(data: &[u8]) -> Option<bool> {
    let nal = parts(data).into_iter().map(|p| &data[p.0..p.1]).find(|n| n.len() > 2 && n[0] >> 1 & 63 == 33)?;
    Some(Sequence::opens(&mut Bits { data: &plain(&nal[2..], 1024), at: 0 }).is_some())
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Next {
    /// To be decoded.
    Decode,
    /// The one before, again. It is decoded all the same, until it is sure that
    /// nothing changes.
    Again,
    /// The picture on show is this one already.
    Same,
}

/// How many times in a row the same bytes have to give the same picture. Two
/// make the pictures it builds on equal; the rest is for how things moved, which
/// a picture hands on to the next.
const SURE: u32 = 3;
/// Pictures where nothing moves are shorter than this.
const SMALL: usize = 4096;

/// Follows the pictures, and prepares each for the decoder.
#[derive(Default)]
pub struct Stream {
    sequence: Option<(u32, Sequence)>, rules: Option<(u32, Rules)>,
    /// The last picture but for its number, how often it changed nothing, and
    /// how many were let go since the last whole one.
    before: Vec<u8>, still: u32, dropped: u32,
    /// Where the last one that was let go had its number.
    pub number: Number,
    /// A picture builds on one that was let go: only a whole one helps.
    pub lost: bool,
}

impl Stream {
    /// Looks at one whole picture, and changes its header where needed.
    pub fn look(&mut self, data: &mut [u8]) -> Next {
        let mut next = Next::Decode;
        for (from, to) in parts(data) {
            if to < from + 3 { continue }
            let nal = &data[from..to];
            match nal[0] >> 1 & 63 {
                33 => self.sequence = Sequence::read(nal),
                34 => self.rules = Rules::read(nal),
                16..=23 => (self.dropped, self.lost) = (0, false),
                0..=9 => {
                    next = self.follow(&mut data[..to], from).unwrap_or_else(|| { if self.dropped > 0 { self.lost = true } Next::Decode });
                    if next == Next::Same { self.number.0 += from as u32 }
                }
                _ => {}
            }
        }
        if next == Next::Decode { self.still = 0 }
        next
    }

    /// Some that would have been let go were never looked at.
    pub fn again(&mut self, count: u32) { self.dropped += count }

    fn follow(&mut self, data: &mut [u8], from: usize) -> Option<Next> {
        let last = std::mem::take(&mut self.before);
        let ((id, sequence), (_, rules)) = (self.sequence.as_ref()?, self.rules.as_ref()?);
        if rules.sequence != *id { return None }
        let mut h = header(&data[from..], sequence, rules)?;
        // It builds on the last two only, as far back as the pictures kept.
        if h.refs > 2 || h.set.iter().any(|r| r.1 && r.0 < -2) { return None }
        self.number = ((2 + h.poc_at / 8) as u32, (((1u64 << sequence.poc_bits) - 1) << (32 - h.poc_at as u32 % 8 - sequence.poc_bits)) as u32);
        // A long set gets shorter by whole bytes: what comes before it moves up,
        // and what comes after stays where it is. One that tells anything but the
        // last two is left alone.
        let (long, mut less) = (h.set_bits, 0);
        while h.own && h.set_bits > 36 { h.set_bits -= 8; less += 1 }
        if Self::two(&h, sequence, 0).is_none() { (h.set_bits, less) = (long, 0) }
        data.copy_within(from - 3..from + 3 + h.set_at / 8, from - 3 + less);
        data[from - 3..][..less].fill(0);
        let nal = &mut data[from + less..];
        // Neither its number nor those it only keeps say what it looks like.
        Self::write(nal, h.poc_at, sequence.poc_bits, 0);
        if let Some(two) = Self::two(&h, sequence, 0) { Self::write(nal, h.set_at, h.set_bits, two) }
        let again = last == nal;
        self.before = if again { last } else if nal.len() < SMALL { nal.to_vec() } else { Vec::new() };
        if again && self.still >= SURE { self.dropped += 1; return Some(Next::Same) }
        let number = h.poc.wrapping_sub(self.dropped) & ((1 << sequence.poc_bits) - 1);
        Self::write(nal, h.poc_at, sequence.poc_bits, number as u64);
        if let Some(two) = Self::two(&h, sequence, number) { Self::write(nal, h.set_at, h.set_bits, two) }
        Some(if again { Next::Again } else { Next::Decode })
    }

    /// The set of the last two pictures, in as many bits as the one it replaces.
    fn two(h: &Header, sequence: &Sequence, number: u32) -> Option<u64> {
        let [(-1, one), (-2, two), _, ..] = h.set[..] else { return None };
        if !h.own { return sequence.sets.iter().position(|s| s[..] == [(-1, one), (-2, two)]).map(|i| i as u64) }
        // Two are told in fewer bits: a third one, which never was, takes the
        // rest. It has to be the same for a while, and to leave no long line of
        // zeros.
        let start = 0b00100_1_1_0_1_0 | (one as u64) << 2 | two as u64;
        let zeros = h.set_bits.checked_sub(10 + !sequence.sets.is_empty() as u32 + 2)? / 2;
        if !(1..12).contains(&zeros) { return None }
        let half = 1 << (zeros - 1);
        Some(start << (zeros * 2 + 2) | 1 << (zeros + 1) | ((half | number & (half - 1)) as u64) << 1)
    }

    /// After the same picture was decoded again: whether nothing changed indeed.
    pub fn checked(&mut self, equal: bool) { self.still = if equal { self.still + 1 } else { 0 } }

    /// The lowest bits of a number, in its place. They lie in the first bytes,
    /// which never hold two zeros in a row.
    fn write(nal: &mut [u8], at: usize, bits: u32, value: u64) {
        for i in 0..bits as usize {
            let (byte, mask) = (2 + (at + i) / 8, 0x80 >> ((at + i) % 8));
            if value >> (bits as usize - 1 - i) & 1 == 1 { nal[byte] |= mask } else { nal[byte] &= !mask }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A film cut into its pictures: things move, then stay still, twice.
    pub fn film() -> Vec<Vec<u8>> { cut(include_bytes!("../tests/calm.h265")) }
    pub fn cut(data: &[u8]) -> Vec<Vec<u8>> {
        let mut starts: Vec<usize> = (0..data.len() - 3).filter(|&i| data[i..i + 3] == [0, 0, 1]).collect();
        starts.push(data.len());
        let (mut pictures, mut now) = (Vec::new(), Vec::new());
        for w in starts.windows(2) {
            now.push(0);
            now.extend(&data[w[0]..w[1]]);
            if data[w[0] + 3] >> 1 & 63 < 32 { pictures.push(std::mem::take(&mut now)) }
        }
        pictures
    }

    /// The same, as the iPhone tells it when it hears nothing of us: each
    /// picture keeps some from long ago, always the same ones, and so further
    /// back in each. With a `gap`, it does without the last but one.
    pub fn far(film: Vec<Vec<u8>>, gap: bool) -> Vec<Vec<u8>> {
        let mut s = Stream::default();
        let digits = |v: u32| { let n = u32::BITS - (v + 1).leading_zeros(); format!("{:0>1$b}", v + 1, (2 * n - 1) as usize) };
        film.into_iter().enumerate().map(|(i, mut p)| {
            s.look(&mut p.clone());
            let at = parts(&p).last().unwrap().0 + 2;
            let Some(h) = header(&p[at - 2..], &s.sequence.as_ref().unwrap().1, &s.rules.as_ref().unwrap().1).filter(|h| h.own && h.set.len() == 2) else { return p };
            let end = h.set_at + h.set_bits as usize;
            let bits: String = (0..end.next_multiple_of(8)).map(|b| (b'0' + (p[at + b / 8] >> (7 - b % 8) & 1)) as char).collect();
            let kept: String = [63 + i as u32 % 60, if gap { 1 } else { 3 }, 4, 5, 6, 3, 4, 5, 40].iter().map(|&k| digits(k) + "0").collect();
            let new = bits[..h.set_at].to_owned() + &digits(11) + "1" + "11" + if gap { "0100" } else { "11" } + &kept + &bits[end..];
            assert_eq!(new.len() % 8, 0);
            p.splice(at..at + bits.len() / 8, (0..new.len()).step_by(8).map(|b| u8::from_str_radix(&new[b..b + 8], 2).unwrap()));
            p
        }).collect()
    }

    #[test]
    fn a_whole_picture_is_known() {
        let film = film();
        assert!(whole(&film[0]) && !whole(&film[1]) && !whole(&[]) && !whole(&[0, 0, 1]));
        assert_eq!(parts(&film[0]).len(), 4); // three headers, and the picture
        assert_eq!((readable(&film[0]), readable(&film[1]), readable(&[])), (Some(true), None, None));
    }

    #[test]
    fn still_pictures_are_let_go() {
        let mut s = Stream::default();
        let mut let_go = Vec::new();
        for (i, mut p) in film().into_iter().enumerate() {
            match s.look(&mut p) { Next::Same => let_go.push(i), Next::Again => s.checked(true), Next::Decode => {} }
        }
        assert!(let_go.len() > 14, "{let_go:?}");
        // Never one of those where things move, nor a whole one.
        assert!(let_go.iter().all(|i| (12..31).contains(i) || (42..54).contains(i)), "{let_go:?}");
        assert!(!s.lost);
    }

    #[test]
    fn only_the_last_two_are_kept() {
        let sequence = Sequence { sets: vec![vec![(-1, true)], vec![(-1, true), (-2, true)]], ..Default::default() };
        // As the iPhone tells them: the last ten, and the whole one before.
        let set: Vec<_> = (1..=10).map(|i| (-i, i < 3)).chain([(-13, false)]).collect();
        let mut far = std::collections::HashSet::new();
        for number in 520..=530 {
            let h = Header { poc: number, poc_at: 0, set: set.clone(), set_at: 0, set_bits: 33, own: true, refs: 2 };
            let bits = Stream::two(&h, &sequence, number).unwrap() << 31;
            let bytes = bits.to_be_bytes();
            let mut b = Bits { data: &bytes, at: 1 };
            let new = Sequence::set(&mut b).unwrap();
            assert_eq!((b.at, new.len(), &new[..2], new[2].1), (33, 3, &set[..2], false));
            far.insert(number as i32 + new[2].0);
        }
        assert_eq!(far.len(), 1);
        let told = Header { poc: 0, poc_at: 0, set, set_at: 0, set_bits: 4, own: false, refs: 2 };
        assert_eq!(Stream::two(&told, &sequence, 0), Some(1));
    }

    #[test]
    fn anything_can_be_read() {
        let mut dice = crate::bench::dice(7);
        let film = film();
        for n in 0..20_000 {
            let mut s = Stream::default();
            let mut head = film[0].clone();
            // The headers it goes by, damaged now and then.
            if n % 2 == 0 { for _ in 0..1 + dice() % 4 { let i = dice() % 90; head[i] = dice() as u8 } }
            s.look(&mut head);
            let mut p = film[1 + dice() % (film.len() - 1)].clone();
            for _ in 0..dice() % 6 { let i = dice() % p.len(); p[i] = dice() as u8 }
            p.truncate(dice() % (p.len() + 40));
            s.look(&mut p);
        }
    }
}
