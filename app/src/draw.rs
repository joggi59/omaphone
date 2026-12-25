//! What is drawn over the iPhone: shapes and text, as one list the chip draws in
//! one go. The list is made anew when something changes, and compared with the
//! last one: only what differs is drawn again.
use std::{collections::HashMap, ffi::{CString, c_char, c_int, c_void}, time::{Duration, Instant}};

use crate::{gl::*, paint::Box4};

unsafe extern "C" {
    fn pen_open(family: *const c_char) -> *mut c_void;
    fn pen_write(p: *mut c_void, text: *const c_char, length: c_int, size: f64, bold: c_int, width: c_int, lines: c_int, align: c_int, out: *mut f32);
    fn pen_draw(p: *mut c_void, x: f32, y: f32, w: c_int, h: c_int, colour: *const f32, to: *mut u8);
    fn pen_close(p: *mut c_void);
    fn pen_caret(p: *mut c_void, at: c_int, out: *mut f32);
    fn pen_find(p: *mut c_void, x: f32, y: f32) -> c_int;
    fn pen_step(p: *mut c_void, at: c_int, way: c_int, words: c_int) -> c_int;
    fn pen_marked(p: *mut c_void, from: c_int, to: c_int, out: *mut f32, most: c_int) -> c_int;
}

pub type Rgb = [f32; 3];
pub const WHITE: Rgb = [1.0; 3];
pub const BLACK: Rgb = [0.0; 3];

/// A place, in the window's points.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Rect { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect { Rect { x, y, w, h } }
impl Rect {
    pub fn has(&self, x: f32, y: f32) -> bool { x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h }
    pub fn right(&self) -> f32 { self.x + self.w }
    pub fn bottom(&self) -> f32 { self.y + self.h }
    pub fn middle(&self) -> (f32, f32) { (self.x + self.w / 2.0, self.y + self.h / 2.0) }
}

/// A value on its way to another.
#[derive(Clone, Copy)]
pub struct Ease { from: f32, to: f32, start: Instant, long: f32, curve: [f32; 4] }
/// How Omarchy's own panels move, and what is merely passing.
pub const OUT: [f32; 4] = [0.23, 1.0, 0.32, 1.0];
pub const CUBIC: [f32; 4] = [0.215, 0.61, 0.355, 1.0];
impl Ease {
    pub fn new(at: f32) -> Self { Self { from: at, to: at, start: Instant::now(), long: 0.0, curve: OUT } }
    pub fn put(&mut self, to: f32) { *self = Self { from: to, to, long: 0.0, ..*self } }
    /// The first picture of a movement shows it moving already.
    pub fn go(&mut self, to: f32, ms: u64, curve: [f32; 4], now: Instant) { if self.to != to { *self = Self { from: self.at(now), to, start: now.checked_sub(Duration::from_millis(8)).unwrap_or(now), long: ms as f32 / 1000.0, curve } } }
    pub fn target(&self) -> f32 { self.to }
    pub fn moving(&self, now: Instant) -> bool { self.long > 0.0 && now.saturating_duration_since(self.start).as_secs_f32() < self.long }
    pub fn at(&self, now: Instant) -> f32 {
        let t = now.saturating_duration_since(self.start).as_secs_f32();
        if self.long <= 0.0 || t >= self.long { return self.to }
        let [a, b, c, d] = self.curve;
        let bezier = |p: f32, q: f32, s: f32| 3.0 * (1.0 - s).powi(2) * s * p + 3.0 * (1.0 - s) * s * s * q + s * s * s;
        let (mut low, mut high, x) = (0.0, 1.0, t / self.long);
        for _ in 0..18 { let m = (low + high) / 2.0; if bezier(a, c, m) < x { low = m } else { high = m } }
        self.from + (self.to - self.from) * bezier(b, d, low)
    }
}

/// When something has to be done by itself.
#[derive(Default, Clone, Copy)]
pub struct Alarm(pub Option<Instant>);
impl Alarm {
    pub fn set(&mut self, ms: u64) { self.0 = Some(Instant::now() + Duration::from_millis(ms)) }
    pub fn stop(&mut self) { self.0 = None }
    pub fn on(&self) -> bool { self.0.is_some() }
    pub fn rings(&mut self, now: Instant) -> bool { let r = self.0.is_some_and(|t| t <= now); if r { self.0 = None } r }
}

/// One shape, or one piece of text, in pixels.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Default, Debug)]
struct Quad { place: [f32; 4], from: [f32; 4], look: [f32; 2], fill: [u8; 4], edge: [u8; 4] }

#[derive(Clone, Copy, PartialEq, Debug)]
struct Layer { first: usize, count: usize, clip: Box4 }

/// A text, ready to be drawn. Its sizes are in points.
#[derive(Clone, Copy, Debug, Default)]
pub struct Label { from: [f32; 4], shift: [f32; 2], pub w: f32, pub h: f32, ink: [f32; 4] }

/// How a text is written.
#[derive(Clone, Copy)]
pub struct Hand { pub size: f32, pub colour: Rgb, pub bold: bool, pub width: f32, pub lines: i32, pub centred: bool }
pub fn hand(size: f32, colour: Rgb) -> Hand { Hand { size, colour, bold: false, width: 0.0, lines: 0, centred: false } }
impl Hand {
    pub fn bold(self) -> Self { Self { bold: true, ..self } }
    pub fn within(self, width: f32) -> Self { Self { width, ..self } }
    pub fn lines(self, lines: i32) -> Self { Self { lines, ..self } }
    pub fn centred(self) -> Self { Self { centred: true, ..self } }
}

type Key = (String, u32, u32, i32, i32, bool, bool);

/// Side of the texture that keeps the texts.
const ROOM: i32 = 1024;

const VERTEX: &str = "
layout(location = 0) in vec4 place;
layout(location = 1) in vec4 from;
layout(location = 2) in vec2 look;
layout(location = 3) in vec4 fill;
layout(location = 4) in vec4 edge;
uniform vec2 window;
out vec2 at;
out vec2 spot;
flat out vec2 size;
flat out vec2 how;
flat out vec4 inside;
flat out vec4 around;
flat out int text;
void main() {
    vec2 corner = vec2(gl_VertexID & 1, gl_VertexID >> 1);
    text = from.z > 0.0 ? 1 : 0;
    // Round shapes need a pixel more for their soft edge.
    float more = text == 1 || look.x <= 0.0 ? 0.0 : 1.0;
    at = corner * (place.zw + 2.0 * more) - more;
    spot = from.xy + corner * from.zw;
    size = place.zw; how = look; inside = fill; around = edge;
    vec2 p = (place.xy + at) / window * 2.0 - 1.0;
    gl_Position = vec4(p.x, -p.y, 0.0, 1.0);
}
";
const FRAGMENT: &str = "
in vec2 at;
in vec2 spot;
flat in vec2 size;
flat in vec2 how;
flat in vec4 inside;
flat in vec4 around;
flat in int text;
uniform sampler2D texts;
out vec4 colour;
void main() {
    if (text == 1) { colour = texture(texts, spot).bgra * inside.a; return; }
    vec2 q = abs(at - size * 0.5) - size * 0.5 + how.x;
    float far = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - how.x;
    float whole = clamp(0.5 - far, 0.0, 1.0), kern = how.y > 0.0 ? clamp(0.5 - far - how.y, 0.0, 1.0) : 1.0;
    vec4 c = mix(vec4(around.rgb * around.a, around.a), vec4(inside.rgb * inside.a, inside.a), kern);
    colour = c * whole;
}
";

pub struct Draw {
    program: Program, window: c_int,
    array: u32, buffer: u32, atlas: u32,
    pen: *mut c_void,
    texts: HashMap<Key, Label>,
    shelf: [i32; 3],
    now: Vec<Quad>, was: Vec<Quad>, layers: Vec<Layer>, before: Vec<Layer>,
    sent: bool,
    /// The kept texts were moved: the list has to be made again, and all of it
    /// drawn.
    pub spilled: bool,
    /// Pixels in a point.
    pub scale: f32,
    /// What is added next is this much stretched around a point, moved, and seen
    /// through.
    pub stretch: f32, pub around: (f32, f32), pub veil: f32,
    pub full: (i32, i32),
}

fn bytes(c: Rgb, a: f32) -> [u8; 4] { let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8; [b(c[0]), b(c[1]), b(c[2]), b(a)] }

/// The letters' library takes a moment to find its fonts: this one is made aside
/// while the window opens.
pub struct Pen(*mut c_void);
unsafe impl Send for Pen {}
impl Pen {
    pub fn new(family: &str) -> Self {
        let family = CString::new(family).unwrap();
        let p = unsafe { pen_open(family.as_ptr()) };
        let mut out = [0f32; 7];
        unsafe { pen_write(p, c"Ag".as_ptr(), 2, 22.0, 0, 0, 0, 0, out.as_mut_ptr()) }
        Self(p)
    }
}

impl Drop for Draw { fn drop(&mut self) { unsafe { pen_close(self.pen) } } }

impl Draw {
    pub fn new(pen: Pen) -> Self {
        let program = Program::new(VERTEX, FRAGMENT);
        let window = program.at("window");
        let (mut array, mut buffer) = (0, 0);
        let atlas = texture(RGBA8, ROOM, ROOM, LINEAR);
        unsafe {
            glGenVertexArrays(1, &mut array);
            glGenBuffers(1, &mut buffer);
            glBindVertexArray(array);
            glBindBuffer(ARRAY, buffer);
            for (i, n, kind, even, at) in [(0, 4, FLOAT, 0, 0usize), (1, 4, FLOAT, 0, 16), (2, 2, FLOAT, 0, 32), (3, 4, BYTE, 1, 40), (4, 4, BYTE, 1, 44)] {
                glEnableVertexAttribArray(i);
                glVertexAttribPointer(i, n, kind, even, 48, at as *const c_void);
                glVertexAttribDivisor(i, 1);
            }
            glBindVertexArray(0);
        }
        Self { program, window, array, buffer, atlas, pen: pen.0, texts: HashMap::new(), shelf: [0; 3], now: Vec::new(), was: Vec::new(), layers: Vec::new(), before: Vec::new(), sent: false, spilled: false, scale: 1.0, stretch: 1.0, around: (0.0, 0.0), veil: 1.0, full: (1, 1) }
    }

    /// Starts the list anew.
    pub fn start(&mut self, scale: f32, full: (i32, i32)) {
        if self.scale != scale { self.scale = scale; self.forget() }
        self.full = full;
        std::mem::swap(&mut self.now, &mut self.was);
        std::mem::swap(&mut self.layers, &mut self.before);
        self.now.clear();
        self.layers.clear();
        (self.stretch, self.veil) = (1.0, 1.0);
        self.layer(None);
    }
    /// The texts are written again: they have another colour, or another size.
    pub fn forget(&mut self) { self.texts.clear(); self.shelf = [0; 3]; self.now.clear(); self.was.clear(); self.layers.clear(); self.before.clear(); self.sent = false }

    /// What follows only shows within `clip`.
    pub fn layer(&mut self, clip: Option<Rect>) {
        let clip = clip.map_or([0, 0, self.full.0, self.full.1], |r| { let s = self.scale; let (x, y) = ((r.x * s).round() as i32, (r.y * s).round() as i32); [x, y, (r.right() * s).round() as i32 - x, (r.bottom() * s).round() as i32 - y] });
        self.layers.push(Layer { first: self.now.len(), count: 0, clip });
    }
    fn put(&mut self, q: Quad) { if q.place[2] > 0.0 && q.place[3] > 0.0 { self.now.push(q); if let Some(l) = self.layers.last_mut() { l.count += 1 } } }
    fn spot(&self, x: f32, y: f32) -> (f32, f32) { ((self.around.0 + (x - self.around.0) * self.stretch) * self.scale, (self.around.1 + (y - self.around.1) * self.stretch) * self.scale) }

    /// A shape, whose edge is drawn within it.
    pub fn shape(&mut self, r: Rect, fill: (Rgb, f32), radius: f32, edge: Option<(Rgb, f32, f32)>) {
        let (a, b) = (self.spot(r.x, r.y), self.spot(r.right(), r.bottom()));
        let k = self.scale * self.stretch;
        // Straight sides lie on whole pixels.
        let sharp = |v: f32| if self.stretch == 1.0 && radius * 2.0 < r.h - 0.5 { v.round() } else { v };
        let place = [sharp(a.0), sharp(a.1), sharp(b.0) - sharp(a.0), sharp(b.1) - sharp(a.1)];
        let (e, w) = edge.map_or((bytes(fill.0, 0.0), 0.0), |(c, a, w)| (bytes(c, a * self.veil), (w * k).round().max(1.0)));
        self.put(Quad { place, from: [0.0; 4], look: [(radius * k).min(place[2].min(place[3]) / 2.0), w], fill: bytes(fill.0, fill.1 * self.veil), edge: e });
    }
    pub fn dot(&mut self, x: f32, y: f32, radius: f32, fill: (Rgb, f32), edge: Option<(Rgb, f32, f32)>) { self.shape(rect(x - radius, y - radius, 2.0 * radius, 2.0 * radius), fill, radius, edge) }

    /// Writes a text, once: it is kept.
    pub fn label(&mut self, text: &str, h: Hand) -> Label {
        let size = h.size * self.scale;
        let width = (h.width * self.scale) as i32;
        let colour = bytes(h.colour, 0.0);
        let key = (text.to_owned(), (size * 64.0) as u32, u32::from_ne_bytes(colour), width, h.lines, h.bold, h.centred);
        if let Some(l) = self.texts.get(&key) { return *l }
        let mut m = [0f32; 7];
        self.write(text, h, &mut m);
        let l = self.set(m, h);
        self.texts.insert(key, l);
        l
    }
    /// The part of a long text that lies between `top` and `top + high`. It
    /// isn't kept.
    pub fn part(&mut self, text: &str, h: Hand, top: f32, high: f32) -> Label {
        let mut m = [0f32; 7];
        self.write(text, h, &mut m);
        let (a, b) = (m[4].max(top * self.scale), (m[4] + m[6]).min((top + high) * self.scale));
        (m[4], m[6]) = (a, b - a);
        self.set(m, h)
    }
    /// Puts what was written last where the chip finds it.
    fn set(&mut self, [w, high, _, ix, iy, iw, ih]: [f32; 7], h: Hand) -> Label {
        let s = self.scale;
        let mut l = Label { w: w / s, h: high / s, ink: [ix / s, iy / s, iw / s, ih / s], ..Default::default() };
        if iw <= 0.0 || ih <= 0.0 { return l }
        let (x, y) = (ix.floor() - 1.0, iy.floor() - 1.0);
        let (tw, th) = ((((ix + iw).ceil() - x) as i32 + 1).min(ROOM - 2), (((iy + ih).ceil() - y) as i32 + 1).min(ROOM - 2));
        let [mut left, mut top, mut high] = self.shelf;
        if left + tw + 1 > ROOM { left = 0; top += high + 1; high = 0 }
        // Full: what is still of use is written again.
        if top + th > ROOM { self.texts.clear(); self.spilled = true; (left, top, high) = (0, 0, 0) }
        let mut dots = vec![0u8; (tw * th * 4) as usize];
        unsafe {
            pen_draw(self.pen, x, y, tw, th, h.colour.as_ptr(), dots.as_mut_ptr());
            glBindTexture(TEXTURE_2D, self.atlas);
            glPixelStorei(ALIGNMENT, 4);
            glTexSubImage2D(TEXTURE_2D, 0, left, top, tw, th, RGBA, BYTE, dots.as_ptr().cast());
            glPixelStorei(ALIGNMENT, 1);
        }
        let r = ROOM as f32;
        // The empty edge stays out: stretched, a text borrows from it, and
        // never from its neighbours.
        l.from = [(left + 1) as f32 / r, (top + 1) as f32 / r, (tw - 2) as f32 / r, (th - 2) as f32 / r];
        l.shift = [x + 1.0, y + 1.0];
        self.shelf = [left + tw + 1, top, high.max(th)];
        l
    }
    fn write(&self, text: &str, h: Hand, out: &mut [f32; 7]) { unsafe { pen_write(self.pen, text.as_ptr().cast(), text.len() as c_int, (h.size * self.scale) as f64, h.bold as c_int, (h.width * self.scale) as c_int, h.lines, h.centred as c_int, out.as_mut_ptr()) } }

    pub fn text(&mut self, l: &Label, x: f32, y: f32, alpha: f32) {
        if l.from[2] <= 0.0 { return }
        let (px, py) = self.spot(x, y);
        let k = self.stretch;
        let (px, py) = if k == 1.0 { (px.round(), py.round()) } else { (px, py) };
        let r = ROOM as f32;
        self.put(Quad { place: [px + l.shift[0] * k, py + l.shift[1] * k, l.from[2] * r * k, l.from[3] * r * k], from: l.from, look: [0.0; 2], fill: bytes(WHITE, alpha * self.veil), edge: [0; 4] });
    }
    /// A sign, with its ink in the middle of a place.
    pub fn sign(&mut self, l: &Label, r: Rect, alpha: f32) { let (x, y) = r.middle(); self.text(l, x - l.ink[0] - l.ink[2] / 2.0, y - l.ink[1] - l.ink[3] / 2.0, alpha) }

    /// How high a text is, one line at least.
    pub fn high(&mut self, text: &str, h: Hand) -> f32 { let mut m = [0f32; 7]; self.write(text, h, &mut m); m[1] / self.scale }
    /// Where the caret stands in a text, and what a click there means.
    pub fn caret(&mut self, text: &str, h: Hand, at: usize) -> Rect {
        let (mut m, mut c) = ([0f32; 7], [0f32; 3]);
        self.write(text, h, &mut m);
        unsafe { pen_caret(self.pen, at as c_int, c.as_mut_ptr()) }
        rect(c[0] / self.scale, c[1] / self.scale, 0.0, c[2] / self.scale)
    }
    pub fn find(&mut self, text: &str, h: Hand, x: f32, y: f32) -> usize { let mut m = [0f32; 7]; self.write(text, h, &mut m); unsafe { pen_find(self.pen, x * self.scale, y * self.scale) as usize } }
    pub fn step(&mut self, text: &str, h: Hand, at: usize, way: i32, words: bool) -> usize { let mut m = [0f32; 7]; self.write(text, h, &mut m); unsafe { pen_step(self.pen, at as c_int, way, words as c_int) as usize } }
    pub fn marked(&mut self, text: &str, h: Hand, from: usize, to: usize) -> Vec<Rect> {
        let (mut m, mut out) = ([0f32; 7], [0f32; 128]);
        self.write(text, h, &mut m);
        let n = unsafe { pen_marked(self.pen, from as c_int, to as c_int, out.as_mut_ptr(), 32) } as usize;
        (0..n).map(|i| rect(out[4 * i] / self.scale, out[4 * i + 1] / self.scale, out[4 * i + 2] / self.scale, out[4 * i + 3] / self.scale)).collect()
    }

    /// What differs from the last list, in the window's pixels.
    pub fn changes(&mut self) -> Vec<Box4> {
        let mut out = Vec::new();
        let reach = |q: &Quad, l: &Layer| { let [x, y, w, h] = q.place; let c = l.clip; let (x0, y0) = (((x - 1.0).floor() as i32).max(c[0]), ((y - 1.0).floor() as i32).max(c[1])); [x0, y0, (((x + w + 1.0).ceil() as i32).min(c[0] + c[2]) - x0).max(0), (((y + h + 1.0).ceil() as i32).min(c[1] + c[3]) - y0).max(0)] };
        for i in 0..self.layers.len().max(self.before.len()) {
            let (a, b) = (self.layers.get(i), self.before.get(i));
            for k in 0..a.map_or(0, |l| l.count).max(b.map_or(0, |l| l.count)) {
                let p = a.filter(|l| k < l.count).map(|l| (&self.now[l.first + k], l));
                let q = b.filter(|l| k < l.count).map(|l| (&self.was[l.first + k], l));
                if let (Some(p), Some(q)) = (p, q) && p.0 == q.0 && p.1.clip == q.1.clip { continue }
                for (q, l) in [p, q].into_iter().flatten() { let r = reach(q, l); if r[2] > 0 && r[3] > 0 { out.push(r) } }
            }
        }
        if !out.is_empty() || self.now.len() != self.was.len() { self.sent = false }
        out
    }

    /// Draws the list within `parts`.
    pub fn show(&mut self, parts: &[Box4]) {
        if self.now.is_empty() { return }
        unsafe {
            glUseProgram(self.program.0);
            glUniform2f(self.window, self.full.0 as f32, self.full.1 as f32);
            glBindVertexArray(self.array);
            glBindBuffer(ARRAY, self.buffer);
            if !self.sent { glBufferData(ARRAY, (self.now.len() * 48) as isize, self.now.as_ptr().cast(), STREAM); self.sent = true }
            glActiveTexture(TEXTURE0);
            glBindTexture(TEXTURE_2D, self.atlas);
            glEnable(BLEND);
            glBlendFunc(ONE, LESS_ALPHA);
            for l in self.layers.iter().filter(|l| l.count > 0) {
                for (i, (n, even, at)) in [(4, 0, 0usize), (4, 0, 16), (2, 0, 32), (4, 1, 40), (4, 1, 44)].into_iter().enumerate() { glVertexAttribPointer(i as u32, n, if even == 1 { BYTE } else { FLOAT }, even, 48, (l.first * 48 + at) as *const c_void) }
                for p in parts {
                    let (x, y) = (p[0].max(l.clip[0]), p[1].max(l.clip[1]));
                    let (w, h) = ((p[0] + p[2]).min(l.clip[0] + l.clip[2]) - x, (p[1] + p[3]).min(l.clip[1] + l.clip[3]) - y);
                    if w <= 0 || h <= 0 { continue }
                    glScissor(x, self.full.1 - y - h, w, h);
                    glDrawArraysInstanced(STRIP, 0, 4, l.count as c_int);
                }
            }
            glDisable(BLEND);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn eases_all_the_way() {
        let mut e = Ease::new(0.0);
        let t = Instant::now();
        e.go(1.0, 200, OUT, t);
        assert!(e.at(t) > 0.0 && e.at(t) < 0.4 && e.moving(t), "{}", e.at(t));
        let mut last = 0.0;
        for ms in (10..200).step_by(10) { let v = e.at(t + Duration::from_millis(ms)); assert!(v >= last && v <= 1.0001); last = v }
        assert!(e.at(t + Duration::from_millis(50)) > 0.7);
        assert_eq!(e.at(t + Duration::from_millis(200)), 1.0);
        assert!(!e.moving(t + Duration::from_millis(200)));
        // Turned back half way, it starts from where it is.
        let half = t + Duration::from_millis(20);
        let v = e.at(half);
        e.go(0.0, 140, OUT, half);
        assert!(e.at(half) < v && e.at(half) > v * 0.6);
    }
    #[test]
    fn places() { let r = rect(10.0, 10.0, 20.0, 5.0); assert!(r.has(10.0, 10.0) && !r.has(30.0, 12.0)); assert_eq!(r.middle(), (20.0, 12.5)) }
}
