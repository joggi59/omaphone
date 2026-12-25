//! A small window to answer a message from its notification. The service that
//! brought the notification knows who wrote it: this only has its number.
use std::{sync::mpsc, time::Instant};

use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape;

use crate::{bus::CARDS, draw::*, field::Field, gl::{self, Screen}, theme::{Places, Theme, Watch, Words}, ui::T, window::{self, Bell, Event, Mods, Window}};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Step { Loading, Ready, Sending, Sent, Failed, Gone }
enum Said { Card(Option<(String, String)>), Sent(bool) }
#[derive(Clone, Copy, PartialEq, Debug)]
enum Spot { Text, Cancel, Send }

/// The service hands it over ready to be shown as markup.
fn plain(text: &str) -> String { text.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&") }

/// Talks with the service, on a thread of its own.
fn post(card: u32, mut texts: tokio::sync::mpsc::UnboundedReceiver<String>, say: mpsc::Sender<Said>, bell: Bell) {
    std::thread::spawn(move || {
        let tell = |s| { let _ = say.send(s); bell.ring() };
        let Ok(run) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return tell(Said::Card(None)) };
        run.block_on(async {
            use std::time::Duration;
            use zbus::proxy::MethodFlags;
            let service = async { let bus = zbus::Connection::session().await?; zbus::Proxy::new_owned(bus, CARDS, "/org/omaphone/Notifications", CARDS).await }.await.ok();
            // Nobody there: it isn't started for this.
            let alone = MethodFlags::NoAutoStart.into();
            let read = async { service.as_ref()?.call_with_flags::<_, _, (String, String)>("Read", alone, &card).await.ok()? };
            tell(Said::Card(tokio::time::timeout(Duration::from_secs(5), read).await.ok().flatten()));
            while let Some(t) = texts.recv().await {
                let send = async { service.as_ref()?.call_with_flags::<_, _, bool>("Reply", alone, &(card, t.as_str())).await.ok()? };
                tell(Said::Sent(tokio::time::timeout(Duration::from_secs(40), send).await.ok().flatten().unwrap_or(false)));
            }
        });
    });
}

pub struct Reply {
    draw: Draw, screen: Screen, w: Window,
    watch: Watch, places: Places, theme: Theme, words: Words, reread: Alarm,
    said: mpsc::Receiver<Said>, bell: Bell, texts: tokio::sync::mpsc::UnboundedSender<String>, pasted: (mpsc::Sender<Option<String>>, mpsc::Receiver<Option<String>>),
    /// What was pressed since something was pasted that isn't read yet.
    later: Option<Vec<(Mods, u32, String, bool)>>,
    step: Step, name: String, message: String, field: Field, scroll: f32, leave: Alarm,
    mods: Mods, held: Option<(u32, u32, String)>, again: Alarm,
    at: (f32, f32), hot: Option<Spot>, down: Option<Spot>, clicked: Option<(Instant, usize)>,
    areas: Vec<(Rect, Spot)>, line: Rect, dirty: bool, pub closed: bool,
}

const WIDTH: f32 = 420.0;

impl Reply {
    pub fn open(card: u32, pen: Pen) -> Result<Self, String> {
        let bell = Bell::new();
        let (say, said) = mpsc::channel();
        let (texts, wanted) = tokio::sync::mpsc::unbounded_channel();
        post(card, wanted, say, bell.clone());
        let places = Places::default();
        let (theme, words) = (Theme::read(&places, 0.0), Words::read(&places));
        // It opens with the message in it: the service has it at hand.
        let first = said.recv_timeout(std::time::Duration::from_millis(400)).ok();
        let mut w = Window::open("omaphone-reply", words.say(T("Reply")), |_| (WIDTH as i32, 200))?;
        w.way.typed = Some(Default::default());
        let (display, surface) = w.raw();
        let (pw, ph) = w.pixels();
        let screen = Screen::new(display, surface, pw, ph)?;
        let mut r = Self {
            draw: Draw::new(pen), screen, w, watch: Watch::new(places.clone()), places, theme, words, reread: Alarm::default(), said, bell, texts, pasted: mpsc::channel(), later: None,
            step: Step::Loading, name: String::new(), message: String::new(), field: Field::default(), scroll: 0.0, leave: Alarm::default(),
            mods: Mods::default(), held: None, again: Alarm::default(), at: (-1.0, -1.0), hot: None, down: None, clicked: None, areas: Vec::new(), line: Rect::default(), dirty: true, closed: false,
        };
        if let Some(s) = first { r.hear(s) }
        Ok(r)
    }

    fn hear(&mut self, s: Said) {
        self.dirty = true;
        match s {
            Said::Card(Some((name, message))) => { (self.name, self.message, self.step) = (name, plain(&message), Step::Ready) }
            Said::Card(None) => self.step = Step::Gone,
            Said::Sent(true) => { self.step = Step::Sent; self.leave.set(900) }
            Said::Sent(false) => self.step = Step::Failed,
        }
    }
    fn writing(&self) -> bool { matches!(self.step, Step::Ready | Step::Failed) }
    fn full(&self) -> bool { self.writing() && !self.field.text.trim().is_empty() }
    /// Once only: a second press must not write twice.
    fn send(&mut self) { if self.full() { self.step = Step::Sending; let _ = self.texts.send(self.field.text.clone()); } }
    fn hand(&self) -> Hand { let w = WIDTH - 2.0 * self.s(16.0) - 2.0 * self.s(8.0); hand(self.theme.text, self.theme.front()).within(w) }
    fn s(&self, px: f32) -> f32 { (px * self.theme.text / 12.0).round() }

    /// What was pasted is there, or can't be read. All that was pressed since comes after it;
    /// without it, nothing is sent.
    fn put(&mut self, text: Option<String>) {
        self.dirty = true;
        if let Some(t) = &text && self.writing() { self.field.put(t, false) }
        let now = self.mods;
        for (m, sign, typed, again) in self.later.take().unwrap_or_default() {
            if text.is_none() && matches!(sign, 0xFF0D | 0xFF8D) && !m.shift { continue }
            self.mods = m;
            self.key(sign, &typed, again);
        }
        self.mods = now;
    }

    fn key(&mut self, sign: u32, text: &str, again: bool) {
        self.dirty = true;
        if sign != 0xFF1B && let Some(l) = &mut self.later { return l.push((self.mods, sign, text.into(), again)) }
        let (m, h) = (self.mods, self.hand());
        let letter = if (0x41..=0x5A).contains(&sign) { sign + 32 } else { sign };
        match sign {
            0xFF1B => self.closed = true,
            // Enter sends, as on a computer's messaging apps; with Shift it
            // starts a new line.
            0xFF0D | 0xFF8D => if m.shift { if self.writing() { self.field.put("\n", true) } } else if !again { self.send() },
            0x63 | 0x43 | 0x78 | 0x58 if m.ctrl && !m.alt => {
                if self.field.picked().is_empty() { return }
                self.w.fill_board(true, self.field.picked().as_bytes().to_vec());
                if letter == 0x78 && self.writing() { let (a, b) = self.field.marked(); self.field.erase(a, b) }
            }
            0xFF63 if m.ctrl => if !self.field.picked().is_empty() { self.w.fill_board(true, self.field.picked().as_bytes().to_vec()) },
            _ if (letter == 0x76 && m.ctrl && !m.alt) || (sign == 0xFF63 && m.shift) => {
                let (to, bell) = (self.pasted.0.clone(), self.bell.clone());
                self.later = Some(Vec::new());
                self.w.read_board(true, move |found| {
                    let _ = to.send(match found { Ok(Some((true, t))) => Some(String::from_utf8_lossy(&t).replace("\r\n", "\n")), _ => None });
                    bell.ring()
                })
            }
            _ => {
                let changes = matches!(sign, 0xFF08 | 0xFFFF | 0xFF9F) || (m.ctrl && matches!(letter, 0x79 | 0x7A));
                if (!changes || self.writing()) && self.field.key(sign, m, &mut self.draw, h) { return }
                if self.writing() && !m.ctrl && !m.logo && !text.is_empty() { self.field.put(text, true) }
            }
        }
    }
    fn spot(&self) -> Option<Spot> { self.areas.iter().rev().find(|a| a.0.has(self.at.0, self.at.1)).map(|a| a.1) }
    /// The letter under the pointer.
    fn letter(&mut self) -> usize { let h = self.hand(); let t = std::mem::take(&mut self.field.text); let i = self.draw.find(&t, h, self.at.0 - self.line.x, self.at.1 - self.line.y + self.scroll); self.field.text = t; i }

    fn event(&mut self, e: Event) {
        match e {
            Event::Close => self.closed = true,
            Event::Size | Event::Screen | Event::Focus(true) => self.dirty = true,
            Event::Focus(false) => { self.held = None; self.again.stop() }
            Event::Mods(m) => self.mods = m,
            Event::Move(x, y) => {
                self.at = (x as f32, y as f32);
                if self.down == Some(Spot::Text) { let i = self.letter(); self.field.go(i, true); self.dirty = true }
                let hot = self.spot();
                if hot != self.hot { self.hot = hot; self.dirty = true }
                self.w.cursor(match hot { Some(Spot::Text) => Shape::Text, Some(_) => Shape::Pointer, None => Shape::Default });
            }
            Event::Leave => { self.at = (-1.0, -1.0); self.hot = None; self.down = None; self.dirty = true }
            Event::Button { right: false, down: true } => {
                self.dirty = true;
                self.down = self.hot;
                match self.hot {
                    Some(Spot::Text) => {
                        let (i, now) = (self.letter(), Instant::now());
                        let twice = self.clicked.is_some_and(|c| c.1 == i && (now - c.0).as_millis() < 400);
                        self.clicked = Some((now, i));
                        if twice { let h = self.hand(); self.field.word(i, &mut self.draw, h); self.down = None } else { self.field.go(i, self.mods.shift) }
                    }
                    None => self.w.start_move(),
                    _ => {}
                }
            }
            Event::Button { right: false, down: false } => {
                self.dirty = true;
                let down = self.down.take();
                if down == self.hot { match down { Some(Spot::Cancel) => self.closed = true, Some(Spot::Send) => if let Some(l) = &mut self.later { l.push((Mods::default(), 0xFF0D, String::new(), false)) } else { self.send() }, _ => {} } }
            }
            Event::Key { code, sign, down: true } => {
                let text = self.w.way.typed.as_mut().and_then(|t| t.pop_front()).unwrap_or_default();
                self.key(sign, &text, false);
                // Those that hold something else down don't count again.
                let (rate, delay) = self.w.way.repeat;
                if rate > 0 && !(0xFFE1..=0xFFEE).contains(&sign) { self.held = Some((code, sign, text)); self.again.set(delay as u64) }
            }
            Event::Key { code, down: false, .. } => if self.held.as_ref().is_some_and(|h| h.0 == code) { self.held = None; self.again.stop() },
            _ => {}
        }
    }

    /// Lays it out, and draws it. Gives back how high it is.
    fn lay(&mut self) -> f32 {
        let (t, text) = (self.theme.clone(), self.theme.text);
        let (front, x) = (t.front(), self.s(16.0));
        let (w, gap, rtl) = (WIDTH - 2.0 * x, self.s(10.0), self.words.right_to_left);
        let side = |r: Rect| if rtl { rect(WIDTH - r.right(), r.y, r.w, r.h) } else { r };
        let mut y = x;
        let l = self.draw.label(&self.name, hand((text * 1.25).round(), front).bold().within(w).lines(1));
        let at = side(rect(x, y, if self.name.is_empty() { 0.0 } else { l.w }, l.h));
        self.draw.text(&l, at.x, at.y, 1.0);
        y += l.h + gap;
        if !self.message.is_empty() {
            let l = self.draw.label(&self.message, hand(text, front).within(w).lines(6));
            let at = side(rect(x, y, l.w, l.h));
            self.draw.text(&l, at.x, at.y, 0.75);
            y += l.h + gap;
        }
        // What is being written, as high as it needs to be.
        let (h, pad) = (self.hand(), self.s(8.0));
        let written = self.draw.high(&self.field.text, h);
        let high = written.min(self.s(144.0));
        let field = rect(x, y, w, high + 2.0 * pad);
        self.line = rect(x + pad, y + pad, w - 2.0 * pad, high);
        let caret = self.draw.caret(&self.field.text, h, self.field.at);
        self.scroll = self.scroll.min(caret.y).max(caret.y + caret.h - high).clamp(0.0, (written - high).max(0.0));
        let writing = self.writing();
        self.draw.shape(field, (front, 0.04), t.radius, Some(if writing { (t.accent(), 1.0, 1.0) } else { (front, 0.4, 1.0) }));
        self.areas = vec![(field, Spot::Text)];
        let (lx, ly) = (self.line.x, self.line.y - self.scroll);
        self.draw.layer(Some(rect(field.x + 1.0, self.line.y, field.w - 2.0, high)));
        let (a, b) = self.field.marked();
        if a != b { for r in self.draw.marked(&self.field.text, h, a, b) { self.draw.shape(rect(lx + r.x, ly + r.y, r.w, r.h), (t.accent(), 0.35), 0.0, None) } }
        if self.field.text.is_empty() {
            let l = self.draw.label(self.words.say(T("Message")), hand(text, front));
            let at = side(rect(lx, ly, l.w, l.h));
            self.draw.text(&l, at.x, at.y, 0.5);
        } else {
            let l = self.draw.part(&self.field.text, h, self.scroll, high);
            self.draw.text(&l, lx, ly, if writing { 1.0 } else { 0.6 });
        }
        let caret = if self.field.text.is_empty() && rtl { rect(self.line.w - 1.0, caret.y, 0.0, caret.h) } else { caret };
        if writing { self.draw.shape(rect(lx + caret.x - 0.5, ly + caret.y, 1.0, caret.h), (t.accent(), 1.0), 0.0, None) }
        self.draw.layer(None);
        y = field.bottom() + gap;

        // From the right: what can be done. On what is left, how it went.
        let mut right = x + w;
        let button = self.s(26.0);
        for (s, name, there) in [(Spot::Send, T("Send"), !matches!(self.step, Step::Gone | Step::Sent)), (Spot::Cancel, T("Cancel"), !matches!(self.step, Step::Sending | Step::Sent))] {
            if !there { continue }
            let able = s != Spot::Send || self.full();
            let (hot, down) = (able && self.hot == Some(s), able && self.down == Some(s) && self.hot == Some(s));
            let lit = s == Spot::Send && able;
            let l = self.draw.label(self.words.say(name), hand(text, if lit { t.on_accent() } else { front }));
            let r = side(rect(right - l.w - self.s(24.0), y, l.w + self.s(24.0), button));
            right -= r.w + self.s(8.0);
            let c = t.accent();
            if lit { self.draw.shape(r, (if down { c.map(|v| v * 0.8) } else if hot { c.map(|v| v + (1.0 - v) * 0.15) } else { c }, 1.0), t.radius, None) }
            else { self.draw.shape(r, (front, if down { 0.22 } else if hot { 0.12 } else { 0.04 }), t.radius, Some((front, if able { 0.4 } else { 0.2 }, 1.0))) }
            self.draw.text(&l, r.x + self.s(12.0), r.y + (r.h - l.h) / 2.0, if able { 1.0 } else { 0.5 });
            self.areas.push((r, s));
        }
        let words = match self.step {
            Step::Sending => T("Sending…"), Step::Sent => T("Sent by your iPhone."),
            Step::Failed => T("Your iPhone didn't confirm it. Check in Messages before sending it again."),
            Step::Gone => T("This message can't be answered from here any more."), _ => "",
        };
        let mut low = button;
        if !words.is_empty() {
            let l = self.draw.label(self.words.say(words), hand(text, front).within(right - x));
            let at = side(rect(x, y + ((button - l.h) / 2.0).max(0.0), l.w, l.h));
            self.draw.text(&l, at.x, at.y, 0.75);
            low = low.max(l.h);
        }
        y + low + x
    }

    fn show(&mut self) {
        for _ in 0..3 {
            let (scale, window) = (self.w.way.scale as f32 / 120.0, self.w.pixels());
            self.draw.spilled = false;
            self.draw.start(scale, window);
            let size = (WIDTH as i32, self.lay().ceil() as i32);
            if self.draw.spilled { self.draw.forget(); continue }
            if self.w.way.size == size { break }
            // The compositor goes by the limits.
            self.w.limits(size, size);
            self.w.resize(size);
        }
        self.draw_it();
        self.w.prepare(Some(&[[0, 0, self.w.way.size.0, self.w.way.size.1]]), window::OTHER);
        self.screen.show(&[]);
        self.dirty = false;
    }

    fn draw_it(&mut self) {
        let (w, h) = self.w.pixels();
        self.screen.resize(w, h);
        gl::fill(w, h, self.theme.back());
        self.draw.changes();
        self.draw.show(&[[0, 0, w, h]]);
    }

    fn turn_once(&mut self, end: Option<Instant>) -> Result<(), String> {
        while let Some(e) = self.w.way.events.pop_front() { self.event(e) }
        while let Ok(s) = self.said.try_recv() { self.hear(s) }
        while let Ok(t) = self.pasted.1.try_recv() { self.put(t) }
        let now = Instant::now();
        if self.leave.rings(now) { self.closed = true }
        if self.again.rings(now) && let Some((_, sign, text)) = self.held.clone() { self.key(sign, &text, true); self.again.set((1000 / self.w.way.repeat.0.max(1)) as u64) }
        if self.reread.rings(now) { (self.theme, self.words) = (Theme::read(&self.places, self.theme.radius), Words::read(&self.places)); self.draw.forget(); self.dirty = true }
        if self.closed { return Ok(()) }
        if self.dirty && !self.w.way.waiting { self.show() }
        if !self.w.way.events.is_empty() { return Ok(()) }
        let next = [self.leave, self.again, self.reread].iter().filter_map(|a| a.0).chain(end).min();
        let ready = self.w.wait(&[self.bell.fd(), self.watch.fd()], next.map(|t| t.saturating_duration_since(Instant::now())))?;
        if ready & 1 != 0 { self.bell.hush() }
        if ready & 2 != 0 && self.watch.read() { self.reread.set(80) }
        Ok(())
    }
    pub fn run(&mut self) -> Result<(), String> { while !self.closed { self.turn_once(None)? } Ok(()) }
}

#[cfg(test)]
#[path = "reply_tests.rs"]
mod tests;
