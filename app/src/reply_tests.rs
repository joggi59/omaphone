//! The window that answers a message, on an invisible desktop, with a service
//! that sends nothing to anybody.
use std::sync::{Arc, Mutex};

use super::*;
use crate::bench::{home, soon};

#[derive(Default)]
struct Wrote { texts: Vec<String>, works: bool }
struct Service(Arc<Mutex<Wrote>>);
#[zbus::interface(name = "org.omaphone.Notifications")]
impl Service {
    fn read(&self, card: u32) -> zbus::fdo::Result<(String, String)> { if card == 7 { Ok(("Barnaby".into(), "Tu viens &lt;ce soir&gt; ? On mange à 20 h, et il reste une place à table pour toi si tu veux.".into())) } else { Err(zbus::fdo::Error::Failed("gone".into())) } }
    async fn reply(&self, card: u32, text: String) -> bool { assert_eq!(card, 7); tokio::time::sleep(std::time::Duration::from_millis(150)).await; let mut w = self.0.lock().unwrap(); w.texts.push(text); w.works }
}
fn service() -> Arc<Mutex<Wrote>> {
    let (wrote, (up, ready)) = (Arc::new(Mutex::new(Wrote::default())), mpsc::channel());
    let shared = wrote.clone();
    std::thread::spawn(move || tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        let _bus = zbus::connection::Builder::session().unwrap().name(CARDS).unwrap().serve_at("/org/omaphone/Notifications", Service(shared)).unwrap().build().await.unwrap();
        up.send(()).unwrap();
        std::future::pending::<()>().await
    }));
    ready.recv().unwrap();
    wrote
}

impl Reply {
    fn wait(&mut self, ms: u64) { let end = soon(ms); while Instant::now() < end && !self.closed { self.turn_once(Some(end)).unwrap() } }
    fn press(&mut self, sign: u32, text: &str) {
        self.w.way.typed.as_mut().unwrap().push_back(text.into());
        self.event(Event::Key { code: 1, sign, down: true });
        self.event(Event::Key { code: 1, sign, down: false });
    }
    fn write(&mut self, text: &str) { for c in text.chars() { self.press(c as u32, &c.to_string()) } }
    fn with(&mut self, m: Mods, sign: u32) { self.event(Event::Mods(m)); self.press(sign, ""); self.event(Event::Mods(Mods::default())) }
    fn picture(&mut self, name: &str) { self.dirty = true; self.wait(60); self.draw_it(); crate::bench::save(self.w.pixels(), &home().join(format!("{name}.pam"))) }
    fn point(&mut self, x: f32, y: f32) { self.event(Event::Move(x as f64, y as f64)) }
    fn click(&mut self, x: f32, y: f32) { self.point(x, y); for down in [true, false] { self.event(Event::Button { right: false, down }) } }
    fn middle(&self, s: Spot) -> (f32, f32) { self.areas.iter().find(|a| a.1 == s).unwrap().0.middle() }
}
const CTRL: Mods = Mods { ctrl: true, shift: false, alt: false, logo: false };
const SHIFT: Mods = Mods { ctrl: false, shift: true, alt: false, logo: false };
const LEFT: u32 = 0xFF51; const UP: u32 = 0xFF52; const RIGHT: u32 = 0xFF53; const DOWN: u32 = 0xFF54;
const HOME: u32 = 0xFF50; const END: u32 = 0xFF57; const BACK: u32 = 0xFF08; const ENTER: u32 = 0xFF0D;

#[test]
#[ignore]
fn writing() {
    let wrote = service();
    let mut r = Reply::open(7, Pen::new("monospace")).unwrap();
    // The message is there from the first picture on.
    assert_eq!((r.step, r.name.as_str()), (Step::Ready, "Barnaby"));
    assert!(r.message.contains("<ce soir>"));
    r.wait(100);
    r.picture("reply");
    let low = r.w.way.size.1;
    r.write("Bonsoir à tous");
    assert_eq!(r.field.text, "Bonsoir à tous");
    // By letters, by words, to the ends.
    for _ in 0..4 { r.press(LEFT, "") }
    r.write("X");
    assert_eq!(r.field.text, "Bonsoir à Xtous");
    r.press(BACK, "");
    r.with(CTRL, LEFT);
    assert_eq!(&r.field.text[..r.field.at], "Bonsoir ");
    r.press(HOME, "");
    assert_eq!(r.field.at, 0);
    r.press(END, "");
    assert_eq!(r.field.at, r.field.text.len());
    r.with(CTRL, BACK);
    assert_eq!(r.field.text, "Bonsoir à ");
    // Undone, then done again.
    r.with(CTRL, 0x7A);
    assert_eq!(r.field.text, "Bonsoir à tous");
    r.with(Mods { ctrl: true, shift: true, ..CTRL }, 0x5A);
    assert_eq!(r.field.text, "Bonsoir à ");
    r.with(CTRL, 0x7A);
    // What is marked is replaced.
    r.with(SHIFT, HOME);
    assert_eq!(r.field.picked(), "Bonsoir à tous");
    r.picture("reply-marked");
    r.write("Oui");
    assert_eq!(r.field.text, "Oui");
    // It grows with the text, then the text slides in it.
    r.write(", je viens avec plaisir, et j'apporte le dessert : une tarte aux pommes, ou bien autre chose si tu préfères.");
    r.wait(120);
    assert!(r.w.way.size.1 > low, "{} {}", r.w.way.size.1, low);
    let at = r.field.at;
    r.press(UP, "");
    assert!(r.field.at < at && r.field.at > 40);
    r.press(DOWN, "");
    assert_eq!(r.field.at, at);
    r.press(LEFT, "");
    r.press(RIGHT, "");
    assert_eq!(r.field.at, at);
    r.picture("reply-long");
    for _ in 0..14 { r.event(Event::Mods(SHIFT)); r.press(ENTER, "\r"); r.event(Event::Mods(Mods::default())) }
    r.write("fin");
    r.wait(120);
    let most = r.w.way.size.1;
    assert!(r.scroll > 0.0 && most < low + 190, "{} {most} {low}", r.scroll);
    r.picture("reply-slid");
    assert!(wrote.lock().unwrap().texts.is_empty(), "nothing went before it was asked");
    // The mouse: the caret goes where it clicks, twice takes the word.
    r.with(CTRL, 0x61);
    r.press(BACK, "");
    r.write("un deux trois");
    r.wait(120);
    let (x, y) = (r.line.x, r.line.y + r.line.h / 2.0);
    let six = r.draw.caret("un deux trois", r.hand(), 5).x;
    r.click(x + six, y);
    assert_eq!(r.field.at, 5);
    r.click(x + six, y);
    assert_eq!(r.field.picked(), "deux");
    r.point(x, y);
    r.event(Event::Button { right: false, down: true });
    r.point(x + six, y);
    r.event(Event::Button { right: false, down: false });
    assert_eq!(r.field.picked(), "un de");
    // Copied, then pasted at the end.
    r.with(CTRL, 0x63);
    r.wait(150);
    r.press(END, "");
    r.with(CTRL, 0x76);
    // What is typed or sent before that is read comes after it.
    r.write("!");
    assert_eq!((r.field.text.as_str(), r.step), ("un deux trois", Step::Ready));
    r.wait(300);
    assert_eq!(r.field.text, "un deux troisun de!");
    r.press(BACK, "");
    // It can't be read: nothing is sent without it.
    r.later = Some(Vec::new());
    r.press(ENTER, "\r");
    let (x, y) = r.middle(Spot::Send);
    r.click(x, y);
    r.write("?");
    r.put(None);
    assert_eq!((r.field.text.as_str(), r.step), ("un deux troisun de?", Step::Ready));
    r.press(BACK, "");
    // Enter sends, once.
    r.press(ENTER, "\r");
    r.press(ENTER, "\r");
    assert_eq!(r.step, Step::Sending);
    r.wait(60);
    r.picture("reply-sending");
    r.wait(300);
    // It didn't work: it says so, and can be tried again.
    assert_eq!(r.step, Step::Failed);
    r.picture("reply-failed");
    wrote.lock().unwrap().works = true;
    let (x, y) = r.middle(Spot::Send);
    r.click(x, y);
    r.press(ENTER, "\r");
    r.wait(400);
    assert_eq!(r.step, Step::Sent);
    assert_eq!(wrote.lock().unwrap().texts, ["un deux troisun de"; 2]);
    r.picture("reply-sent");
    r.wait(1200);
    assert!(r.closed);
}

#[test]
#[ignore]
fn gone() {
    let wrote = service();
    let mut r = Reply::open(8, Pen::new("monospace")).unwrap();
    assert_eq!(r.step, Step::Gone);
    r.wait(80);
    r.write("trop tard");
    r.press(ENTER, "\r");
    assert_eq!(r.field.text, "");
    r.picture("reply-gone");
    let (x, y) = r.middle(Spot::Cancel);
    r.click(x, y);
    assert!(r.closed && wrote.lock().unwrap().texts.is_empty());
}
