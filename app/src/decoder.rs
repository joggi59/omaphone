//! Pictures as the graphics chip takes them, and what changed in each.
use std::ffi::{c_int, c_void};

use crate::{coded::Number, hevc::{Next, Stream}};

#[allow(improper_ctypes)]
unsafe extern "C" {
    fn decoder_open() -> *mut c_void;
    fn decoder_close(d: *mut c_void);
    fn decoder_push(d: *mut c_void, data: *mut u8, size: c_int) -> c_int;
    fn decoder_keep(d: *mut c_void) -> *mut c_void;
    fn decoder_free(f: *mut c_void);
    fn decoder_look(f: *const c_void, planes: *mut *const u8, strides: *mut c_int, w: *mut c_int, h: *mut c_int, full: *mut c_int, matrix: *mut c_int, half: *mut c_int) -> c_int;
}

/// One decoded picture. Its memory goes back to the decoder with it. Its colours
/// may have `half` the detail of its light.
pub struct Picture { frame: *mut c_void, pub planes: [*const u8; 3], pub strides: [i32; 3], pub width: i32, pub height: i32, pub full: bool, pub matrix: i32, pub half: bool }
unsafe impl Send for Picture {}
unsafe impl Sync for Picture {}
impl Drop for Picture { fn drop(&mut self) { unsafe { decoder_free(self.frame) } } }

impl Picture {
    /// Its first plane is its light, the others its colours.
    pub fn size(&self, plane: usize) -> (i32, i32) { if plane > 0 && self.half { ((self.width + 1) / 2, (self.height + 1) / 2) } else { (self.width, self.height) } }
    pub fn line(&self, plane: usize, y: i32) -> &[u8] {
        let w = self.size(plane).0;
        unsafe { std::slice::from_raw_parts(self.planes[plane].offset(y as isize * self.strides[plane] as isize), w as usize) }
    }
}

/// The side of the squares that are compared.
const SIDE: i32 = 64;

/// Which of its squares, N points wide each, differ in this line: only those that are `asked`.
fn squares<const N: usize>(one: &[u8], two: &[u8], mut asked: u64) -> u64 {
    let ((a, rest), (b, last)) = (one.as_chunks::<N>(), two.as_chunks::<N>());
    let mut found = 0;
    while asked != 0 {
        let i = asked.trailing_zeros() as usize;
        asked &= asked - 1;
        if match a.get(i).zip(b.get(i)) { Some((p, q)) => p.iter().zip(q).fold(0, |d, (p, q)| d | p ^ q) != 0, None => rest != last } { found |= 1 << i }
    }
    found
}

/// Which parts differ, as x, y, width and height: a few boxes at most.
pub fn changes(a: &Picture, b: &Picture) -> Vec<[i32; 4]> {
    if (a.width, a.height, a.half) != (b.width, b.height, b.half) { return vec![[0, 0, b.width, b.height]] }
    let columns = (b.width + SIDE - 1) / SIDE;
    let all = (1u64 << columns) - 1;
    let mut boxes: Vec<[i32; 4]> = Vec::new();
    let mut open = false;
    for row in 0..(b.height + SIDE - 1) / SIDE {
        let mut found = 0u64;
        'planes: for plane in 0..3 {
            let part = if plane > 0 && b.half { SIDE / 2 } else { SIDE };
            for y in row * part..((row + 1) * part).min(b.size(plane).1) {
                let (one, two, asked) = (a.line(plane, y), b.line(plane, y), all & !found);
                if found == 0 && one == two { continue }
                found |= if part == SIDE { squares::<64>(one, two, asked) } else { squares::<32>(one, two, asked) };
                if found == all { break 'planes }
            }
        }
        if found == 0 { open = false; continue }
        let (left, right) = (found.trailing_zeros() as i32 * SIDE, ((64 - found.leading_zeros()) as i32 * SIDE).min(b.width));
        let (top, bottom) = (row * SIDE, ((row + 1) * SIDE).min(b.height));
        match boxes.last_mut() {
            Some(l) if open => { let (x, r) = (l[0].min(left), (l[0] + l[2]).max(right)); *l = [x, l[1], r - x, bottom - l[1]] }
            _ => boxes.push([left, top, right - left, bottom - top]),
        }
        open = true;
    }
    // Many small ones cost more than what lies between them.
    while boxes.len() > 6 {
        let i = (1..boxes.len()).min_by_key(|&i| boxes[i][1] - boxes[i - 1][1] - boxes[i - 1][3]).unwrap();
        let (a, b) = (boxes[i - 1], boxes.remove(i));
        let (x, r) = (a[0].min(b[0]), (a[0] + a[2]).max(b[0] + b[2]));
        boxes[i - 1] = [x, a[1], r - x, b[1] + b[3] - a[1]];
    }
    boxes
}

/// What changed in the pictures that nobody saw. The chip never gets those: the next
/// one that is seen has all of it too.
#[derive(Default)]
pub struct Unseen(Vec<[i32; 4]>);
impl Unseen {
    /// All that has to be taken from this picture. `None` when it isn't seen either.
    pub fn with(&mut self, p: &Picture, mut changed: Vec<[i32; 4]>, shows: bool) -> Option<Vec<[i32; 4]>> {
        changed.append(&mut self.0);
        // Of another size or kind than the one before, it is taken as a whole.
        let whole = [0, 0, p.width, p.height];
        if changed.contains(&whole) { changed = vec![whole] } else { changed.sort_unstable(); changed.dedup() }
        if shows { return Some(changed) }
        self.0 = changed;
        None
    }
}

pub enum Out {
    /// Nothing can be made of it. A whole picture has to be asked for.
    Lost,
    /// The picture on show is the right one.
    Same,
    New(std::sync::Arc<Picture>, Vec<[i32; 4]>),
}

/// Above this size the whole picture moves: comparing would find nothing. Nor does it when
/// nearly all of the last one moved, as when a page scrolls: so many of them aren't compared
/// then, unless they get small.
const BUSY: usize = 48 * 1024;
const ALL: u32 = 7;
const SMALL: usize = 3 * 1024;

pub struct Decoder {
    inner: *mut c_void, stream: Stream, last: Option<std::sync::Arc<Picture>>, pub trust: bool,
    /// So many more aren't compared.
    moves: u32,
    /// The last one didn't have to be decoded, nor will the same one again but
    /// for its number, which was there.
    pub calm: Option<Number>,
}
unsafe impl Send for Decoder {}
impl Drop for Decoder { fn drop(&mut self) { unsafe { decoder_close(self.inner) } } }

impl Decoder {
    pub fn new() -> Option<Self> {
        let inner = unsafe { decoder_open() };
        (!inner.is_null()).then(|| Self { inner, stream: Stream::default(), last: None, trust: true, moves: 0, calm: None })
    }

    /// What comes now has nothing to do with what came before.
    pub fn anew(&mut self) { (self.stream, self.last, self.moves, self.calm) = (Stream::default(), None, 0, None) }
    /// So many more of the last one were left out.
    pub fn again(&mut self, count: u32) { self.stream.again(count) }

    /// One whole picture as it came from the iPhone.
    pub fn push(&mut self, mut data: Vec<u8>) -> Out {
        let next = if self.trust { self.stream.look(&mut data) } else { Next::Decode };
        self.calm = (next == Next::Same).then_some(self.stream.number);
        if next == Next::Same { return Out::Same }
        let size = data.len();
        data.resize(size + 64, 0); // the decoder reads a little further
        if unsafe { decoder_push(self.inner, data.as_mut_ptr(), size as c_int) } < 1 || self.stream.lost { return Out::Lost }
        let mut p = Picture { frame: unsafe { decoder_keep(self.inner) }, planes: [std::ptr::null(); 3], strides: [0; 3], width: 0, height: 0, full: false, matrix: 0, half: false };
        if p.frame.is_null() { return Out::Lost }
        let (mut full, mut matrix, mut half) = (0, 0, 0);
        if unsafe { decoder_look(p.frame, p.planes.as_mut_ptr(), p.strides.as_mut_ptr(), &mut p.width, &mut p.height, &mut full, &mut matrix, &mut half) } == 0 { return Out::Lost }
        (p.full, p.matrix, p.half) = (full != 0, matrix, half != 0);
        let p = std::sync::Arc::new(p);
        let whole = [0, 0, p.width, p.height];
        let changed = match &self.last {
            Some(l) if size < BUSY && (self.moves == 0 || size < SMALL || next == Next::Again) => {
                let c = changes(l, &p);
                self.moves = if c.iter().map(|b| b[2] * b[3]).sum::<i32>() >= p.width * p.height / 8 * 7 { ALL } else { 0 };
                c
            }
            _ => { self.moves = self.moves.saturating_sub(1); vec![whole] }
        };
        if next == Next::Again { self.stream.checked(changed.is_empty()) }
        self.last = Some(p.clone());
        if changed.is_empty() { Out::Same } else { Out::New(p, changed) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bench::dice, coded::{Coded, way}, hevc::tests::{far, film}};

    fn same(a: &Picture, b: &Picture) -> bool { (0..3).all(|p| (0..a.size(p).1).all(|y| a.line(p, y) == b.line(p, y))) }
    /// All of it decoded, nothing looked at before.
    fn plainly(film: &[Vec<u8>]) -> Vec<std::sync::Arc<Picture>> {
        let mut d = Decoder::new().unwrap();
        d.trust = false;
        film.iter().map(|p| { d.push(p.clone()); d.last.clone().unwrap() }).collect()
    }

    /// The iPhone is found again as it was: its picture has to come all the same.
    #[test]
    fn the_same_one_in_another_session() {
        let (first, mut d) = (&film()[0], Decoder::new().unwrap());
        assert!(matches!(d.push(first.clone()), Out::New(..)));
        assert!(matches!(d.push(first.clone()), Out::Same));
        d.anew();
        assert!(matches!(d.push(first.clone()), Out::New(p, changed) if changed == [[0, 0, p.width, p.height]]));
    }

    #[test]
    fn what_shows_is_always_the_latest() {
        let (right, odd) = (plainly(&film()), far(film(), true));
        let other = plainly(&odd);
        for (film, right) in [(film(), &right), (far(film(), false), &right), (odd, &other)] {
            let (mut d, mut decoded, mut calm) = (Decoder::new().unwrap(), 0, 0);
            for (i, p) in film.iter().enumerate() {
                match d.push(p.clone()) {
                    Out::New(p, changed) => { decoded += 1; assert!(!changed.is_empty() && same(&p, &right[i]), "picture {i}") }
                    Out::Same => assert!(same(d.last.as_ref().unwrap(), &right[i]), "picture {i}"),
                    Out::Lost => panic!("picture {i} got lost"),
                }
                calm += d.calm.is_some() as u32;
            }
            assert!(std::ptr::eq(right, &other) || decoded < 40 && calm > 14, "{decoded} of {}, {calm} let go", film.len());
        }
    }

    /// FILM=<what an iPhone sent, each picture after its length>
    #[test]
    #[ignore]
    fn a_recording_shows_the_same() {
        let data = std::fs::read(std::env::var("FILM").unwrap()).unwrap();
        let (mut at, mut film) = (0, Vec::new());
        while at + 4 < data.len() { let n = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize; film.push(data[at + 4..data.len().min(at + 4 + n)].to_vec()); at += 4 + n }
        let (mut plain, mut d) = (Decoder::new().unwrap(), Decoder::new().unwrap());
        plain.trust = false;
        let (mut decoded, mut shown, mut sent, mut woken, mut times) = (0, 0, 0, 0, [std::time::Duration::ZERO; 2]);
        let (mut to, mut from) = way();
        for (i, p) in film.iter().enumerate() {
            let t = std::time::Instant::now();
            plain.push(p.clone());
            times[0] += t.elapsed();
            let (was, t) = (d.last.as_ref().map(std::sync::Arc::as_ptr), std::time::Instant::now());
            // As when they come from an iPhone: some never reach the decoder.
            let before = sent;
            to.send(p.clone(), 0);
            while let Some(c) = from.already() {
                match c { Coded::Anew => unreachable!(), Coded::Again(n) => d.again(n), Coded::Picture(p, _) => { sent += 1; match d.push(p) { Out::New(..) => shown += 1, Out::Same => {} Out::Lost => panic!("picture {i} got lost") } if let Some(n) = d.calm { from.calm(n) } } }
            }
            woken += (sent > before) as u32;
            times[1] += t.elapsed();
            decoded += (d.last.as_ref().map(std::sync::Arc::as_ptr) != was) as u32;
            assert!(same(d.last.as_ref().unwrap(), plain.last.as_ref().unwrap()), "picture {i}");
        }
        println!("{} pictures, {woken} of them for the decoder, {decoded} decoded, {shown} shown: {:?} instead of {:?}", film.len(), times[1], times[0]);
    }

    #[test]
    fn what_changed_is_told() {
        let film = film();
        let mut d = Decoder::new().unwrap();
        let mut shown: Option<std::sync::Arc<Picture>> = None;
        for p in &film {
            let Out::New(now, changed) = d.push(p.clone()) else { continue };
            if let Some(before) = &shown {
                // Outside of what is told, nothing moved.
                for y in 0..now.height { for x in 0..now.width {
                    if now.line(0, y)[x as usize] != before.line(0, y)[x as usize] { assert!(changed.iter().any(|b| x >= b[0] && y >= b[1] && x < b[0] + b[2] && y < b[1] + b[3]), "{x} {y} {changed:?}") }
                } }
            }
            shown = Some(now);
        }
    }

    /// The chip holds what was taken from those that were seen: that is always the whole
    /// of the last one, whatever nobody saw in between.
    #[test]
    fn what_nobody_saw_is_in_the_next_one() {
        let film = film();
        for seed in 0..12 {
            let (mut dice, mut d, mut unseen) = (dice(seed), Decoder::new().unwrap(), Unseen::default());
            let (mut chip, mut size, mut passed, mut parts) = ([(); 3].map(|_| Vec::<u8>::new()), (0, 0, false), 0, 0);
            for (i, p) in film.iter().chain(film.iter()).enumerate() {
                let Out::New(p, changed) = d.push(p.clone()) else { continue };
                let Some(changed) = unseen.with(&p, changed, dice() % 3 == 0) else { passed += 1; continue };
                let same = std::mem::replace(&mut size, (p.width, p.height, p.half)) == size;
                if !same { chip = [0, 1, 2].map(|k| { let (w, h) = p.size(k); vec![0; (w * h) as usize] }) }
                assert!(same || changed == [[0, 0, p.width, p.height]], "{seed} {i}: {changed:?}");
                parts += (changed != [[0, 0, p.width, p.height]]) as u32;
                for k in 0..3 {
                    let (w, half) = (p.size(k).0, k > 0 && p.half);
                    for &[x, y, bw, bh] in &changed {
                        let [x, y, bw, bh] = if half { [x / 2, y / 2, (bw + 1) / 2, (bh + 1) / 2] } else { [x, y, bw, bh] };
                        for y in y..y + bh { chip[k][(y * w + x) as usize..(y * w + x + bw) as usize].copy_from_slice(&p.line(k, y)[x as usize..(x + bw) as usize]) }
                    }
                    for y in 0..p.size(k).1 { assert!(chip[k][(y * w) as usize..((y + 1) * w) as usize] == *p.line(k, y), "{seed} {i}, plane {k}, line {y}") }
                }
            }
            assert!(passed > 10 && parts > 2, "{passed} {parts}");
        }
    }

    #[test]
    fn a_whole_picture_mends_everything() {
        let film = film();
        let right = plainly(&film);
        for seed in 0..40 {
            let mut dice = dice(seed);
            let mut d = Decoder::new().unwrap();
            for p in &film[..14] {
                let mut p = p.clone();
                match dice() % 8 {
                    0 => p.truncate(dice() % p.len()),
                    1 => for _ in 0..1 + dice() % 9 { let i = dice() % p.len(); p[i] = dice() as u8 },
                    2 => continue, // it never came
                    3 => { d.push(p.clone()); } // it came twice
                    _ => {}
                }
                d.push(p);
            }
            for (i, p) in film.iter().enumerate() {
                assert!(!matches!(d.push(p.clone()), Out::Lost), "{seed}, picture {i}");
                assert!(same(d.last.as_ref().unwrap(), &right[i]), "{seed}, picture {i}");
            }
        }
    }
}
