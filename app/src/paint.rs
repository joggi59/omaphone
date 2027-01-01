//! Draws the iPhone: its picture, and its body around it.
//!
//! Everything is laid out on the "stage", the iPhone held upright, in the
//! screen's own pixels. When an app lies down the whole stage turns, and the
//! shaders find their place on it by themselves.
use std::ffi::c_int;

use crate::{decoder::Picture, draw::{Draw, Rgb}, gl::{self, *}, image::{Done, Image}};

/// The iPhone's body, in points of its screen: the glass and the metal around
/// the picture, on the sides and at the ends, and how far the buttons stand out.
pub const SIDE: f32 = 18.8;
pub const END: f32 = 15.1;
pub const PROUD: f32 = 3.4;
/// What sets one iPhone apart from another, by the pixels of its screen: how
/// many make a point, and the rounding of its corners in points. One that isn't
/// known is taken for a recent one.
pub fn make(pixels: (i32, i32)) -> (f32, f32) {
    match pixels.0.min(pixels.1) {
        750 => (2.0, 0.0), 828 => (2.0, 41.5), 1080 => (2.88, 44.0), 1125 | 1242 => (3.0, 39.0),
        1170 => (3.0, 47.33), 1284 => (3.0, 53.33), 1179 | 1290 => (3.0, 55.0), _ => (3.0, 62.0),
    }
}
/// How far a corner reaches along the edges, in radiuses: it is eased in.
const REACH: f32 = 1.528665;

pub type Box4 = [i32; 4];

/// Where everything is.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Stage {
    /// The window's pixels, and how many of its rows lie above the iPhone: they are for
    /// what the window is held by, and nothing else shows there.
    pub window: (i32, i32),
    pub above: i32,
    /// How far the iPhone is turned, in quarters to the right.
    pub turn: u8,
    /// Pixels in one of its points.
    pub unit: f32,
    /// The picture on the upright iPhone.
    pub picture: Box4,
    pub framed: bool,
    /// The rounding of its screen, in points, and its length beside that of the
    /// iPhone the buttons were measured on.
    pub round: f32,
    pub long: f32,
}

impl Stage {
    /// Its buttons, as `BUTTONS` tells them.
    pub fn buttons(&self) -> [(bool, f32, f32); 5] { BUTTONS.map(|b| (b.0, b.1 * self.long, b.2 * self.long)) }
    fn body(&self) -> (i32, i32) { (self.window.0, self.window.1 - self.above) }
    pub fn size(&self) -> (i32, i32) { let (w, h) = self.body(); if self.turn % 2 == 1 { (h, w) } else { (w, h) } }
    /// From a pixel of the chip, counted from the bottom, to one of the stage.
    fn matrix(&self) -> ([f32; 4], [f32; 2]) {
        let (w, h) = { let b = self.body(); (b.0 as f32, b.1 as f32) };
        match self.turn % 4 { 0 => ([1.0, 0.0, 0.0, -1.0], [0.0, h]), 1 => ([0.0, -1.0, -1.0, 0.0], [h, w]), 2 => ([-1.0, 0.0, 0.0, 1.0], [w, 0.0]), _ => ([0.0, 1.0, 1.0, 0.0], [0.0, 0.0]) }
    }
    /// From a place on the stage to one of the window, from its top left.
    pub fn out(&self, b: Box4) -> Box4 {
        let (w, h) = self.body();
        let [x, y, a, b] = b;
        let [x, y, a, b] = match self.turn % 4 { 0 => [x, y, a, b], 1 => [w - y - b, x, b, a], 2 => [w - x - a, h - y - b, a, b], _ => [y, h - x - a, b, a] };
        [x, y + self.above, a, b]
    }
    /// The other way round, for a point.
    pub fn upright(&self, x: f32, y: f32) -> (f32, f32) {
        let ((w, h), y) = ({ let b = self.body(); (b.0 as f32, b.1 as f32) }, y - self.above as f32);
        match self.turn % 4 { 0 => (x, y), 1 => (y, w - x), 2 => (w - x, h - y), _ => (h - y, x) }
    }
}

/// The screen while the iPhone is being reached.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Waves { pub time: f32, pub calm: f32, pub shown: f32, pub gone: f32, pub cell: f32, pub back: Rgb, pub front: Rgb, pub accent: Rgb, pub second: Rgb, pub third: Rgb }

const QUAD: &str = "void main() { gl_Position = vec4(gl_VertexID == 1 ? 3.0 : -1.0, gl_VertexID == 2 ? 3.0 : -1.0, 0.0, 1.0); }";

/// How far a point is from the outline of its rounded corner, which is no
/// quarter circle. Above zero is outside.
const CORNER: &str = "
uniform highp sampler2D corner;
uniform vec4 turn;
uniform vec2 shift;
vec2 place() { return vec2(dot(turn.xy, gl_FragCoord.xy), dot(turn.zw, gl_FragCoord.xy)) + shift; }
float outline(vec2 at, vec2 size, float radius) {
    radius = max(radius, 0.01); // the first iPhones have square corners
    vec2 p = min(at, size - at) / radius;
    return (max(p.x, p.y) < 1.528665 ? texture(corner, (p + 0.25) / 1.78).r : -min(p.x, p.y)) * radius;
}
";

/// The window has fewer pixels than the iPhone, and the usual filter reads only
/// four of them for each it draws: small text turns thin and uneven. Here all
/// that matter are weighed (Catmull-Rom, widened to the reduction). The chip
/// reads two neighbours at once, so sixteen readings are worth sixty-four. The
/// colours come with the light, or with half its detail in a picture of their own:
/// then they have a table of their own too, and are read between their points.
/// How many readings that takes is written into the program (LIGHT, COLOURS): counted
/// by the chip each time, they would cost it twice as much.
const PICTURE: &str = "
uniform sampler2D light, colours;
uniform highp sampler2D weights; // eight across and eight down for the light, then for the colours
uniform vec4 frame;   // where the picture is on the stage
uniform vec2 range;   // how the light is written: its scale, and its black
uniform vec4 tint;    // red from Cr, green from Cb, green from Cr, blue from Cb
uniform float radius, dim;
out vec4 colour;
#define WEIGH(sum, from, first, most) { \
    vec2 across[most], down[most]; \
    for (int i = 0; i < most; ++i) { across[i] = texelFetch(weights, ivec2(first + i, spot.x), 0).rg; down[i] = texelFetch(weights, ivec2(first + 8 + i, spot.y), 0).rg; } \
    for (int j = 0; j < most; ++j) { vec3 line = vec3(0.0); for (int i = 0; i < most; ++i) line += across[i].y * texture(from, vec2(across[i].x, down[j].x)).rgb; sum += down[j].y * line; } }
void main() {
    vec2 at = place() - frame.xy;
    ivec2 spot = ivec2(at);
    vec3 sum = vec3(0.0);
    WEIGH(sum, light, 0, LIGHT)
#if COLOURS > 0
    vec3 both = vec3(0.0);
    WEIGH(both, colours, 16, COLOURS)
    sum.gb = both.rg;
#endif
    float y = range.x * (sum.r - range.y), u = sum.g - 128.0 / 255.0, v = sum.b - 128.0 / 255.0;
    vec3 rgb = clamp(vec3(y + tint.x * v, y + tint.y * u + tint.z * v, y + tint.w * u), 0.0, 1.0);
    float inside = clamp(0.5 - outline(at, frame.zw, radius), 0.0, 1.0);
    colour = vec4(rgb * (1.0 - dim) * inside, inside);
}
";

/// The iPhone around its screen: the metal, its buttons, and the black edge of
/// the glass. From the outside in: a dark edge, its light, the flat of the
/// metal, the shadow where it meets the glass, and the glass.
const BODY: &str = "
uniform vec2 size;
uniform float unit, bend;
uniform vec4 metal, shine, shade;
uniform vec4 buttons[5]; // right or left, where it starts, its length, how far in
out vec4 colour;
void over(vec3 c, float a) { colour = vec4(c * a, a) + colour * (1.0 - a); }
float slab(vec2 p, vec2 from, vec2 to, float r) {
    vec2 q = abs(p - (from + to) * 0.5) - (to - from) * 0.5 + r;
    return clamp(0.5 - (length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r) * unit, 0.0, 1.0);
}
vec3 lit(float t) {
    vec3 a = mix(metal.rgb, shine.rgb, 0.55), b = metal.rgb, c = mix(metal.rgb, shade.rgb, 0.30), d = mix(metal.rgb, shine.rgb, 0.25), e = mix(metal.rgb, shade.rgb, 0.35);
    return t < 0.3 ? mix(a, b, t / 0.3) : t < 0.62 ? mix(b, c, (t - 0.3) / 0.32) : t < 0.8 ? mix(c, d, (t - 0.62) / 0.18) : mix(d, e, (t - 0.8) / 0.2);
}
void main() {
    vec2 at = place();
    vec2 p = at / unit, whole = size / unit;
    colour = vec4(0.0);
    for (int i = 0; i < 5; ++i) {
        float x = buttons[i].x > 0.5 ? whole.x - p.x : p.x;
        float t = (x - buttons[i].w) / 9.0;
        vec3 c = t < 0.12 ? mix(shade.rgb, shine.rgb, clamp(t / 0.12, 0.0, 1.0)) : t < 0.3 ? mix(shine.rgb, metal.rgb, (t - 0.12) / 0.18) : mix(metal.rgb, shade.rgb, clamp((t - 0.3) / 0.2, 0.0, 1.0));
        over(c, slab(vec2(x, p.y), vec2(buttons[i].w, buttons[i].y), vec2(buttons[i].w + 9.0, buttons[i].y + buttons[i].z), 2.0));
    }
    float steps[8] = float[8](0.0, 0.55, 1.7, 5.0, 5.6, 6.5, 7.0, 7.6);
    vec3 tones[8] = vec3[8](shade.rgb, shine.rgb, lit(dot(at, size) / dot(size, size)), shine.rgb, shade.rgb, vec3(0.0), vec3(0.149, 0.153, 0.169), vec3(0.0));
    for (int i = 0; i < 8; ++i) {
        vec2 inset = vec2(PROUD + steps[i], steps[i]) * unit;
        over(tones[i], clamp(0.5 - outline(at - inset, size - 2.0 * inset, (bend + END - steps[i]) * unit), 0.0, 1.0));
    }
    // The breaks the antennas need in the metal.
    vec2 q = vec2(min(p.x, whole.x - p.x), p.y);
    float x = PROUD + 0.6;
    float gap = max(slab(q, vec2(x, 107.0), vec2(x + 5.0, 112.2), 0.0), slab(q, vec2(x, whole.y - 112.0), vec2(x + 5.0, whole.y - 106.8), 0.0));
    over(mix(metal.rgb, shade.rgb, 0.45), gap);
}
";

/// While the iPhone is being reached: a field of small blocks that waves run
/// through from the name in the middle, as a radar's would, and the name itself
/// falling into place block by block. Then the field opens from the centre, and
/// the iPhone is behind it.
const WAVES: &str = "
uniform vec4 frame;    // where the picture will be on the stage
uniform vec4 name;     // where the name goes in it
uniform vec4 state;    // seconds; 1 when nothing is being looked for and the waves lie down; the name falling into place; the field opening
uniform float cell;    // one block of the field
uniform vec4 back, front, accent, second, third;
uniform float radius;
uniform sampler2D logo;
out vec4 colour;
float chance(vec2 p) {
    vec3 q = fract(vec3(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}
float block(vec2 at, float side, float soft) {
    vec2 d = abs(at - 0.5) * 2.0;
    return 1.0 - smoothstep(side - soft, side + soft, max(d.x, d.y));
}
void main() {
    float time = state.x, calm = state.y, shown = state.z, gone = state.w;
    vec2 size = frame.zw, p = place() - frame.xy, centre = name.xy + name.zw * 0.5, at = p / cell, id = floor(at);
    float soft = 1.0 / cell;
    vec2 middle = (id + 0.5) * cell - centre;
    float far = length(middle) / length(size * 0.5), luck = chance(id);
    // Two waves on their way out, a sharp front and a long tail behind it.
    float run = fract(time * 0.42), next = fract(time * 0.42 + 0.5);
    float a = far * 1.25 - run * 1.55, b = far * 1.25 - next * 1.55;
    float wave = (a < 0.0 ? exp(a * 7.0) : exp(-a * 60.0)) * (1.0 - run) + (b < 0.0 ? exp(b * 7.0) : exp(-b * 60.0)) * (1.0 - next);
    float twinkle = pow(0.5 + 0.5 * sin(time * (1.0 + luck * 2.5) + luck * 40.0), 12.0) * step(0.86, luck);
    float lit = mix(wave * (0.55 + 0.45 * luck) + twinkle * 0.5, 0.10 * step(0.7, luck), calm);
    vec3 tone = mix(accent.rgb, second.rgb, smoothstep(0.15, 0.75, far + (luck - 0.5) * 0.3));
    tone = mix(tone, third.rgb, smoothstep(0.7, 1.1, far + (luck - 0.5) * 0.3));
    // The name is easier to read with little going on behind it.
    vec2 aside = abs(p - centre) / (name.zw * vec2(0.62, p.y > centre.y ? 3.4 : 1.6));
    float room = smoothstep(0.7, 1.25, max(aside.x, aside.y));
    float side = mix(0.16, 0.62, clamp(lit, 0.0, 1.0));
    vec3 c = mix(back.rgb, tone, block(fract(at), side, soft) * clamp(0.08 + lit, 0.0, 0.92) * room);
    // The name, on its own finer blocks.
    vec2 l = (p - name.xy) / name.zw;
    if (all(greaterThanEqual(l, vec2(0.0))) && all(lessThan(l, vec2(1.0)))) {
        vec2 grid = vec2(textureSize(logo, 0)), dots = floor(l * grid);
        float set = texelFetch(logo, ivec2(dots), 0).r;
        float order = chance(dots + 7.0) * 0.55 + dots.x / grid.x * 0.45;
        float there = smoothstep(order, order + 0.04, shown * 1.05);
        // Still falling into place, blocks light up at random where it will be.
        float stray = step(0.80, chance(dots + floor(time * 14.0) * 3.7)) * (1.0 - there) * smoothstep(order - 0.35, order, shown * 1.05) * step(0.001, shown);
        float glint = exp(-pow((l.x + l.y * 0.12 - fract(time * 0.24) * 2.2 + 0.4) * 9.0, 2.0)) * (1.0 - calm);
        vec3 ink = mix(mix(accent.rgb, second.rgb, l.x), front.rgb, glint * 0.85);
        ink = mix(ink, mix(back.rgb, front.rgb, 0.45), calm);
        c = mix(c, ink, clamp(set * there + stray * 0.7 * mix(0.35, 1.0, set), 0.0, 1.0));
    }
    // Opening: each block shrinks away as the edge passes, brighter for it.
    float edge = gone * 1.5 - far - luck * 0.22;
    float left = 1.0 - smoothstep(0.0, 0.16, edge);
    float cover = gone <= 0.0 || left >= 1.0 ? 1.0 : block(fract(at), left * 1.05, soft) * step(0.001, left);
    c = mix(c, accent.rgb, (1.0 - smoothstep(0.0, 0.14, abs(edge - 0.02))) * step(0.001, gone) * 0.75);
    colour = vec4(c, 1.0) * cover * clamp(0.5 - outline(p, size, radius), 0.0, 1.0);
}
";

/// What was drawn lately: a buffer that comes back holds an older picture.
#[derive(Default)]
pub struct Past(pub Vec<Vec<Box4>>);

pub struct Paint {
    /// One for each number of readings there was.
    pictures: std::collections::HashMap<[i32; 2], Program>,
    body: Program,
    /// Only there until the iPhone is.
    waves: Option<(Program, u32)>,
    at: std::collections::HashMap<(u32, &'static str), c_int>,
    /// The iPhone's picture: each point with its light and its colours, or the light alone
    /// and the colours, when those have half the detail. And what was last drawn from it.
    planes: Vec<Image>,
    drawn: Option<Done>,
    /// How large the light is, and the colours.
    held: [(i32, i32); 2],
    corner: u32,
    weights: u32,
    fitted: Option<(Stage, [(i32, i32); 2], (i32, i32))>,
    reads: [i32; 2],
    empty: u32,
    pub past: Past,
    /// How dark the picture is: nothing of it when it isn't what the iPhone shows now.
    pub dim: f32,
    /// The iPhone's own pixels; how much of the picture they are, or what they were made
    /// into: the encoder pads it; and the sizes it said it would send, the last one last.
    screen: (i32, i32), shows: (i32, i32), sent: Vec<(i32, i32)>,
    range: [f32; 2],
    tint: [f32; 4],
    pub metal: [[f32; 3]; 3],
    /// Which buttons are held down.
    pub pressed: [f32; 5],
}

/// Each button: on the right or not, where it starts and how long it is.
const BUTTONS: [(bool, f32, f32); 5] = [(false, 178.0, 40.0), (false, 247.0, 63.0), (false, 329.0, 63.0), (true, 262.0, 106.0), (true, 580.0, 112.0)];

/// The curve of a corner whose radius is one, as distances.
fn corner() -> Vec<f32> {
    const N: usize = 178;
    let (a, b, c, d, e, f, g) = (REACH, 1.088493, 0.868407, 0.631494, 0.372824, 0.169060, 0.074911);
    let mut line = vec![(0.0f32, 9.0f32)];
    for p in [[(0.0, a), (0.0, b), (0.0, c), (g, d)], [(g, d), (f, e), (e, f), (d, g)], [(d, g), (c, 0.0), (b, 0.0), (a, 0.0)]] {
        for i in 0..=24 {
            let t = i as f32 / 24.0;
            let k = [(1.0 - t).powi(3), 3.0 * t * (1.0 - t).powi(2), 3.0 * t * t * (1.0 - t), t.powi(3)];
            line.push((0..4).fold((0.0, 0.0), |s, i| (s.0 + k[i] * p[i].0, s.1 + k[i] * p[i].1)));
        }
    }
    line.push((9.0, 0.0));
    let mut out = vec![0.0; N * N];
    for y in 0..N {
        for x in 0..=y {
            let (px, py) = ((x as f32 + 0.5) / N as f32 * 1.78 - 0.25, (y as f32 + 0.5) / N as f32 * 1.78 - 0.25);
            let (mut best, mut side) = (f32::MAX, 1.0);
            for s in line.windows(2) {
                let ((x0, y0), (dx, dy)) = (s[0], (s[1].0 - s[0].0, s[1].1 - s[0].1));
                let long = dx * dx + dy * dy;
                if long < 1e-12 { continue }
                let t = (((px - x0) * dx + (py - y0) * dy) / long).clamp(0.0, 1.0);
                let (ex, ey) = (px - x0 - t * dx, py - y0 - t * dy);
                let far = ex * ex + ey * ey;
                if far < best { best = far; side = if dx * ey - dy * ex > 0.0 { -1.0 } else { 1.0 } }
            }
            let v = best.sqrt() * side;
            out[y * N + x] = v;
            out[x * N + y] = v;
        }
    }
    out
}

/// How many readings there is room for along a side, and how far what is weighed may
/// spread with them: in a very small window some points count for nothing.
const READS: usize = 8;
const WIDEST: f64 = 3.5;
/// For each pixel of the window along one side, where to read and how much each
/// reading counts. Neighbours whose weights have the same sign are read at once.
/// `off` is how far the points lie from the middle of what they stand for.
fn weights(from: f64, whole: i32, to: i32, off: f64) -> (Vec<Vec<(f32, f32)>>, usize) {
    let scale = (from / to as f64).clamp(1.0, WIDEST);
    let curve = |x: f64| { let x = x.abs(); if x < 1.0 { (1.5 * x - 2.5) * x * x + 1.0 } else if x < 2.0 { ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0 } else { 0.0 } };
    let mut most = 1;
    let all: Vec<Vec<(f32, f32)>> = (0..to).map(|i| {
        let spot = (i as f64 + 0.5) * from / to as f64 - 0.5 + off;
        let reach = (2.0 * scale).ceil() as i64;
        let base = spot.floor() as i64;
        let mut taps: Vec<(i64, f64)> = (base - reach..=base + reach + 1).map(|p| (p, curve((p as f64 - spot) / scale))).filter(|t| t.1 != 0.0).collect();
        let total: f64 = taps.iter().map(|t| t.1).sum();
        for t in &mut taps { t.1 /= total }
        let mut reads: Vec<(f64, f64)> = Vec::new();
        let mut k = 0;
        while k < taps.len() {
            let (p, w) = taps[k];
            match taps.get(k + 1) {
                Some(&(_, v)) if v * w > 0.0 => { reads.push((p as f64 + v / (v + w), v + w)); k += 2 }
                _ => { reads.push((p as f64, w)); k += 1 }
            }
        }
        // One too many: the one that counts least goes.
        while reads.len() > READS { let least = (0..reads.len()).min_by(|&a, &b| reads[a].1.abs().total_cmp(&reads[b].1.abs())).unwrap(); reads.remove(least); }
        let sum: f64 = reads.iter().map(|r| r.1).sum();
        // The texture is as large as the encoder's picture; past the iPhone's
        // own edge there is black, so nothing is read there.
        reads.iter().map(|&(p, w)| ((((p.clamp(0.0, from.ceil() - 1.0)) + 0.5) / whole as f64) as f32, (w / sum) as f32)).collect()
    }).collect();
    for a in &all { most = most.max(a.len()) }
    (all, most)
}

/// Whether a picture this large is that one, padded.
fn pads((w, h): (i32, i32), of: (i32, i32)) -> bool { (of.0..of.0 + 32).contains(&w) && (of.1..of.1 + 32).contains(&h) }
/// How much of a picture this large is the iPhone's `screen`: the rest pads it. Either all of
/// that came, or it was made to fit in what the iPhone said it would send.
fn within(size: (i32, i32), screen: (i32, i32), sent: &[(i32, i32)]) -> (i32, i32) {
    // None came yet, or all of it did.
    if size.0 <= 0 || size.1 <= 0 || pads(size, screen) { return screen }
    // It didn't say: all of it is, then, unless there is more than all.
    let room = sent.iter().rev().copied().find(|s| pads(size, *s)).unwrap_or(size);
    let (across, down) = (screen.0 as f64, screen.1 as f64);
    let by = (room.0 as f64 / across).min(room.1 as f64 / down).min(1.0);
    (((across * by).round() as i32).max(1), ((down * by).round() as i32).max(1))
}

impl Paint {
    pub fn new() -> Self {
        let named = |t: &str| t.replace("PROUD", &format!("{PROUD:?}")).replace("END", &format!("{END:?}"));
        let body = Program::new(QUAD, &format!("{CORNER}{}", named(BODY)));
        let mut empty = 0;
        let table = corner();
        let corner = texture(R16F, 178, 178, LINEAR);
        unsafe {
            glPixelStorei(ALIGNMENT, 1);
            glTexSubImage2D(TEXTURE_2D, 0, 0, 0, 178, 178, RED, FLOAT, table.as_ptr().cast());
            glGenVertexArrays(1, &mut empty);
        }
        Self {
            pictures: Default::default(), body, waves: None, at: Default::default(), planes: Vec::new(), drawn: None, held: [(0, 0); 2], corner, weights: 0, fitted: None, reads: [4; 2], empty, past: Past::default(), screen: (1320, 2868), shows: (1320, 2868), sent: Vec::new(), dim: 0.0,
            range: [1.0, 0.0], tint: [1.5748, -0.187324, -0.468124, 1.8556],
            metal: [[0.776, 0.784, 0.804], [0.969, 0.973, 0.98], [0.522, 0.533, 0.561]], pressed: [0.0; 5],
        }
    }

    /// The iPhone's screen has so many pixels.
    pub fn screen(&mut self, pixels: (i32, i32)) { if self.screen != pixels { self.screen = pixels; self.shows = within(self.held[0], pixels, &self.sent) } }
    /// The next pictures are this large, whatever pads them.
    pub fn sent(&mut self, size: (i32, i32)) {
        let held = self.held[0];
        // The one on show was here before it was told of.
        let late = !pads(held, self.screen) && !self.sent.iter().any(|s| pads(held, *s));
        self.sent.retain(|s| *s != size);
        self.sent.push(size);
        if self.sent.len() > 4 { self.sent.remove(0); }
        if late { self.shows = within(held, self.screen, &self.sent) }
    }

    /// Hands a picture to the chip: only what changed in it.
    pub fn take(&mut self, p: &Picture, changed: &[Box4]) {
        let sizes = [p.size(0), p.size(1)];
        let whole = [[0, 0, p.width, p.height]];
        if self.held != sizes { self.shows = within(sizes[0], self.screen, &self.sent) }
        let changed = if self.held == sizes { changed } else {
            self.planes = if p.half { vec![Image::new(sizes[0].0, sizes[0].1, 1), Image::new(sizes[1].0, sizes[1].1, 2)] } else { vec![Image::new(sizes[0].0, sizes[0].1, 4)] };
            self.held = sizes;
            self.fitted = None;
            &whole
        };
        if let Some(d) = self.drawn.take() { d.wait() }
        let from = |plane: usize, x: i32, y: i32, w: i32| &p.line(plane, y)[x as usize..(x + w) as usize];
        for &[x, y, w, h] in changed {
            for y in y..y + h {
                let (to, light) = (self.planes[0].line(x, y, w), from(0, x, y, w));
                if p.half { to.copy_from_slice(light) } else { for ((to, y), (u, v)) in to.as_chunks_mut().0.iter_mut().zip(light).zip(from(1, x, y, w).iter().zip(from(2, x, y, w))) { *to = [*y, *u, *v, 255] } }
            }
            self.planes[0].written([x, y, w, h]);
            if !p.half { continue }
            let [x, y, w, h] = [x / 2, y / 2, (w + 1) / 2, (h + 1) / 2];
            for y in y..y + h { for (to, (u, v)) in self.planes[1].line(x, y, w).as_chunks_mut().0.iter_mut().zip(from(1, x, y, w).iter().zip(from(2, x, y, w))) { *to = [*u, *v] } }
            self.planes[1].written([x, y, w, h]);
        }
        self.range = if p.full { [1.0, 0.0] } else { [255.0 / 219.0, 16.0 / 255.0] };
        let spread = if p.full { 1.0 } else { 255.0 / 224.0 };
        self.tint = if p.matrix == 5 || p.matrix == 6 { [1.402, -0.344136, -0.714136, 1.772] } else { [1.5748, -0.187324, -0.468124, 1.8556] }.map(|v| v * spread);
    }

    /// How much of what comes is the iPhone's screen.
    pub fn shows(&self) -> (i32, i32) { self.shows }
    /// Where in the window a part of the iPhone's picture lands, with what its
    /// neighbours borrow from it.
    pub fn land(&self, stage: &Stage, b: Box4) -> Box4 {
        let (kx, ky) = (stage.picture[2] as f32 / self.shows.0 as f32, stage.picture[3] as f32 / self.shows.1 as f32);
        // Each pixel is made of two points on each side: more of them hang on one
        // when the picture is drawn larger than it came.
        let far = (2.0 * (kx.max(ky) * if self.half() { 2.0 } else { 1.0 }).max(1.0)).ceil() as i32 + 1;
        let (x0, y0) = (((b[0] as f32 * kx) as i32 - far).max(0), ((b[1] as f32 * ky) as i32 - far).max(0));
        let (x1, y1) = ((((b[0] + b[2]) as f32 * kx) as i32 + far + 1).min(stage.picture[2]), (((b[1] + b[3]) as f32 * ky) as i32 + far + 1).min(stage.picture[3]));
        stage.out([stage.picture[0] + x0, stage.picture[1] + y0, x1 - x0, y1 - y0])
    }

    fn fit(&mut self, stage: &Stage) {
        let key = Some((*stage, self.held, self.shows));
        if self.fitted == key { return }
        self.fitted = key;
        let (w, h) = (stage.picture[2], stage.picture[3]);
        let long = w.max(h);
        let mut table = vec![0f32; (long * 32 * 2) as usize];
        for (k, &(across, down)) in self.held.iter().enumerate() {
            // With half the detail, each colour sits on the left of the four pixels
            // it is for, at the bottom.
            let (part, off) = if k == 1 && self.half() { (0.5, 0.25) } else { (1.0, 0.0) };
            // Asked for as it is shown, it may be a line off: each of the others is where it
            // belongs, and stays as sharp as it came.
            let along = |shows: i32, to: i32| if (shows - to).abs() <= 1 { to } else { shows } as f64 * part;
            let (columns, a) = weights(along(self.shows.0, w), across.max(1), w, off);
            let (rows, b) = weights(along(self.shows.1, h), down.max(1), h, -off);
            self.reads[k] = a.max(b) as i32;
            for (side, list) in [(k * 16, &columns), (k * 16 + 8, &rows)] {
                for (i, reads) in list.iter().enumerate() { for (n, r) in reads.iter().enumerate() { let at = (i * 32 + side + n) * 2; table[at] = r.0; table[at + 1] = r.1 } }
            }
        }
        unsafe {
            glDeleteTextures(1, &self.weights);
            self.weights = texture(RG32F, 32, long, NEAREST);
            glTexSubImage2D(TEXTURE_2D, 0, 0, 0, 32, long, RG, FLOAT, table.as_ptr().cast());
        }
        if !self.half() { self.reads[1] = 0 }
        let [light, colours] = self.reads;
        self.pictures.entry(self.reads).or_insert_with(|| Program::new(QUAD, &format!("#define LIGHT {light}\n#define COLOURS {colours}\n{CORNER}{PICTURE}")));
    }

    #[cfg(test)]
    pub fn shared(&self) -> bool { self.planes.iter().all(Image::shared_by_both) }
    /// The colours have half the detail of the light.
    pub fn half(&self) -> bool { self.held[0] != self.held[1] }

    fn place(&mut self, p: u32, name: &'static str) -> c_int { *self.at.entry((p, name)).or_insert_with(|| std::mem::ManuallyDrop::new(Program(p)).at(name)) }

    fn start(&mut self, p: u32, stage: &Stage) {
        let (turn, shift) = stage.matrix();
        let at = ["turn", "shift", "corner"].map(|n| self.place(p, n));
        unsafe {
            glUseProgram(p);
            glUniform4f(at[0], turn[0], turn[1], turn[2], turn[3]);
            glUniform2f(at[1], shift[0], shift[1]);
            glUniform1i(at[2], 4);
            glActiveTexture(TEXTURE0 + 4);
            glBindTexture(TEXTURE_2D, self.corner);
        }
    }

    /// Restricts the drawing to a part of the window, and in it of the stage.
    /// `false` when none is left.
    fn only(&self, stage: &Stage, a: Box4, b: Box4) -> bool {
        let b = stage.out(b);
        let (x, y) = (a[0].max(b[0]), a[1].max(b[1]));
        let (w, h) = ((a[0] + a[2]).min(b[0] + b[2]) - x, (a[1] + a[3]).min(b[1] + b[3]) - y);
        if w <= 0 || h <= 0 { return false }
        unsafe { glScissor(x, stage.window.1 - y - h, w, h) }
        true
    }

    /// Draws what changed, `changed` being in the window's pixels. Gives back
    /// what has to be shown, from the bottom left. Nothing means everything.
    pub fn draw(&mut self, screen: &gl::Screen, stage: &Stage, changed: &[Box4], everything: bool, open: bool, waves: Option<Waves>, over: &mut Draw) -> Vec<Box4> {
        self.fit(stage);
        let (w, h) = stage.size();
        let all = [0, 0, stage.window.0, stage.window.1];
        let old = screen.age() as usize;
        let mut parts: Vec<Box4> = changed.to_vec();
        let known = !everything && old > 0 && old <= self.past.0.len() + 1;
        if known { for p in self.past.0.iter().rev().take(old - 1) { parts.extend(p) } } else { parts = vec![all] }
        self.past.0.push(if everything { vec![all] } else { changed.to_vec() });
        if self.past.0.len() > 4 { self.past.0.remove(0); }
        parts = join(parts);
        let flip = |b: &Box4| [b[0], stage.window.1 - b[1] - b[3], b[2], b[3]];
        if known { screen.only(&parts.iter().map(flip).collect::<Vec<_>>()) }
        unsafe {
            glViewport(0, 0, stage.window.0, stage.window.1);
            glBindVertexArray(self.empty);
            glDisable(BLEND);
            glEnable(SCISSOR);
            glClearColor(0.0, 0.0, 0.0, 0.0);
            for p in parts.iter().filter(|p| p[1] < stage.above) { let h = (p[1] + p[3]).min(stage.above) - p[1]; glScissor(p[0], stage.window.1 - p[1] - h, p[2], h); glClear(COLOR) }
        }
        let [px, py, pw, ph] = stage.picture;
        let bend = (stage.round * REACH * stage.unit).ceil() as i32;
        let corners = [[px, py, bend, bend], [px + pw - bend, py, bend, bend], [px, py + ph - bend, bend, bend], [px + pw - bend, py + ph - bend, bend, bend]];
        if !stage.framed || !open {
            let bare = if open { corners.to_vec() } else { vec![stage.picture] };
            for p in &parts { for r in &bare { if self.only(stage, *p, *r) { unsafe { glClear(COLOR) } } } }
        }
        let within = stage.out(stage.picture);
        let bends = corners.map(|c| stage.out(c));
        if stage.framed && parts.iter().any(|p| p[0] < within[0] || p[1] < within[1] || p[0] + p[2] > within[0] + within[2] || p[1] + p[3] > within[1] + within[3] || bends.iter().any(|c| meet(p, c))) {
            let id = self.body.0;
            self.start(id, stage);
            let at = ["size", "unit", "metal", "shine", "shade", "buttons", "bend"].map(|n| self.place(id, n));
            let buttons: Vec<f32> = stage.buttons().iter().enumerate().flat_map(|(i, b)| [b.0 as u8 as f32, b.1, b.2, self.pressed[i] * 1.9 + if i == 4 { 2.6 } else { 0.0 }]).collect();
            unsafe {
                glUniform2f(at[0], w as f32, h as f32);
                glUniform1f(at[1], stage.unit);
                glUniform1f(at[6], stage.round);
                for i in 0..3 { let m = self.metal[i]; glUniform4f(at[2 + i], m[0], m[1], m[2], 1.0) }
                glUniform4fv(at[5], 5, buttons.as_ptr());
            }
            // What the picture hides isn't drawn.
            let sides = [[0, 0, w, py], [0, py + ph, w, h - py - ph], [0, py, px, ph], [px + pw, py, w - px - pw, ph]];
            let ring: Vec<Box4> = if open { sides.into_iter().chain(corners).collect() } else { vec![[0, 0, w, h]] };
            for p in &parts { for r in &ring { if self.only(stage, *p, *r) { unsafe { glDrawArrays(TRIANGLES, 0, 3) } } } }
        }
        if open && self.held[0].0 > 0 {
            let id = self.pictures[&self.reads].0;
            self.start(id, stage);
            let at = ["light", "colours", "weights", "frame", "range", "tint", "radius", "dim"].map(|n| self.place(id, n));
            unsafe {
                for (i, p) in self.planes.iter().enumerate() { glUniform1i(at[i], i as i32); glActiveTexture(TEXTURE0 + i as u32); glBindTexture(TEXTURE_2D, p.name) }
                glUniform1i(at[2], 3);
                glActiveTexture(TEXTURE0 + 3);
                glBindTexture(TEXTURE_2D, self.weights);
                glUniform4f(at[3], px as f32, py as f32, pw as f32, ph as f32);
                glUniform2f(at[4], self.range[0], self.range[1]);
                glUniform4f(at[5], self.tint[0], self.tint[1], self.tint[2], self.tint[3]);
                glUniform1f(at[6], stage.round * stage.unit);
                glUniform1f(at[7], self.dim);
            }
            // Only the corners let something through.
            for p in &parts {
                for r in [[px, py + bend, pw, ph - 2 * bend], [px + bend, py, pw - 2 * bend, bend], [px + bend, py + ph - bend, pw - 2 * bend, bend]] { if self.only(stage, *p, r) { unsafe { glDrawArrays(TRIANGLES, 0, 3) } } }
                unsafe { glEnable(BLEND); glBlendFunc(ONE, LESS_ALPHA) }
                for r in corners { if self.only(stage, *p, r) { unsafe { glDrawArrays(TRIANGLES, 0, 3) } } }
                unsafe { glDisable(BLEND) }
            }
            self.drawn = Some(Done::new());
        }
        if let Some(v) = waves { self.wave(stage, &parts, v) } else if open && let Some((p, t)) = self.waves.take() { self.at.retain(|k, _| k.0 != p.0); unsafe { glDeleteTextures(1, &t); glDeleteProgram(p.0) } }
        over.show(&parts);
        unsafe { glDisable(SCISSOR) }
        if everything { Vec::new() } else { changed.iter().map(flip).collect() }
    }
}

impl Paint {
    /// Where the name goes on the iPhone's screen, in pixels.
    pub fn name(stage: &Stage) -> Box4 {
        let [_, _, w, h] = stage.picture;
        let dot = ((w as f32 * 0.76 / 95.0) as i32).max(1);
        [(w - dot * 95) / 2, (h as f32 * 0.42) as i32 - dot * 19 / 2, dot * 95, dot * 19]
    }
    fn wave(&mut self, stage: &Stage, parts: &[Box4], v: Waves) {
        if self.waves.is_none() {
            let dots: Vec<u8> = include_str!("name.txt").bytes().filter(|b| b".#".contains(b)).map(|b| if b == b'#' { 255 } else { 0 }).collect();
            let t = texture(R8, 95, 19, NEAREST);
            unsafe { glPixelStorei(ALIGNMENT, 1); glTexSubImage2D(TEXTURE_2D, 0, 0, 0, 95, 19, RED, gl::BYTE, dots.as_ptr().cast()) }
            self.waves = Some((Program::new(QUAD, &format!("{CORNER}{WAVES}")), t));
        }
        let Some((id, logo)) = self.waves.as_ref().map(|w| (w.0.0, w.1)) else { return };
        self.start(id, stage);
        let at = ["frame", "name", "state", "cell", "radius", "logo", "back", "front", "accent", "second", "third"].map(|n| self.place(id, n));
        let (p, n) = (stage.picture.map(|v| v as f32), Self::name(stage).map(|v| v as f32));
        unsafe {
            glUniform4f(at[0], p[0], p[1], p[2], p[3]);
            glUniform4f(at[1], n[0], n[1], n[2], n[3]);
            glUniform4f(at[2], v.time, v.calm, v.shown, v.gone);
            glUniform1f(at[3], v.cell);
            glUniform1f(at[4], stage.round * stage.unit);
            glUniform1i(at[5], 0);
            glActiveTexture(TEXTURE0);
            glBindTexture(TEXTURE_2D, logo);
            for (i, c) in [v.back, v.front, v.accent, v.second, v.third].iter().enumerate() { glUniform4f(at[6 + i], c[0], c[1], c[2], 1.0) }
            glEnable(BLEND);
            glBlendFunc(ONE, LESS_ALPHA);
            for part in parts { if self.only(stage, *part, stage.picture) { glDrawArrays(TRIANGLES, 0, 3) } }
            glDisable(BLEND);
        }
    }
    /// Its metal: the metal itself, its light and its shade.
    pub fn dress(&mut self, metal: [Rgb; 3]) -> bool { std::mem::replace(&mut self.metal, metal) != metal }
}

fn meet(a: &Box4, b: &Box4) -> bool { a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3] }

/// Joins the parts that touch: what lies in two of them would be drawn twice.
pub fn join(mut parts: Vec<Box4>) -> Vec<Box4> {
    let mut i = 0;
    while i < parts.len() {
        let a = parts[i];
        if let Some(j) = (i + 1..parts.len()).find(|&j| meet(&a, &parts[j])) {
            let b = parts.remove(j);
            let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
            parts[i] = [x, y, (a[0] + a[2]).max(b[0] + b[2]) - x, (a[1] + a[3]).max(b[1] + b[3]) - y];
            i = 0;
        } else { i += 1 }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    /// As the real iPhone sends them, of a screen of 1320 by 2868.
    #[test]
    fn what_pads_a_picture_isnt_shown() {
        let screen = (1320, 2868);
        // All of its pixels, in all of its colours or not.
        for size in [screen, (1328, 2896)] { for sent in [&[][..], &[screen], &[(1328, 2880)], &[(678, 1474)]] { assert_eq!(within(size, screen, sent), screen, "{size:?} {sent:?}") } }
        // Asked for in 678 by 1474: that is what comes, or it fits in whole blocks of sixteen.
        let (fine, usual) = ((678, 1474), (688, 1488));
        assert_eq!(within(fine, screen, &[fine]), (678, 1473));
        assert_eq!(within((688, 1504), screen, &[usual]), (685, 1488));
        // One after the other: the last one that was told of counts.
        assert_eq!(within((688, 1504), screen, &[fine, usual]), (685, 1488));
        assert_eq!(within(fine, screen, &[usual, fine]), (678, 1473));
        // None came yet.
        for sent in [&[][..], &[usual]] { assert_eq!(within((0, 0), screen, sent), screen) }
        // It said nothing.
        assert_eq!((within(fine, screen, &[]), within((1400, 3000), screen, &[])), ((678, 1473), screen));
        // A line off, each of its pixels is still one of the window's.
        for (from, to) in [(1473, 1474), (1474, 1474), (678, 678)] {
            let (reads, most) = weights(to as f64, to, to, 0.0);
            assert!((from - to as i32).abs() <= 1 && most == 1 && reads.iter().all(|r| r.len() == 1));
        }
    }

    /// However small the window is: what a pixel is made of adds up to one, or greys
    /// would have a colour.
    #[test]
    fn a_grey_stays_grey() {
        for (from, whole, off) in [(1320.0, 1344, 0.0), (2868.0, 2880, 0.0), (660.0, 672, 0.25), (1434.0, 1440, -0.25), (1179.0, 1184, 0.0)] { for to in (40..400).chain((400..3000).step_by(37)) {
            let (all, most) = weights(from, whole, to, off);
            assert!(most <= READS, "{to} of {from}: {most}");
            for a in all { let sum: f32 = a.iter().map(|r| r.1).sum(); assert!((sum - 1.0).abs() < 1e-3, "{to} of {from}: {sum}") }
        } }
    }
}
