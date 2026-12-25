//! A text being written: where the caret is, what is marked, what can be undone.
use crate::{draw::{Draw, Hand}, window::Mods};

/// More than this is a mistake: a whole file pasted, say.
const MOST: usize = 10_000;

#[derive(Default, Clone, PartialEq, Debug)]
struct Before { text: String, at: usize, from: usize }
#[derive(Default, PartialEq, Clone, Copy)]
enum Last { #[default] Else, Typed, Erased }

#[derive(Default)]
pub struct Field { pub text: String, pub at: usize, from: usize, past: Vec<Before>, ahead: Vec<Before>, last: Last, column: Option<f32> }

impl Field {
    /// From where to where it is marked.
    pub fn marked(&self) -> (usize, usize) { (self.at.min(self.from), self.at.max(self.from)) }
    pub fn picked(&self) -> &str { let (a, b) = self.marked(); &self.text[a..b] }
    fn now(&self) -> Before { Before { text: self.text.clone(), at: self.at, from: self.from } }
    fn set(&mut self, b: Before) { (self.text, self.at, self.from) = (b.text, b.at, b.from); self.last = Last::Else; self.column = None }
    /// Letters typed in a row are undone together, a word at a time.
    fn keep(&mut self, what: Last) { if self.last != what || what == Last::Else { self.past.push(self.now()); if self.past.len() > 200 { self.past.remove(0); } } self.last = what; self.ahead.clear(); self.column = None }

    pub fn go(&mut self, to: usize, marks: bool) { self.at = to; if !marks { self.from = to } self.last = Last::Else }
    pub fn put(&mut self, what: &str, typed: bool) {
        let (a, b) = self.marked();
        if what.is_empty() || self.text.len() - (b - a) + what.len() > MOST { return }
        self.keep(if typed && a == b { Last::Typed } else { Last::Else });
        self.text.replace_range(a..b, what);
        self.go(a + what.len(), false);
        self.last = if typed && !what.ends_with(char::is_whitespace) { Last::Typed } else { Last::Else };
    }
    pub fn erase(&mut self, a: usize, b: usize) {
        if a == b { return }
        self.keep(Last::Erased);
        self.text.replace_range(a..b, "");
        (self.at, self.from) = (a, a);
    }
    pub fn all(&mut self) { (self.from, self.at) = (0, self.text.len()); self.last = Last::Else }
    pub fn word(&mut self, at: usize, d: &mut Draw, h: Hand) {
        let end = d.step(&self.text, h, at, 1, true);
        self.from = d.step(&self.text, h, end, -1, true).min(at);
        self.at = d.step(&self.text, h, self.from, 1, true).max(at);
        self.last = Last::Else;
    }

    /// `false` when the key means nothing here.
    pub fn key(&mut self, sign: u32, m: Mods, d: &mut Draw, h: Hand) -> bool {
        let (a, b) = self.marked();
        // The keypad's own count as the others.
        let sign = match sign { 0xFF95 => 0xFF50, 0xFF96..=0xFF99 => sign - 0xFF96 + 0xFF51, 0xFF9C => 0xFF57, 0xFF9F => 0xFFFF, s => s };
        match sign {
            0xFF51 | 0xFF53 => {
                let way = if sign == 0xFF53 { 1 } else { -1 };
                let to = if a != b && !m.shift && !m.ctrl { if way > 0 { b } else { a } } else { d.step(&self.text, h, self.at, way, m.ctrl) };
                self.go(to, m.shift);
                self.column = None;
            }
            0xFF52 | 0xFF54 => {
                let c = d.caret(&self.text, h, self.at);
                let x = self.column.unwrap_or(c.x);
                let y = c.y + if sign == 0xFF54 { c.h * 1.5 } else { -c.h * 0.5 };
                let to = if y < 0.0 { 0 } else if y >= d.high(&self.text, h) { self.text.len() } else { d.find(&self.text, h, x, y) };
                self.go(to, m.shift);
                self.column = Some(x);
            }
            0xFF50 | 0xFF57 => {
                let end = sign == 0xFF57;
                let y = d.caret(&self.text, h, self.at);
                let to = if m.ctrl { if end { self.text.len() } else { 0 } } else { d.find(&self.text, h, if end { 1e6 } else { -1.0 }, y.y + y.h / 2.0) };
                self.go(to, m.shift);
                self.column = None;
            }
            0xFF08 | 0xFFFF => {
                let way = if sign == 0xFFFF { 1 } else { -1 };
                let to = if m.ctrl { d.step(&self.text, h, self.at, way, true) } else { self.text[..].char_indices().map(|c| c.0).chain([self.text.len()]).fold(self.at, |to, i| if way > 0 { if to == self.at && i > self.at { i } else { to } } else if i < self.at { i } else { to }) };
                if a != b { self.erase(a, b) } else if way > 0 { self.erase(self.at, to) } else { let to = if self.at == 0 { 0 } else { to }; self.erase(to, self.at) }
            }
            0x61 | 0x41 if m.ctrl => self.all(),
            0x7A | 0x5A if m.ctrl && !m.shift => if let Some(b) = self.past.pop() { self.ahead.push(self.now()); self.set(b) },
            0x79 | 0x59 | 0x7A | 0x5A if m.ctrl => if let Some(b) = self.ahead.pop() { self.past.push(self.now()); self.set(b) },
            _ => return false,
        }
        true
    }
}
