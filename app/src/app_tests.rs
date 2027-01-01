//! The real window, with a fake iPhone, on an invisible desktop: see
//! tests/window.sh, which gives each of these a home and a bus of its own.
use std::{fs, time::Duration};

use super::*;
use crate::{bench::{read, set}, phone::Why};

impl App<'_> {
    /// What only touched the parts that changed must look as if all of it had
    /// been drawn. Notes how many pixels differ, by how much, and where.
    pub(super) fn prove(&mut self) {
        let (some, past) = (read(self.stage.window), self.paint.past.0.clone());
        self.paint.draw(&self.screen, &self.stage, &[], true, self.open, self.waves, &mut self.draw);
        self.paint.past.0 = past;
        let all = read(self.stage.window);
        let (w, h) = self.stage.window;
        let (mut count, mut most, mut b) = (0, 0, [w, h, 0, 0]);
        for (i, (p, q)) in some.chunks_exact(4).zip(all.chunks_exact(4)).enumerate() {
            let by = p.iter().zip(q).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            if by > 1 { let (x, y) = (i as i32 % w, h - 1 - i as i32 / w); count += 1; most = most.max(by); b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)] }
        }
        self.proved.push((count, most, b));
    }
}

struct Bench { app: App<'static>, home: PathBuf, read: usize, start: Instant }


impl Bench {
    /// `scene` is what the fake iPhone plays.
    fn new(scene: &str) -> Self { Self::with(scene, "") }
    fn with(scene: &str, settings: &str) -> Self {
        let home = crate::bench::home();
        set("FAKE_SCENE", scene);
        set("FAKE_ORDERS", home.join("orders"));
        set("FAKE_SECRET", home.join("secret"));
        fs::create_dir_all(home.join(".config/omaphone")).unwrap();
        fs::write(home.join(".config/omaphone/omaphone.conf"), format!("[General]\n{settings}")).unwrap();
        let (links, answer) = crate::start(None);
        assert!(matches!(answer.recv(), Ok(Ok(()))), "the bus is not its own");
        let links = Box::leak(Box::new(links));
        let _ = links.orders.send(Order::Start);
        let app = App::open(links, Pen::new("monospace"), None, (Passcode::Unknown, Cards::On)).unwrap();
        Self { app, home, read: 0, start: Instant::now() }
    }
    /// Closed, then opened again before the program ends.
    fn again(self) -> Self {
        let Self { mut app, home, read, start } = self;
        app.closed = true;
        let (links, known) = (app.links, app.run().unwrap());
        drop(app);
        for o in [Order::Quit, Order::Start] { let _ = links.orders.send(o); }
        Self { app: App::open(links, Pen::new("monospace"), None, known).unwrap(), home, read, start }
    }
    fn run(&mut self, ms: u64) { let end = Instant::now() + Duration::from_millis(ms); while Instant::now() < end { self.app.turn_once(Some(end)).unwrap() } }
    fn until(&mut self, what: &str, f: impl Fn(&App) -> bool) { let end = Instant::now() + Duration::from_secs(6); while !f(&self.app) { assert!(Instant::now() < end, "never: {what}"); self.app.turn_once(Some(Instant::now() + Duration::from_millis(20))).unwrap() } }
    fn opened(&mut self) { self.until("open", |a| a.open && a.arrival.gone >= 1.0); self.run(60); self.orders(); }

    fn go(&mut self, x: f32, y: f32) { self.app.event(Event::Move(x as f64, y as f64)) }
    fn out(&mut self) { self.app.event(Event::Leave) }
    fn down(&mut self) { self.app.event(Event::Button { right: false, down: true }) }
    fn up(&mut self) { self.app.event(Event::Button { right: false, down: false }) }
    fn click(&mut self, at: (f32, f32)) { self.go(at.0, at.1); self.run(20); self.down(); self.run(40); self.up(); self.run(20) }
    fn key(&mut self, code: u32, sign: u32) { for down in [true, false] { self.app.event(Event::Key { code, sign, down }) } self.run(20) }
    /// Two fingers. The touchpad has a clock of its own.
    fn slide(&mut self, by: Option<(f64, f64)>) { let at = self.start.elapsed().as_millis() as u32; self.app.event(Event::Slide { by, at }) }
    /// Three fingers, as a touchpad tells them.
    fn swipe(&mut self, x: f64, y: f64) { self.app.event(Event::Swipe(3)); for _ in 0..12 { self.app.event(Event::SwipeBy(x / 12.0, y / 12.0)); self.run(10) } self.app.event(Event::SwipeEnd); self.run(20) }

    /// What the iPhone was asked since the last time.
    /// The tests share one clipboard: what another one copies isn't told.
    fn orders(&mut self) -> Vec<String> { self.all_orders().into_iter().filter(|l| !l.starts_with("clip ") && !l.starts_with("copied")).collect() }
    fn all_orders(&mut self) -> Vec<String> {
        self.run(120);
        let all: Vec<String> = fs::read_to_string(self.home.join("orders")).unwrap_or_default().lines().map(str::to_owned).collect();
        let new = all[self.read..].iter().filter(|l| !l.starts_with("watched ")).cloned().collect();
        self.read = all.len();
        new
    }
    fn shot(&mut self, name: &str) { self.app.shot = Some(self.home.join(format!("{name}.pam"))); self.app.everything = true; self.app.dirty = true; self.until("a picture of it", |a| a.shot.is_none()) }

    /// Where a control is, once they are out.
    fn control(&mut self, a: Action) -> (f32, f32) {
        self.go(self.app.phone.middle().0, self.app.above / 2.0);
        self.run(400);
        assert!(self.app.island.open, "the controls never came");
        self.app.island.whereis(a, &self.app.view())
    }
    fn middle(&self) -> (f32, f32) { self.app.phone.middle() }
    fn settings(&self) -> Settings { Settings::read(&self.home.join(".config/omaphone/omaphone.conf")) }
}

const READY: &str = "screen 1320 2868,unlocked,state ready,picture";

#[test]
#[ignore]
fn controls() {
    let mut b = Bench::new(READY);
    b.opened();
    // Each one asks what it says.
    for (a, order) in [(Action::Lock, "b lock"), (Action::Home, "b home"), (Action::Apps, "open apps"), (Action::Center, "open notifications"), (Action::Turn, "turn left")] {
        let at = b.control(a);
        b.click(at);
        assert_eq!(b.orders(), [order], "{a:?}");
        // Upright again, as the app in front would have it.
        b.app.hear(News::Turned(0));
        b.app.quarters = 0;
        b.app.refused.stop();
        b.app.resting = false;
        b.run(500);
    }
    // The same from the keyboard, by where the keys are: a French one writes & é " ' there.
    let ctrl = |on| Event::Mods(Mods { ctrl: on, ..Default::default() });
    for (code, sign, order) in [(2, 0x26, "b home"), (3, 0xE9, "open apps"), (4, 0x22, "chord 227 44"), (5, 0x27, "open control")] {
        b.app.event(ctrl(true));
        b.key(code, sign);
        b.app.event(ctrl(false));
        assert_eq!(b.orders(), [order], "{code}");
    }
    // Without Ctrl, they are written as ever.
    b.key(3, 0xE9);
    assert_eq!(b.orders(), ["k 31 1", "k 31 0"]);
    // Pressed on one and let go on another, nothing happens.
    let (from, to) = (b.control(Action::Lock), b.control(Action::Home));
    b.go(from.0, from.1); b.down(); b.go(to.0, to.1); b.up();
    assert_eq!(b.orders(), [""; 0]);
    // What a button does shows up when the pointer stays on it.
    let at = b.control(Action::Turn);
    b.go(at.0, at.1);
    b.run(700);
    b.shot("controls");
    // The top of the iPhone's screen is all its own: its island, and the buttons beside it.
    b.out();
    b.run(1200);
    let (p, u) = (b.app.phone, b.app.unit);
    for x in [0.5, 0.12, 0.9] {
        b.go(p.x + p.w * x, p.y + 30.0 * u);
        b.run(400);
        assert!(!b.app.island.open, "{x}");
        b.click((p.x + p.w * x, p.y + 30.0 * u));
        let (o, y) = (b.orders(), 30.0 * u / p.h);
        assert!(o.len() == 2 && o[0] == format!("c {x:.5} {y:.5}") && o[1].starts_with("r "), "{x}: {o:?}");
    }
    // They come from above, or from its edge, and leave with the pointer, but not at once.
    for y in [2.0, b.app.above - 1.0, p.y - 1.0] {
        b.go(p.x + p.w / 2.0, y);
        b.run(300);
        assert!(b.app.island.open, "{y}");
        b.out();
        b.run(1200);
        assert!(!b.app.island.open, "{y}");
    }
    // Nothing that slides there gets to the iPhone, whose own panels hang from that edge.
    b.go(p.x + p.w / 2.0, b.app.above / 2.0);
    for _ in 0..8 { b.slide(Some((0.0, 12.0))); b.run(10) }
    b.slide(None);
    b.app.event(Event::Wheel(0.0, 1.0));
    b.app.event(Event::Pinch);
    b.app.event(Event::PinchBy { scale: 1.4, turn: 0.0 });
    b.app.event(Event::PinchEnd);
    assert_eq!(b.orders(), [""; 0]);
    b.run(300);
    assert!(b.app.island.open);
    b.go(b.middle().0, b.middle().1);
    b.run(300);
    assert!(b.app.island.open);
    b.run(600);
    assert!(!b.app.island.open);
    // A right click brings them there.
    let (x, y) = b.middle();
    b.go(x, y);
    b.app.event(Event::Button { right: true, down: true });
    b.app.event(Event::Button { right: true, down: false });
    b.run(300);
    assert!(b.app.island.open && b.app.island.covers(x, y, &b.app.view()));
    b.shot("called");
    assert_eq!(b.orders(), [""; 0], "none of this is for the iPhone");
    // The size goes by steps, and the picture with it.
    b.out();
    b.run(1500);
    let was = b.app.w.way.size;
    b.app.act(Action::Smaller);
    b.run(500);
    let now = b.app.w.way.size;
    assert!(now.1 < was.1 && b.app.length() == 720.0, "{was:?} -> {now:?}");
    assert_eq!(now, b.app.shape().window(720.0, false));
    b.run(800);
    assert_eq!(b.settings().height, 720.0);
    let at = b.control(Action::Close);
    b.click(at);
    assert!(b.app.closed);
}

/// On a small iPhone its buttons stay apart, and there is something left to hold the window by.
#[test]
#[ignore]
fn narrow_controls() {
    let mut b = Bench::new("screen 750 1334,unlocked,state ready,picture");
    b.opened();
    b.control(Action::Home);
    b.run(300);
    let all = [Action::Close, Action::Lock, Action::Home, Action::Apps, Action::Turn, Action::Bell, Action::Center, Action::Mute, Action::Settings].map(|a| b.app.island.whereis(a, &b.app.view()).0);
    let gaps: Vec<f32> = all.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(gaps.iter().all(|g| *g > 24.0) && gaps[4] > gaps[0] * 1.5, "{gaps:?}");
    b.shot("narrow_controls");
}

/// The slider of the iPhone's light is in none of the window's pictures. And the top isn't held back from what it is about.
#[test]
#[ignore]
fn bubbles() {
    let mut b = Bench::new("screen 1320 2868,unlocked,top 1.2,state ready,picture bubble,cue,picture plain,cue,top 1,picture bubble,cue,picture busy,cue,picture later,cue,top 1,picture bubble,cue,picture other,cue,picture plain,cue,top 0.6,picture bubble,cue,picture plain,cue,top 1,picture bubble");
    let cue = |b: &mut Bench, ms: u64| { use std::io::Write; fs::File::options().create(true).append(true).open(b.home.join("orders.cue")).unwrap().write_all(b"x").unwrap(); b.run(ms) };
    let reds = |b: &mut Bench| std::mem::take(b.app.reds.as_mut().unwrap());
    // What lies in the lower half, as it is drawn: yellow or white.
    let dot = |b: &mut Bench| { b.app.everything = true; b.app.dirty = true; b.app.shot = Some(b.home.join("dot.pam")); b.until("a look", |a| a.shot.is_none()); let [x, y, w, h] = b.app.stage.out(b.app.stage.picture); let all = fs::read(b.home.join("dot.pam")).unwrap(); let wide = b.app.stage.window.0; let at = all.len() - (wide * b.app.stage.window.1 * 4) as usize + (((y + h * 2060 / 2868) * wide + x + w / 2) * 4) as usize; if all[at + 2] < 90 { "yellow" } else { "white" } };
    b.app.reds = Some(Vec::new());
    // The iPhone is ready behind the screen of the arrival, which stays until the slider has left.
    let began = Instant::now();
    b.until("the picture", |a| a.picture && a.status == Status::Ready);
    b.run(700);
    assert!(!b.app.open, "it shows before the slider is gone");
    cue(&mut b, 0);
    b.opened();
    assert!((1000..2600).contains(&began.elapsed().as_millis()), "{:?}", began.elapsed());
    let r = reds(&mut b);
    assert!(r.len() > 5 && r.iter().all(|n| *n == 0), "{r:?}");

    // The light goes down again: the slider never shows, and all that lies below goes on.
    b.app.proves = true;
    cue(&mut b, 300);
    assert!(b.app.lid.on());
    assert_eq!(dot(&mut b), "white");
    cue(&mut b, 100);
    assert_eq!(dot(&mut b), "yellow");
    cue(&mut b, 100);
    b.until("the lid is lifted", |a| !a.lid.on());
    b.run(60);
    let r = reds(&mut b);
    assert!(r.len() > 3 && r.iter().all(|n| *n == 0), "{r:?}");

    // Another app opens meanwhile: it shows as it is, all of it.
    cue(&mut b, 200);
    assert!(b.app.lid.on() && reds(&mut b).iter().all(|n| *n == 0));
    cue(&mut b, 100);
    assert!(!b.app.lid.on() && *reds(&mut b).last().unwrap() > 1000);
    cue(&mut b, 1000);

    // One that stays longer than it should isn't hidden for ever.
    reds(&mut b);
    cue(&mut b, 400);
    assert!(reds(&mut b).iter().all(|n| *n == 0));
    b.run(400);
    assert!(!b.app.lid.on() && *reds(&mut b).last().unwrap() > 1000);
    cue(&mut b, 200);

    // A finger goes there: it has to see what it touches.
    cue(&mut b, 200);
    assert!(b.app.lid.on());
    let (x, y) = (b.middle().0, b.app.phone.y + b.app.phone.h * 0.1);
    b.click((x, y));
    // The fake iPhone reads what it is asked once all of its pictures are out.
    assert!(!b.app.lid.on() && b.orders().iter().any(|o| o.starts_with("c ")));
    let wrong: Vec<_> = b.app.proved.iter().filter(|p| p.0 > 0).collect();
    assert!(b.app.proved.len() > 5 && wrong.is_empty(), "{wrong:?}");
}

/// What is dropped on the window, from the card that shows while it is held there to what
/// became of it.
#[test]
#[ignore]
fn dropped() {
    let home = crate::bench::home();
    let (here, there) = (home.join("here"), home.join("there"));
    for d in [&here, &there] { fs::create_dir_all(d).unwrap() }
    set("FAKE_FILES", &there);
    set("FAKE_FILES_HOW", "slow 0.04");
    let mut b = Bench::new("screen 1320 2868,locks,pause 0.4,unlocked,state ready,picture");
    let file = |name: &str, holds: &[u8]| { let p = here.join(name); fs::write(&p, holds).unwrap(); p };
    let big: Vec<u8> = (0..4_000_000u32).map(|i| (i / 7) as u8).collect();
    let (a, c, photo) = (file("Contrat signé.pdf", &big), file("notes.txt", b"some"), file("une photo.jpg", b"\xff\xd8\xff one"));
    use files::Parcel as P;
    let ends = |a: &App| matches!(a.parcel.said(), Some(P::There { .. } | P::Not(_)));
    // Before the iPhone is there, it is kept for it.
    b.app.dropped(vec![c.clone()]);
    assert!(b.app.parcel.said() == Some(&P::Later) && b.app.w.way.drag.takes);
    b.opened();
    b.until("the first one", ends);
    assert_eq!(fs::read(there.join("notes.txt")).unwrap(), b"some");
    b.until("nothing more to say", |a| a.parcel.said().is_none());

    // Held over it: the card, on a darker iPhone. Away again, none of it is left.
    b.app.event(Event::Over(true));
    b.run(300);
    assert!(b.app.paint.dim > 0.5);
    b.shot("drop-over");
    b.app.event(Event::Over(false));
    b.run(300);
    assert_eq!(b.app.paint.dim, 0.0);

    // All of them, each where it belongs. The iPhone stays within reach meanwhile.
    b.app.proves = true;
    b.app.dropped(vec![a.clone(), photo.clone()]);
    b.until("half of it", |a| matches!(a.parcel.said(), Some(P::Goes(p)) if *p > 0.4));
    b.app.proves = false;
    b.shot("drop-goes");
    b.orders();
    b.click(b.middle());
    b.until("its end", ends);
    assert_eq!(b.app.parcel.said(), Some(&P::There { photos: 1, files: 1, folder: "Chrome".into() }));
    let o = b.orders();
    assert!(o[0].starts_with("c 0.50") && o.last().unwrap() == "photos public.jpeg:7", "{o:?}");
    assert!(fs::read(there.join("Contrat signé.pdf")).unwrap() == big);
    b.run(250);
    b.shot("drop-there");
    let wrong: Vec<_> = b.app.proved.iter().filter(|p| p.0 > 0).collect();
    assert!(!b.app.proved.is_empty() && wrong.is_empty(), "{wrong:?}");

    // Its cross stops it.
    b.app.dropped(vec![a.clone()]);
    b.until("some of it", |a| matches!(a.parcel.said(), Some(P::Goes(p)) if *p > 0.2));
    let cross = b.app.parcel.cross().middle();
    b.click(cross);
    b.until("its end", ends);
    assert!(matches!(b.app.parcel.said(), Some(P::Not(w)) if w.starts_with("Stopped")), "{:?}", b.app.parcel.said());
    assert_eq!(b.orders(), ["enough"], "no finger went to the iPhone");
    b.run(250);
    b.shot("drop-not");

    // Nothing of this computer; then a locked iPhone, which takes files as it is, and photos once it is open.
    b.app.dropped(vec![]);
    assert!(matches!(b.app.parcel.said(), Some(P::Not(w)) if w.starts_with("Only files")));
    let at = b.control(Action::Lock);
    b.click(at);
    b.until("locked", |a| a.locked);
    b.orders();
    b.app.dropped(vec![c, photo]);
    b.until("the photo waits", |a| a.parcel.said() == Some(&P::Waits));
    b.run(300);
    b.shot("drop-waits");
    assert!(there.join("notes (2).txt").exists() && b.orders().is_empty());
    // The iPhone leaves with it: that is said, and nothing more is taken.
    b.app.hear(News::Status(Status::Returning));
    assert!(b.app.parcel.said() == Some(&P::Not(files::LOST)) && !b.app.w.way.drag.takes);
}

#[test]
#[ignore]
fn fingers() {
    let mut b = Bench::new(READY);
    b.opened();
    let (x, y) = b.middle();
    b.click((x, y));
    let o = b.orders();
    assert!(o.len() >= 2 && o[0] == "c 0.50000 0.50000" && o.last().unwrap() == "r 0.50000 0.50000", "{o:?}");
    // Two fingers slide the page.
    b.go(x, y);
    for _ in 0..10 { b.slide(Some((0.0, -12.0))); b.run(10) }
    b.slide(None);
    b.run(60);
    let o = b.orders();
    // Longer than the glass is: another finger takes over where the pointer is.
    assert!(o[0].starts_with("c 0.50000 0.5") && o.iter().any(|l| l == "l 0.50000 0.03000 0.50000 0.50000") && o.iter().filter(|l| l.starts_with('r')).count() == 1 && o.last().unwrap().starts_with("r 0.50000 0."), "{o:?}");
    // Three go home, back and forth.
    b.swipe(0.0, -200.0);
    let o = b.orders();
    assert!(o[0] == "e bottom 0.50000 1.00000" && o.last().unwrap().starts_with("f bottom 0.50000 0."), "{o:?}");
    b.run(300);
    b.swipe(-200.0, 0.0);
    b.run(400);
    let back = b.orders();
    // Back is for the app to see: a finger like any other, from the very border.
    assert!(back[0] == "c 0.00400 0.50000" && back.last().unwrap() == "r 1.00000 0.50000" && back.iter().all(|l| !l.starts_with('e')), "{back:?}");
    // On the body, the side buttons.
    let (l, t) = (b.app.phone.x - 8.0 * b.app.unit, b.app.phone.y);
    let mut found = Vec::new();
    for i in 0..60 { let y = t + i as f32 * 8.0; let r = b.app.phone.right() + 8.0 * b.app.unit; for x in [l, r] { if let Where::Side(n) = b.app.at(x, y, &b.app.view()) && !found.iter().any(|f: &(usize, f32, f32)| f.0 == n) { found.push((n, x, y + 6.0)) } } }
    assert_eq!(found.len(), 5, "{found:?}");
    for (n, x, y) in found {
        b.go(x, y); b.run(20); b.down(); b.run(100);
        assert_eq!(b.app.paint.pressed[n], 1.0, "{n} goes in, at {x} {y}: {:?} {:?} {:?}", b.app.grab, b.app.at(x, y, &b.app.view()), b.app.phone);
        if n == 1 { b.shot("pressed") }
        b.up(); b.run(100);
        assert_eq!(b.app.paint.pressed[n], 0.0);
        let o = b.orders();
        match SIDES[n] { Action::VolumeUp => assert_eq!(o, ["b volup"]), Action::VolumeDown => assert_eq!(o, ["b voldown"]), Action::Lock => { assert_eq!(o, ["b lock"]); b.app.resting = false } Action::Camera => assert_eq!(o, ["open com.apple.camera"]), _ => { assert!(b.app.sheet.shown); b.key(1, 0xFF1B); } }
    }
    // Its sound is heard here: they change that one, and leave the iPhone's alone.
    b.app.apply(Do::Volume(0.5)); b.app.hear(News::Here(true)); b.orders();
    b.app.act(Action::VolumeUp); b.app.act(Action::VolumeUp); b.app.act(Action::VolumeDown);
    assert_eq!((b.app.settings.loud(), b.orders()), (0.5625, Vec::<String>::new()));
    b.app.hear(News::Here(false)); b.app.act(Action::VolumeDown);
    assert_eq!((b.app.settings.loud(), b.orders()), (0.5625, vec!["b voldown".to_string()]));
}

#[test]
#[ignore]
fn typing() {
    let mut b = Bench::new(READY);
    b.opened();
    b.key(30, 0x61);
    assert_eq!(b.orders(), ["k 4 1", "k 4 0"]);
    // What stays down is let go when the keyboard goes elsewhere.
    b.app.event(Event::Key { code: 42, sign: 0xFFE1, down: true });
    b.app.event(Event::Focus(false));
    assert_eq!(b.orders(), ["k 225 1", "k 225 0", "pull"]);
    b.app.event(Event::Focus(true));
    // The window's own keys aren't for the iPhone.
    b.app.event(Event::Mods(crate::window::Mods { ctrl: true, ..Default::default() }));
    b.key(12, 0x2D);
    b.app.event(Event::Mods(Default::default()));
    b.run(400);
    assert_eq!(b.orders(), [""; 0]);
    assert_eq!(b.app.length(), 720.0);
    // Pasted: what the computer holds goes along. What comes from here isn't told again.
    b.all_orders();
    b.app.w.fill_board(true, "café".into());
    b.run(200);
    assert_eq!(b.all_orders(), [""; 0]);
    b.app.event(Event::Mods(crate::window::Mods { ctrl: true, ..Default::default() }));
    b.key(47, 0x76);
    b.app.event(Event::Mods(Default::default()));
    b.run(300);
    assert_eq!(b.orders(), ["paste t 636166c3a9 25"]);
    // Omarchy's Super+C, Super+X and Super+A come with a Ctrl that nobody pressed: they
    // are no letters, which would take the place of what is marked there.
    for (code, sign, asks) in [(46, 0x63, "chord 227 6"), (45, 0x78, "chord 227 27"), (16, 0x61, "chord 227 20")] {
        b.app.event(Event::Mods(crate::window::Mods { ctrl: true, ..Default::default() }));
        b.app.event(Event::Key { code, sign, down: true });
        b.app.event(Event::Mods(crate::window::Mods { logo: true, ..Default::default() }));
        b.run(50);
        b.app.event(Event::Key { code, sign, down: false });
        b.app.event(Event::Mods(Default::default()));
        b.run(450);
        assert_eq!(b.orders(), if sign == 0x61 { vec![asks] } else { vec![asks, "pull"] });
    }
    // By hand, with Ctrl, or as on a Mac. A word at a time is that there too, not a line.
    for (mods, code, sign, asks) in [((true, false, false), 46, 0x63, "chord 227 6"), ((false, false, true), 44, 0x7A, "chord 227 29"), ((true, false, false), 14, 0xFF08, "chord 226 42"), ((true, true, false), 105, 0xFF51, "chord 226 80"), ((false, false, true), 14, 0xFF08, "chord 227 42")] {
        b.app.event(Event::Key { code: 29, sign: 0xFFE3, down: true });
        b.app.event(Event::Mods(crate::window::Mods { ctrl: mods.0, shift: mods.1, alt: false, logo: mods.2 }));
        b.key(code, sign);
        b.app.event(Event::Key { code: 29, sign: 0xFFE3, down: false });
        b.app.event(Event::Mods(Default::default()));
        assert_eq!(b.orders().into_iter().filter(|o| o != "pull").collect::<Vec<_>>(), [asks]);
    }
    b.run(400);
    b.orders();
    // A digit typed by hand on its lock screen, which opens before it is let go.
    b.app.hear(News::Locked(true));
    b.app.event(Event::Key { code: 2, sign: 0x31, down: true });
    assert_eq!(b.orders().last().unwrap(), "k 89 1");
    b.app.hear(News::Locked(false));
    b.app.event(Event::Key { code: 2, sign: 0x31, down: false });
    b.key(2, 0x31);
    assert_eq!(b.orders(), ["k 89 0", "k 30 1", "k 30 0"]);
    // What is copied here while it is locked is there once it is open, and only once. A
    // window that shares nothing says nothing.
    b.run(100);
    let copies = |b: &mut Bench| b.all_orders().into_iter().filter(|o| o.starts_with("copied")).collect::<Vec<_>>();
    copies(&mut b);
    b.app.hear(News::Locked(true));
    b.app.event(Event::Copied);
    assert_eq!(copies(&mut b), [""; 0]);
    b.app.hear(News::Locked(false));
    assert_eq!(copies(&mut b), ["copied 636166c3a9"]);
    b.app.hear(News::Locked(true)); b.app.hear(News::Locked(false));
    assert_eq!(copies(&mut b), [""; 0]);
    b.app.apply(crate::ui::Do::Clipboard(false));
    b.app.event(Event::Copied);
    assert_eq!(copies(&mut b), [""; 0]);
    b.app.apply(crate::ui::Do::Clipboard(true));
    assert_eq!(copies(&mut b), ["copied 636166c3a9"]);
    // Those that close it are still held when it goes.
    b.app.event(Event::Key { code: 42, sign: 0xFFE1, down: true });
    b.app.event(Event::Mods(crate::window::Mods { ctrl: true, ..Default::default() }));
    b.app.event(Event::Key { code: 16, sign: 0x71, down: true });
    assert!(b.app.closed);
    b.app.run().unwrap();
    let o = b.orders();
    assert!(o.len() == 2 && o[0].ends_with(" 1") && o[1] == o[0].replace(" 1", " 0"), "{o:?}");
}

#[test]
#[ignore]
fn settings() {
    let mut b = Bench::new(READY);
    b.opened();
    // Three fingers down bring them, and they follow the hand.
    b.app.event(Event::Swipe(3));
    for _ in 0..8 { b.app.event(Event::SwipeBy(0.0, 12.0)); b.run(10) }
    let half = b.app.sheet.amount(Instant::now());
    assert!(half > 0.05 && half < 1.0, "{half}");
    b.shot("pulled");
    for _ in 0..16 { b.app.event(Event::SwipeBy(0.0, 14.0)); b.run(10) }
    b.app.event(Event::SwipeEnd);
    b.run(300);
    assert!(b.app.sheet.shown && b.app.sheet.amount(Instant::now()) == 1.0);
    b.run(200);
    b.shot("settings");
    // The sound's slider.
    let v = b.app.sheet.whereis("sound").unwrap();
    b.go(v.x + v.w * 0.5, v.y + v.h / 2.0); b.run(20); b.down(); b.run(20); b.go(v.x + v.w * 0.3, v.y + v.h / 2.0); b.run(20); b.up();
    let volume = b.app.settings.volume;
    assert!((volume - 0.28).abs() < 0.05, "{volume}");
    // The iPhone's light goes along with the hand, each step told once.
    let v = b.app.sheet.whereis("light").unwrap();
    b.go(v.x + v.w * 0.1, v.y + v.h / 2.0); b.run(20); b.down(); for i in 0..10 { b.go(v.x + v.w * (0.1 + 0.04 * i as f32), v.y + v.h / 2.0); b.run(10) } b.up();
    let o = b.orders();
    let told: Vec<u8> = o.iter().map(|l| l.strip_prefix("light ").unwrap().parse().unwrap()).collect();
    assert!(told.len() > 4 && told.windows(2).all(|t| t[0] < t[1]) && *told.last().unwrap() == b.app.settings.light, "{told:?}");
    // A hand that leaves the window keeps what it had reached. A second finger
    // on the touchpad makes it the other button, which changes nothing.
    let on = |part: f32| (v.x + 7.0 + part * (v.w - 14.0), v.y + v.h / 2.0);
    b.go(on(0.2).0, on(0.2).1); b.run(20); b.down(); b.go(on(1.0).0 + 9.0, on(1.0).1); b.app.event(Event::Leave); b.run(20);
    assert_eq!(b.app.settings.light, 16);
    b.go(on(0.5).0, on(0.5).1); b.run(20);
    assert_eq!((b.app.settings.light, b.orders().last().unwrap().as_str()), (16, "light 16"));
    b.app.event(Event::Button { right: true, down: true }); b.go(on(0.0).0, on(0.0).1); b.app.event(Event::Button { right: true, down: false }); b.run(20);
    assert_eq!((b.app.settings.light, b.orders().last().unwrap().as_str()), (0, "light 0"));
    // Two fingers across its line, and the arrow keys: a step at a time.
    for _ in 0..4 { b.slide(Some((10.0, 0.0))); b.run(8) }
    b.slide(None);
    b.run(20);
    assert!((3..6).contains(&b.app.settings.light), "{}", b.app.settings.light);
    let light = b.app.settings.light;
    b.key(105, 0xFF51);
    assert_eq!((b.app.settings.light, b.orders().last().unwrap().clone()), (light - 1, format!("light {}", light - 1)));
    // How fast it follows the touchpad, by tenths, and at once.
    let v = b.app.sheet.whereis("speed").unwrap();
    b.go(v.x + v.w * 0.7, v.y + v.h / 2.0); b.run(20); b.down(); b.run(20); b.up();
    let speed = b.app.settings.speed;
    assert!((1.4..1.8).contains(&speed) && (speed * 10.0 - (speed * 10.0).round()).abs() < 1e-4 && b.app.glass.speed == speed, "{speed}");
    b.run(100);
    b.shot("speed");
    // A click on a line sets what it holds.
    let r = b.app.sheet.whereis("clipboard").unwrap();
    b.click((r.x + 30.0, r.y + r.h / 2.0));
    assert!(!b.app.settings.clipboard);
    b.run(700);
    assert!(!b.settings().clipboard && b.settings().light == b.app.settings.light && b.settings().speed == speed);
    // The iPhone's body, then none: its screen keeps its size.
    let screen = b.app.phone.h;
    let r = b.app.sheet.whereis("orange").unwrap();
    b.click(r.middle());
    b.run(200);
    b.shot("orange");
    assert_eq!(b.app.settings.frame, "orange");
    let r = b.app.sheet.whereis("none").unwrap();
    b.click(r.middle());
    b.run(600);
    assert!((b.app.phone.h - screen).abs() < 2.0, "{} {}", b.app.phone.h, screen);
    b.shot("bare");
    // The arrow keys go from line to line, and change them.
    b.key(108, 0xFF54);
    b.key(106, 0xFF53);
    assert!(b.orders().is_empty());
    // Two fingers up put it away.
    let f = b.app.sheet.whereis("sound").unwrap();
    b.go(f.x + f.w / 2.0, f.y);
    for _ in 0..12 { b.slide(Some((0.0, -20.0))); b.run(8) }
    b.slide(None);
    b.run(300);
    assert!(!b.app.sheet.shown);
    assert!(b.orders().is_empty(), "nothing of it was for the iPhone");
}

#[test]
#[ignore]
fn bell() {
    let mut b = Bench::new(READY);
    b.opened();
    let at = b.control(Action::Bell);
    b.click(at);
    b.run(500);
    assert!(b.app.sheet.shown);
    // Its own two lines, and nothing else.
    for (name, there) in [("cards", true), ("modes", true), ("sound", false), ("clipboard", false), ("unlock", false)] { assert_eq!(b.app.sheet.whereis(name).is_some(), there, "{name}") }
    b.shot("bell");
    // Below the first one, why nothing comes, when nothing does.
    let mut at = b.app.sheet.whereis("modes").unwrap().y;
    for (c, name) in [(Cards::Waiting, "bell-waiting"), (Cards::Refused, "bell-refused")] {
        b.app.hear(News::Cards(c));
        b.run(100);
        let now = b.app.sheet.whereis("modes").unwrap().y;
        assert!(now > at + 8.0, "{c:?}: {at} {now}");
        at = now;
        b.shot(name);
    }
    b.app.hear(News::Cards(Cards::On));
    b.run(100);
    let was = b.app.cards;
    let r = b.app.sheet.whereis("cards").unwrap();
    b.click(r.middle());
    assert!(b.app.cards != was && b.app.sheet.shown);
    // The gear brings the rest, and the bell its part again.
    let at = b.control(Action::Settings);
    b.click(at);
    b.run(300);
    assert!(b.app.sheet.shown && b.app.sheet.whereis("sound").is_some() && b.app.sheet.whereis("modes").is_some());
    let at = b.control(Action::Bell);
    b.click(at);
    b.run(300);
    assert_eq!(b.orders(), [""; 0]);
    // The iPhone's own list takes its place.
    let r = b.app.sheet.whereis("modes").unwrap();
    b.click(r.middle());
    b.run(300);
    assert!(!b.app.sheet.shown);
    assert_eq!(b.orders(), ["open focus"]);
    // It said that it couldn't find it.
    b.app.hear(News::Say("Hold Focus to choose a mode."));
    b.out();
    b.run(300);
    b.shot("byhand");
    // Asked for while the iPhone is locked, it waits.
    b.app.hear(News::Locked(true));
    b.app.apply(Do::Modes);
    assert_eq!(b.orders(), [""; 0]);
    b.app.hear(News::Locked(false));
    assert_eq!(b.orders(), ["open focus"]);
}

#[test]
#[ignore]
fn turning() {
    let mut b = Bench::new(READY);
    b.opened();
    let was = b.app.length();
    let at = b.control(Action::Turn);
    b.click(at);
    b.until("lying down", |a| a.turned());
    b.run(600);
    assert_eq!(b.app.w.way.size, b.app.shape().window(was, true));
    b.shot("lying");
    let (x, y) = b.middle();
    b.orders();
    b.click((x + b.app.phone.w / 4.0, y));
    let o = b.orders();
    // A quarter to the left: what is on the right there is on top or below on
    // the upright iPhone.
    assert!(o[0] == "c 0.50000 0.25000" || o[0] == "c 0.50000 0.75000", "{o:?}");
    b.control(Action::Turn);
    b.run(700);
    b.shot("lying-controls");
    b.key(59, 0xFFBE);
    b.run(400);
    b.shot("lying-settings");
}

/// Only what changes is drawn, and yet nothing is missing: over a moving
/// picture, with the controls and the settings coming and going, upright and
/// lying down.
#[test]
#[ignore]
fn nothing_missing() { whole_at_each_step("") }
/// The same when the iPhone sends all of its colours.
#[test]
#[ignore]
fn nothing_missing_in_full_colour() { set("FAKE_STREAM", std::env::var("FAKE_FINE").unwrap()); whole_at_each_step("") }
/// And when it is asked for otherwise on the way: it has another size and other
/// colours from one picture to the next.
#[test]
#[ignore]
fn nothing_missing_as_it_changes() { set("FAKE_STREAM", std::env::var("FAKE_BOTH").unwrap()); whole_at_each_step("") }
/// And when it comes in the window's size, which the iPhone tells before there is any picture.
#[test]
#[ignore]
fn nothing_missing_in_the_windows_size() { set("FAKE_STREAM", std::env::var("FAKE_SMALL").unwrap()); whole_at_each_step("sized 688 1488,pause 0.5,") }
fn whole_at_each_step(first: &str) {
    let mut b = Bench::new(&format!("state searching,color 9,screen 1320 2868,{first}unlocked,state ready,play 9"));
    b.app.proves = true;
    b.until("the picture", |a| a.open && a.arrival.gone >= 1.0);
    let phases: [(&str, &dyn Fn(&mut Bench)); 7] = [
        ("still controls away", &|b| b.run(400)),
        ("the controls", &|b| { let at = b.control(Action::Home); b.go(at.0, at.1); b.run(700) }),
        ("the settings", &|b| { b.key(59, 0xFFBE); b.run(300); let r = b.app.sheet.whereis("sound").unwrap(); b.go(r.x + 60.0, r.y + 5.0); b.down(); for i in 0..8 { b.go(r.x + 60.0 + 9.0 * i as f32, r.y + 5.0); b.run(12) } b.up() }),
        ("all of it leaving", &|b| { b.key(1, 0xFF1B); b.out(); b.run(1200) }),
        ("standing still, then back", &|b| { b.app.hear(News::Live(false)); b.run(1300); b.app.hear(News::Live(true)); b.run(500) }),
        ("lying down", &|b| { b.app.hear(News::Turned(3)); b.run(500); let at = b.control(Action::Home); b.go(at.0, at.1); b.run(600); b.key(59, 0xFFBE); b.run(400) }),
        ("the other way up", &|b| { b.app.hear(News::Turned(1)); b.run(500); b.key(1, 0xFF1B); b.out(); b.run(1000) }),
    ];
    for (name, f) in phases {
        b.app.proved.clear();
        f(&mut b);
        let bad: Vec<_> = b.app.proved.iter().filter(|p| p.0 > 0).collect();
        println!("{name}: {} pictures, {} not whole", b.app.proved.len(), bad.len());
        assert!(b.app.proved.len() > 5, "{name}: too few pictures");
        assert!(bad.is_empty(), "{name}: {:?}", &bad[..bad.len().min(6)]);
    }
}

/// The chip reads each picture where the processor writes it, and gets a copy where it can't:
/// nobody sees which. Nor does one ever show through another, though they all have the same place.
#[test]
#[ignore]
fn shared_or_copied() {
    let mut b = Bench::new(READY);
    b.opened();
    for name in ["FAKE_FINE", "FAKE_STREAM"] {
        let (mut d, mut copied, mut pictures) = (crate::decoder::Decoder::new().unwrap(), Paint::new(), 0);
        copied.screen(b.app.pixels);
        for data in crate::hevc::tests::cut(&fs::read(std::env::var(name).unwrap()).unwrap()) {
            let crate::decoder::Out::New(p, changed) = d.push(data) else { continue };
            let (stage, screen, mut seen) = (b.app.stage, &b.app.screen, Vec::new());
            for (paint, copies) in [(&mut b.app.paint, false), (&mut copied, true)] {
                if copies { set("OMAPHONE_COPIES", "1") } else { unsafe { std::env::remove_var("OMAPHONE_COPIES") } }
                paint.take(&p, &changed);
                // As often as it takes for one to come upon the drawing of the one before.
                for _ in 0..3 { paint.draw(screen, &stage, &[], true, true, None, &mut b.app.draw); }
                if !copies { paint.take(&p, &changed); paint.draw(screen, &stage, &[], true, true, None, &mut b.app.draw); }
                assert_eq!(paint.shared(), !copies, "{name}");
                seen.push(read(stage.window));
            }
            let off = seen[0].iter().zip(&seen[1]).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(off <= 1, "{name}, picture {pictures}: {off} apart");
            pictures += 1;
        }
        assert!(pictures > 60, "{name}: {pictures}");
    }
}

/// With half of their detail, the colours are nearly what they are with all of it,
/// and each in its place.
#[test]
#[ignore]
fn colours() {
    let mut b = Bench::new("screen 1320 2868,unlocked,state ready,picture whole,pause 3.5,picture half,pause 1.5,picture whole");
    b.opened();
    b.app.proves = true;
    let look = |b: &mut Bench, half: bool| {
        b.until("the picture", |a| a.paint.half() == half);
        b.run(200);
        b.shot(if half { "half" } else { "whole" });
        read_back(&b.home.join(if half { "half.pam" } else { "whole.pam" }), b.app.stage.window.0 as usize, b.app.stage.out(b.app.stage.picture))
    };
    let (whole, half, again) = (look(&mut b, false), look(&mut b, true), look(&mut b, false));
    assert_eq!(whole, again);
    // How far apart, light and colours: in decibels, more is closer.
    let near = |f: &dyn Fn(&[u8]) -> f64| { let sum: f64 = whole.chunks_exact(4).zip(half.chunks_exact(4)).map(|(p, q)| (f(p) - f(q)).powi(2)).sum(); 10.0 * (65025.0 * (whole.len() / 4) as f64 / sum).log10() };
    let light = |p: &[u8]| 0.2126 * p[0] as f64 + 0.7152 * p[1] as f64 + 0.0722 * p[2] as f64;
    let (y, u, v) = (near(&light), near(&|p| (p[2] as f64 - light(p)) / 1.8556), near(&|p| (p[0] as f64 - light(p)) / 1.5748));
    println!("light {y:.1} dB, colours {u:.1} and {v:.1}");
    assert!(y > 50.0 && u > 34.0 && v > 32.0, "{y:.1} {u:.1} {v:.1}");
}
/// What a shot shows of the iPhone's picture, without its rounded corners.
fn read_back(path: &std::path::Path, wide: usize, picture: Box4) -> Vec<u8> {
    let file = fs::read(path).unwrap();
    let dots = &file[file.windows(7).position(|w| w == b"ENDHDR\n").unwrap() + 7..];
    let [x, y, w, h] = picture.map(|v| v as usize);
    (y + 200..y + h - 200).flat_map(|r| dots[(r * wide + x) * 4..][..w * 4].to_vec()).collect()
}

/// What the network brings unevenly stays on the screen for as long as it did on
/// the iPhone.
#[test]
#[ignore]
fn evenly() {
    set("FAKE_ROUGH", "7");
    let mut b = Bench::new("state searching,color 9,screen 1320 2868,unlocked,state ready,play 30");
    b.until("the picture", |a| a.open && a.arrival.gone >= 1.0);
    b.run(1500);
    let turns = |ns: pace::Ns| (ns as f64 * 120.0 / 1e9).round();
    // Whatever else the computer does disturbs it: one good round out of four will do.
    for left in (0..4).rev() {
        b.app.seen.clear();
        b.run(5000);
        let steps: Vec<f64> = b.app.seen.windows(2).map(|w| turns(w[1].1 - w[0].1) - turns(w[1].0 - w[0].0)).collect();
        let (right, unseen) = (steps.iter().filter(|s| **s == 0.0).count() * 100 / steps.len(), b.app.seen.windows(2).filter(|w| turns(w[1].0 - w[0].0) != 2.0).count());
        println!("{} pictures, {right} % as long as they should, {unseen} missing", steps.len());
        if steps.len() > 250 && right >= 90 && unseen < 4 { break }
        assert!(left > 0, "{steps:?}");
    }
}

#[test]
#[ignore]
fn locked() {
    let mut b = Bench::new("screen 1320 2868,locked,state ready,picture,unlocks");
    b.until("the question", |a| a.sheet.amount(Instant::now()) == 1.0);
    b.run(200);
    b.shot("passcode");
    for d in [2, 3, 4, 5] { b.key(d, 0x30 + d - 1) }
    b.run(60);
    b.shot("passcode-typed");
    b.key(28, 0xFF0D);
    b.opened();
    // It reached the keyring, and no argument shows it.
    assert_eq!(fs::read_to_string(b.home.join("secret")).unwrap(), "1234");
    assert!(!fs::read_to_string(b.home.join("secret.arguments")).unwrap().contains("1234"));
}

/// iOS asks for the passcode in an app: one click, or two keys, and it is there.
#[test]
#[ignore]
fn asked_in_an_app() {
    fs::write(crate::bench::home().join("secret"), "1234").unwrap();
    let mut b = Bench::new(&format!("{READY},pause 1,asks passcode"));
    b.opened();
    assert!(!b.app.offer.on);
    b.until("the button", |a| a.offer.on && !a.offer.moving(Instant::now()) && a.offer.button().w > 0.0);
    b.shot("passcode-offered");
    b.all_orders();
    let at = b.app.offer.button().middle();
    b.click(at);
    b.until("the passcode", |_| fs::read_to_string(crate::bench::home().join("orders")).is_ok_and(|o| o.contains("fill")));
    b.run(300);
    assert_eq!(b.all_orders(), ["fill 1234"], "and the click isn't the iPhone's");
    assert!(!b.app.offer.on, "it is offered once");
    // The keys do it too, and never reach the iPhone.
    b.app.event(Event::Mods(crate::window::Mods { ctrl: true, ..Default::default() }));
    b.key(28, 0xFF0D);
    b.app.event(Event::Mods(Default::default()));
    b.run(500);
    assert_eq!(b.all_orders(), ["fill 1234"]);
    // It isn't in the way of a locked iPhone.
    b.app.hear(News::Prompt(true));
    b.app.hear(News::Locked(true));
    assert!(!b.app.offer.on);
}

/// Without a saved passcode there is nothing to type.
#[test]
#[ignore]
fn asked_for_what_isn_t_saved() {
    let mut b = Bench::new(&format!("{READY},pause 1,asks passcode"));
    b.opened();
    b.until("the button", |a| a.offer.on && a.offer.button().w > 0.0);
    let at = b.app.offer.button().middle();
    b.click(at);
    b.until("the answer", |a| a.passcode == Passcode::No);
    b.run(300);
    assert!(b.all_orders().iter().all(|o| !o.starts_with("fill")));
}

/// Something isn't up yet on the iPhone: it is tried again, but not for ever.
#[test]
#[ignore]
fn a_start_that_fails() {
    let never = "state searching,state connecting,exit";
    let mut b = Bench::new(&format!("{never}|{never}|{READY},pause 1,exit|{never}"));
    b.opened();
    b.until("the failure", |a| a.status == Status::Failed(crate::phone::Why::Closed));
    let starts = || fs::read_to_string(b.home.join("orders.starts")).unwrap().len();
    assert_eq!(starts(), 3, "one that ends isn't started again");
    b.app.send(Order::Start);
    b.until("a new try", |a| !matches!(a.status, Status::Failed(_)));
    b.until("the failure again", |a| matches!(a.status, Status::Failed(_)));
    assert_eq!(fs::read_to_string(b.home.join("orders.starts")).unwrap().len(), 7);
}

/// Locked from here, then opened from here.
#[test]
#[ignore]
fn locked_again() {
    fs::write(crate::bench::home().join("secret"), "1234").unwrap();
    let mut b = Bench::new("screen 1320 2868,locks,unlocks,wakes 0.6,locked,state ready,picture");
    b.opened();
    b.read = 0;
    // The passcode doesn't wait for what is copied to be shared.
    assert_eq!(b.all_orders().into_iter().filter(|o| !o.starts_with("light ")).collect::<Vec<_>>(), ["p 1234", "clip 1"]);
    let at = b.control(Action::Lock);
    b.click(at);
    b.until("locked", |a| a.locked && !a.open);
    assert_eq!(b.all_orders(), ["b lock"]);
    // However often it is clicked, it is woken once.
    let at = b.middle();
    b.click(at);
    b.click(at);
    b.run(200);
    b.click(at);
    b.until("open again", |a| a.open);
    b.run(700);
    assert_eq!(b.all_orders(), ["w", "p 1234", "clip 1"]);
}

/// After an update of iOS, a locked iPhone keeps its answer: the window says what to do.
#[test]
#[ignore]
fn kept_waiting() {
    let mut b = Bench::new("state searching,pause 0.2,state preparing,pause 0.4,state held,pause 0.8,error image,exit");
    let says = |b: &Bench| crate::ui::Arrival::words(&b.app.view());
    b.until("it is prepared", |a| a.status == Status::Preparing);
    b.until("it keeps its answer", |a| a.status == Status::Held);
    assert_eq!(says(&b), "Unlock your iPhone and leave its screen on, so that it can finish…");
    b.run(500);
    b.shot("kept_waiting");
    // It isn't tried again by itself, which would send all of it once more.
    b.until("given up", |a| matches!(a.status, Status::Failed(_)));
    assert!(says(&b).starts_with("Your iPhone didn't take the developer image."));
    b.run(600);
    b.shot("not_taken");
    let r = b.app.arrival.button();
    b.click(r.middle());
    b.until("another try", |a| a.status == Status::Searching);
}

/// Whoever used it by hand put it down, and it got locked: nothing opens it, and that is
/// what the window says. While it is really being opened, it says that.
#[test]
#[ignore]
fn locked_by_itself() {
    fs::write(crate::bench::home().join("secret"), "1234").unwrap();
    let mut b = Bench::new("screen 1320 2868,locks,unlocks,wakes 0.6,locked,state ready,picture");
    let says = |b: &Bench| crate::ui::Arrival::words(&b.app.view());
    // Found locked, it is opened at once: it never waits for a click.
    b.until("open", |a| { assert!(!a.resting); a.open });
    // Its own button, which the window knows nothing of.
    b.app.send(Order::Press(Button::Lock));
    b.until("locked", |a| a.locked && !a.open);
    assert_eq!(says(&b), "Paused: your iPhone is locked.");
    // Nothing turns meanwhile, which would never end.
    b.run(900);
    assert!(!b.app.arrival.moving(Instant::now()));
    b.shot("locked_by_itself");
    // A click opens it, and says so.
    b.all_orders();
    let at = b.middle();
    b.click(at);
    assert_eq!((b.app.locked, says(&b)), (true, "Opening your iPhone…"));
    b.until("open again", |a| a.open);
    assert_eq!(b.all_orders()[..2], ["w", "p 1234"]);
    // Its button does the same, and the iPhone isn't looked for all over again.
    b.app.send(Order::Press(Button::Lock));
    b.until("locked again", |a| a.locked && !a.open);
    b.run(600);
    b.all_orders();
    let r = b.app.arrival.button();
    b.click(r.middle());
    assert_eq!((b.app.resting, says(&b)), (false, "Opening your iPhone…"));
    b.until("open once more", |a| a.open);
    assert_eq!(b.all_orders()[..2], ["w", "p 1234"]);
    // Put down once more, then used by hand: no click is needed.
    b.app.hear(News::Locked(true));
    assert_eq!((b.app.open, says(&b)), (false, "Paused: your iPhone is locked."));
    b.app.hear(News::Locked(false));
    b.until("open by hand", |a| a.open);
}

/// It didn't hear its passcode: that isn't wrong for all that, and a click has it tried again.
#[test]
#[ignore]
fn deaf_to_its_passcode() {
    fs::write(crate::bench::home().join("secret"), "1234").unwrap();
    let mut b = Bench::new("screen 1320 2868,unlocks,locks,deaf 1,locked,state ready,picture");
    b.until("that it didn't hear", |a| a.resting);
    assert!(b.app.island.said().is_some_and(|s| s.contains("didn't react")) && b.app.passcode == Passcode::Yes && !b.app.open);
    b.shot("deaf");
    b.read = 0;
    assert_eq!(b.all_orders().into_iter().filter(|o| !o.starts_with("light ")).collect::<Vec<_>>(), ["p 1234"]);
    let at = b.middle();
    b.click(at);
    b.until("open", |a| a.open);
    assert_eq!(b.all_orders(), ["w", "p 1234", "clip 1"]);
}

/// The picture stands still, and the iPhone goes on: nothing that is done here gets there,
/// not even the rest of what was begun, and it is told why.
#[test]
#[ignore]
fn nothing_blindly() {
    let mut b = Bench::new(READY);
    b.opened();
    let (x, y) = b.middle();
    // A finger is down, and a key is held.
    b.go(x, y); b.down(); b.go(x, y + 40.0); b.run(20);
    b.app.event(Event::Key { code: 14, sign: 0xFF08, down: true });
    let before = b.orders();
    assert!(before.first().is_some_and(|o| o.starts_with("c ")) && before.last().unwrap() == "k 42 1", "{before:?}");
    b.app.hear(News::Live(false));
    let after = b.orders();
    assert!(after.len() == 1 && after[0].starts_with("r "), "the finger leaves: {after:?}");
    // The rest of both, then all else there is. What is typed waits in the session.
    b.go(x, y + 90.0); b.up();
    b.app.event(Event::Key { code: 14, sign: 0xFF08, down: false });
    assert_eq!(b.orders(), ["k 42 0"]);
    assert!(b.app.island.said().is_none() && b.app.paint.dim == 0.0, "not at once: most of the time it is back before");
    b.click((x, y));
    b.run(300);
    assert!(b.app.island.said() == Some(STILL) && b.app.paint.dim > 0.5 && b.app.open, "it is told");
    b.shot("frozen");
    for i in 0..6 { b.slide(Some((0.0, 12.0 + i as f64))); b.run(8) }
    b.slide(None);
    b.app.event(Event::Wheel(0.0, 1.0));
    b.run(120);
    b.swipe(-120.0, 0.0);
    b.swipe(0.0, -120.0);
    b.app.event(Event::Pinch); b.app.event(Event::PinchBy { scale: 1.2, turn: 0.0 }); b.app.event(Event::PinchEnd);
    b.app.hear(News::Asked(Ask::Open("com.apple.calculator".into())));
    b.run(3000);
    assert_eq!(b.orders(), [""; 0]);
    assert!(b.app.island.said() == Some(STILL) && b.app.paint.dim > 0.5, "for as long as it lasts");
    // The settings are its own, and so are its buttons.
    b.key(59, 0xFFBE);
    b.run(300);
    assert!(b.app.sheet.shown);
    b.key(1, 0xFF1B);
    b.out();
    b.run(300);
    // It is back: what was asked for meanwhile is opened, and fingers are fingers again.
    b.app.hear(News::Live(true));
    b.run(300);
    assert!(b.app.island.said().is_none() && b.app.paint.dim == 0.0);
    assert_eq!(b.orders(), ["open com.apple.calculator"]);
    b.click((x, y));
    let o = b.orders();
    assert!(o.len() == 2 && o[0].starts_with("c ") && o[1].starts_with("r "), "{o:?}");
    // Something typed got lost: that is told once it can be read.
    b.app.hear(News::Live(false));
    b.app.hear(News::Missing(false));
    b.run(1200);
    assert_eq!(b.app.island.said(), Some(STILL));
    b.app.hear(News::Live(true));
    b.run(300);
    assert_eq!(b.app.island.said(), Some(MISSING[0]));
    b.shot("missing");
    b.app.hear(News::Missing(true));
    b.run(200);
    assert_eq!(b.app.island.said(), Some(MISSING[1]));
    b.shot("enter");
    b.run(4600);
    // It says nothing of a short one, nor behind another window.
    b.app.hear(News::Live(false));
    b.run(400);
    b.app.hear(News::Live(true));
    b.run(900);
    assert!(b.app.island.said().is_none() && b.app.paint.dim == 0.0);
}

/// A finger that is down, and a key that is held, don't stay so on an iPhone that turns or locks.
#[test]
#[ignore]
fn let_go_meanwhile() {
    let mut b = Bench::new(READY);
    b.opened();
    let hold = |down: bool| Event::Key { code: 14, sign: 0xFF08, down };
    for (news, back, key) in [(News::Turned(3), News::Turned(0), false), (News::Locked(true), News::Locked(false), true)] {
        let what = format!("{news:?}");
        let (x, y) = b.middle();
        b.go(x, y); b.down(); b.go(x, y + 30.0); b.run(20);
        b.app.event(hold(true));
        let o = b.orders();
        assert!(o[0].starts_with("c ") && o.last().unwrap() == "k 42 1", "{what}: {o:?}");
        b.app.hear(news);
        let o = b.orders();
        assert_eq!((o.iter().filter(|o| o.starts_with("r ")).count(), o.iter().any(|o| o.starts_with("c ")), o.iter().any(|o| o == "k 42 0")), (1, false, key), "{what}: {o:?}");
        // The rest of the same press is nobody's.
        b.go(x, y + 60.0); b.run(20); b.up();
        b.app.event(hold(false));
        let o = b.orders();
        assert!(o.iter().all(|o| !key && o == "k 42 0"), "{what}: {o:?}");
        b.app.hear(back);
        b.run(700);
        b.orders();
    }
}

/// Not for ever: it may be heard without being seen, and be wrong.
#[test]
#[ignore]
fn deaf_for_good() {
    fs::write(crate::bench::home().join("secret"), "1234").unwrap();
    let mut b = Bench::new("screen 1320 2868,unlocks,deaf 9,locked,state ready,picture");
    b.until("that it didn't hear", |a| a.resting);
    b.read = 0;
    let at = b.middle();
    b.click(at);
    b.until("the question", |a| a.passcode == Passcode::Wrong);
    b.run(300);
    b.click(at);
    b.run(300);
    assert_eq!(b.all_orders().iter().filter(|o| o.starts_with("p ")).count(), 2);
}

/// One button turns the sound off, and gives back how loud it was.
#[test]
#[ignore]
fn sound_off() {
    let mut b = Bench::with(READY, "volume=0.4\n");
    b.opened();
    let now = |b: &Bench, muted: bool, volume: f32| b.app.settings.muted == muted && b.app.settings.volume == volume && b.app.links.volume.is(if muted { 0.0 } else { volume });
    assert!(now(&b, false, 0.4));
    let at = b.control(Action::Mute);
    b.click(at);
    assert!(now(&b, true, 0.4));
    b.run(700);
    assert_eq!(b.app.island.said(), None);
    b.shot("sound-off");
    assert!(b.settings().muted && b.settings().volume == 0.4, "kept for the next time");
    b.click(at);
    assert!(now(&b, false, 0.4));
    // The speaker beside the slider does the same.
    b.key(59, 0xFFBE);
    b.run(400);
    let r = b.app.sheet.whereis("speaker").unwrap();
    b.click(r.middle());
    assert!(now(&b, true, 0.4));
    b.run(200);
    b.shot("settings-sound-off");
    b.click(r.middle());
    assert!(now(&b, false, 0.4));
    b.click(r.middle());
    // A hand on the slider turns it on again, from nothing.
    let v = b.app.sheet.whereis("sound").unwrap();
    b.go(v.x + 1.0, v.y + v.h / 2.0); b.run(20); b.down(); b.run(20); b.go(v.x + v.w * 0.5, v.y + v.h / 2.0); b.run(20); b.up();
    let volume = b.app.settings.volume;
    assert!((volume - 0.5).abs() < 0.05 && now(&b, false, volume), "{volume}");
    // From the lowest there is nothing to give back: it is heard all the same.
    b.app.apply(Do::Volume(0.0));
    b.app.act(Action::Mute);
    assert!(now(&b, false, 1.0));
    // As the bar's panel asks.
    for (on, muted) in [(true, true), (true, true), (false, false), (false, false)] { b.app.hear(News::Asked(Ask::Mute(on))); assert!(now(&b, muted, 1.0), "{on}") }
    assert_eq!(b.orders(), [""; 0], "none of it is the iPhone's");
    b.app.act(Action::Mute);
    b.run(700);
    let b = b.again();
    assert!(now(&b, true, 1.0));
}

/// Off as it was left, before anything is heard.
#[test]
#[ignore]
fn silent_from_the_start() {
    let b = Bench::with(READY, "volume=0.4\nmuted=true\n");
    assert!(b.app.settings.muted && b.app.links.volume.is(0.0));
}

/// The iPhone rings while it is locked: it is shown as it is, and a click is its.
#[test]
#[ignore]
fn rings_while_locked() {
    fs::write(crate::bench::home().join("secret"), "1234").unwrap();
    let mut b = Bench::new("screen 1320 2868,locks,unlocks,locked,state ready,picture");
    b.opened();
    let at = b.control(Action::Lock);
    b.click(at);
    b.until("locked", |a| a.locked && !a.open);
    b.all_orders();
    b.app.hear(News::Call(Call::Rings));
    b.until("the call", |a| a.open);
    b.run(600);
    let at = b.middle();
    b.click(at);
    let o = b.all_orders();
    assert!(o.len() == 2 && o[0].starts_with("c 0.5") && o[1].starts_with("r 0.5"), "{o:?}");
    b.shot("rings");
    // The list of its notifications waits until it is unlocked.
    b.app.act(Action::Center);
    b.app.hear(News::Call(Call::Taken));
    b.run(100);
    assert!(b.app.open && b.all_orders().is_empty());
    b.app.hear(News::Call(Call::None));
    b.until("its end", |a| !a.open);
    b.run(900);
    b.click(at);
    b.until("open again", |a| a.open);
    b.run(700);
    assert_eq!(b.all_orders(), ["w", "p 1234", "clip 1", "open notifications"]);
}

/// Opened again in the same program, it knows what it knew, and somebody sees it.
#[test]
#[ignore]
fn opened_again() {
    let mut b = Bench::new("screen 1320 2868,locked,state ready,picture");
    b.until("the question", |a| a.sheet.amount(Instant::now()) == 1.0);
    b.app.send(Order::Watched(false));
    b.app.cards = Cards::Off;
    let mut b = b.again();
    b.until("the question again", |a| a.sheet.amount(Instant::now()) == 1.0);
    assert!(b.app.cards == Cards::Off && b.app.passcode == Passcode::No);
    let said = fs::read_to_string(b.home.join("orders")).unwrap();
    assert_eq!(said.lines().filter(|l| l.starts_with("watched ")).collect::<Vec<_>>(), ["watched 1", "watched 0", "watched 1"]);
}

/// On another workspace, or with the computer locked, the compositor takes no
/// picture: what was about to change waits, and costs nothing.
#[test]
#[ignore]
fn unseen() {
    let mut b = Bench::new(READY);
    b.opened();
    let at = b.control(Action::Lock);
    b.go(at.0, at.1);
    b.run(700);
    b.until("rest", |a| !a.dirty && !a.w.way.waiting);
    b.app.w.way.waiting = true;
    b.app.island.say("This app stays upright.");
    b.out();
    let (end, mut turns) = (Instant::now() + Duration::from_secs(3), 0);
    while Instant::now() < end { b.app.turn_once(Some(end)).unwrap(); turns += 1 }
    assert!(turns < 30, "{turns} turns");
    b.app.w.way.waiting = false;
    b.run(400);
    assert!(!b.app.island.open);
}

/// Below a screen saver, or with the computer locked, nothing is asked of the iPhone nor
/// drawn, and all is back once that is gone. What hides a part of the window changes nothing.
#[test]
#[ignore]
fn covered() {
    let over = |name: &str, value: &str| std::process::Command::new("qs").arg("-p").arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cover.qml")).env(name, value).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    let mut b = Bench::new("screen 1320 2868,unlocked,state ready,play 40");
    b.opened();
    b.run(1000);
    let watched = |b: &Bench| fs::read_to_string(b.home.join("orders")).unwrap().lines().filter(|l| l.starts_with("watched ")).last().unwrap() == "watched 1";
    assert!(!b.app.hidden && watched(&b));
    // All that moves is hidden, but not all of the window: the lowest of the iPhone's edge shows.
    let said = String::from_utf8(std::process::Command::new("hyprctl").arg("clients").output().unwrap().stdout).unwrap();
    let down = |what: &str| said.lines().find_map(|l| l.trim().strip_prefix(what)?.split(',').nth(1)?.trim().parse::<i32>().ok()).unwrap();
    let mut o = over("COVER", &(down("at:") + down("size:") - 3).to_string());
    let mut asked = 0;
    for _ in 0..150 { b.run(20); assert!(!b.app.hidden); asked += b.app.cover.quiet.is_some() as u32 }
    assert!(asked > 20, "it was never asked");
    let _ = (o.kill(), o.wait());
    b.run(2000);
    for (name, value, most) in [("ALL", "1", 1500), ("LOCK", "5000", 2500)] {
        let began = Instant::now();
        let mut o = over(name, value);
        b.until("hidden", |a| a.hidden || began.elapsed() > Duration::from_millis(most));
        eprintln!("{name}: hidden after {:?}", began.elapsed());
        assert!(b.app.hidden, "{name}");
        b.run(300);
        assert!(!watched(&b));
        // Then it costs next to nothing.
        let (end, was, mut turns) = (Instant::now() + Duration::from_secs(1), b.app.seen.len(), 0);
        while Instant::now() < end { b.app.turn_once(Some(end)).unwrap(); turns += 1 }
        assert!(turns < 30 && b.app.seen.len() == was, "{name}: {turns} turns, {} shown", b.app.seen.len() - was);
        if name == "ALL" { let _ = o.kill(); }
        let _ = o.wait();
        let gone = Instant::now();
        b.until("seen again", |a| !a.hidden);
        assert!(gone.elapsed() < Duration::from_millis(450), "{name}: back after {:?}", gone.elapsed());
        b.run(500);
        assert!(watched(&b) && b.app.seen.len() > was + 20 && !b.app.hidden, "{name}: {} shown", b.app.seen.len() - was);
    }
}

#[test]
#[ignore]
fn arrival() {
    let mut b = Bench::new("state searching,pause 1.2,error notfound,exit");
    b.run(700);
    b.shot("searching");
    b.until("the failure", |a| matches!(a.status, Status::Failed(_)));
    b.run(600);
    b.shot("failed");
    // It costs nothing while nothing happens: only a look, now and then, at
    // whether anybody sees it.
    b.app.dirty = false;
    b.run(300);
    assert!(!b.app.dirty && b.app.next().is_none_or(|t| t - Instant::now() > Duration::from_secs(3)), "{:?}", b.app.next().map(|t| t - Instant::now()));
    let r = b.app.arrival.button();
    b.click(r.middle());
    b.until("another try", |a| a.status == Status::Searching);
    // Closed while it still looks for it, there is nothing to wait for.
    let asked = Instant::now();
    b.app.send(Order::Quit);
    b.until("the end", |a| a.status == Status::Stopped);
    assert!(asked.elapsed() < Duration::from_millis(300), "{:?}", asked.elapsed());
}

/// The first iPhone of this computer: what to do shows in the window, one thing after the
/// other, and then the mirror opens.
#[test]
#[ignore]
fn first_meeting() {
    use crate::pair::Step;
    set("FAKE_CABLE", "nobody 2,wary 1,off 1,refuses,on 3");
    let mut b = Bench::new(&format!("error unpaired,exit|{READY}"));
    let at = |step| move |a: &App| a.status == Status::Pairing { step, another: false };
    b.until("the cable", at(Step::Cable));
    b.run(1300);
    b.shot("pair-1-cable");
    // It waits for a hand, and costs nothing meanwhile.
    b.app.dirty = false;
    b.run(200);
    assert!(!b.app.dirty && !b.app.arrival.moving(Instant::now()));
    // Nothing to go back to, so there is nothing to click.
    assert!(b.app.arrival.button().w <= 0.0);
    for step in [Step::Trust, Step::Switch, Step::Pairs, Step::Unlock, Step::Done] { b.until("the next", at(step)) }
    let kept = |name: &str| fs::read_to_string(b.home.join(".local/share/omaphone").join(name)).unwrap();
    assert_eq!([kept("pairing.plist"), kept("phone")], ["new", "other"]);
    assert_eq!(fs::read(b.home.join(".local/share/omaphone/phone.key")).unwrap(), [7; 32]);
    b.until("open", |a| a.open);
    // How each of them looks, in the user's language.
    fs::create_dir_all(b.home.join(".config/omarchy")).unwrap();
    fs::write(b.home.join(".config/omarchy/language"), "fr\n").unwrap();
    b.until("French", |a| a.words.language == "fr");
    for (i, step) in [Step::Cable, Step::Trust, Step::Replug, Step::Unlock, Step::Switch, Step::Restarts, Step::Confirm, Step::Pairs, Step::Done].into_iter().enumerate() {
        b.app.hear(News::Status(Status::Pairing { step, another: i == 0 }));
        b.run(1100);
        b.shot(&format!("fr-pair-{i}"));
    }
    for (name, why) in [("noimage", Why::NoImage), ("mute", Why::Mute), ("refused", Why::Refused)] { b.app.hear(News::Status(Status::Failed(why))); b.run(500); b.shot(&format!("fr-pair-{name}")) }
}

/// Another iPhone than the one there is, which stays until the other has taken its place.
#[test]
#[ignore]
fn another_iphone() {
    use crate::pair::Step;
    let home = crate::bench::home().join(".local/share/omaphone");
    fs::create_dir_all(&home).unwrap();
    for (name, text) in [("pairing.plist", "old"), ("phone", "one"), ("last", "there")] { fs::write(home.join(name), text).unwrap() }
    fs::write(crate::bench::home().join("secret"), "1234").unwrap();
    let kept = |name: &str| fs::read_to_string(home.join(name)).unwrap_or_default();
    let clicks = |b: &mut Bench| {
        b.app.event(Event::Key { code: 59, sign: 0xFFBE, down: true });
        b.run(400);
        b.shot("settings-another");
        let r = b.app.sheet.whereis("other").unwrap();
        b.click((r.x + 30.0, r.y + r.h / 2.0));
        b.until("the cable", |a| a.status == Status::Pairing { step: Step::Cable, another: true });
        assert!(!b.app.open && !b.app.sheet.shown);
        b.run(1100);
    };
    set("FAKE_CABLE", "nobody");
    let mut b = Bench::new(READY);
    b.opened();
    clicks(&mut b);
    assert!(b.all_orders().contains(&"quit".to_owned()), "the one there was isn't let go of");
    b.shot("another-cable");
    // Never mind: the one there was opens again.
    let r = b.app.arrival.button();
    b.click(r.middle());
    b.opened();
    assert_eq!([kept("pairing.plist"), kept("phone"), kept("last")], ["old", "one", "there"]);
    // It can't be done: said so, and nothing is lost. Tried again, it is the same thing again.
    set("FAKE_CABLE", "noimage,on");
    b.app.event(Event::Key { code: 59, sign: 0xFFBE, down: true });
    b.run(400);
    let r = b.app.sheet.whereis("other").unwrap();
    b.click((r.x + 30.0, r.y + r.h / 2.0));
    b.until("the failure", |a| a.status == Status::Failed(Why::NoImage));
    assert_eq!(kept("pairing.plist"), "old");
    b.run(300);
    set("FAKE_CABLE", "wary 1,on");
    let r = b.app.arrival.button();
    b.click(r.middle());
    b.until("trust", |a| a.status == Status::Pairing { step: Step::Trust, another: true });
    b.until("the end", |a| a.status == Status::Pairing { step: Step::Done, another: true });
    assert_eq!([kept("pairing.plist"), kept("pairing.before"), kept("phone"), kept("last")], ["new", "old", "other", ""]);
    // The passcode was the other one's.
    assert!(!b.home.join("secret").exists() || kept("../../../secret").is_empty());
    b.opened();
    // Closed while it waits, and opened again: what there is comes back.
    set("FAKE_CABLE", "nobody");
    clicks(&mut b);
    let mut b = b.again();
    b.opened();
}

#[test]
#[ignore]
fn looks() {
    // Another theme, larger text, round corners, and a language read from the
    // right.
    let mut b = Bench::new(READY);
    b.opened();
    b.app.theme.radius = 8.0;
    let v = b.home.join(".config/omarchy/language");
    fs::create_dir_all(v.parent().unwrap()).unwrap();
    fs::write(&v, "fr\n").unwrap();
    b.until("French", |a| a.words.language == "fr");
    for (i, words) in [STILL, MISSING[0], MISSING[1]].into_iter().enumerate() { b.app.island.say(words); b.app.dirty = true; b.run(300); b.shot(["french-frozen", "french-missing", "french-enter"][i]) }
    b.app.event(Event::Key { code: 59, sign: 0xFFBE, down: true });
    b.run(500);
    b.shot("french");
    let r = b.app.sheet.whereis("unlock").unwrap();
    b.click((r.x + 30.0, r.y + r.h / 2.0));
    b.run(300);
    b.shot("french-passcode");
    fs::write(&v, "ar\n").unwrap();
    b.until("Arabic", |a| a.words.right_to_left);
    b.run(200);
    b.shot("right-to-left");
}

/// Clicks that change nothing: iOS may be asking something it doesn't show.
fn warned(a: &App) -> bool { a.island.said().is_some_and(|w| w.starts_with("Nothing moves?")) }
#[test]
#[ignore]
fn clicks_for_nothing() {
    let mut b = Bench::new(READY);
    b.opened();
    let at = b.middle();
    for _ in 0..2 { b.click(at); }
    b.run(1800);
    assert!(!warned(&b.app), "after two clicks");
    b.click(at);
    b.until("the warning", warned);
    b.run(300);
    b.shot("nothing-moves");
    b.run(5500);
    assert!(!warned(&b.app), "it stays");
    for _ in 0..4 { b.click(at); }
    b.run(1800);
    assert!(!warned(&b.app), "twice within a minute");
}
#[test]
#[ignore]
fn clicks_that_move() {
    let mut b = Bench::new("screen 1320 2868,unlocked,state ready,play 9");
    b.opened();
    let at = b.middle();
    for _ in 0..4 { b.click(at); b.run(300); }
    b.run(1800);
    assert!(!warned(&b.app));
}

/// Another iPhone than the one all this was measured on.
fn model(w: i32, h: i32, scale: f32, name: &str) {
    let mut b = Bench::new(&format!("screen {w} {h},unlocked,state ready,picture"));
    b.opened();
    b.until("its size", |a| a.pixels == (w, h));
    b.run(700);
    let (p, s) = (b.app.phone, b.app.w.way.size);
    assert!((p.w / p.h - w as f32 / h as f32).abs() < 0.004, "{p:?}");
    assert!((b.app.unit - p.w / (w as f32 / scale)).abs() < 0.01, "{}", b.app.unit);
    // Each button is found where it is drawn.
    for (i, k) in b.app.stage.buttons().into_iter().enumerate() {
        let at = (if k.0 { s.0 as f32 - 4.0 } else { 4.0 }, b.app.above + (k.1 + k.2 / 2.0) * b.app.unit);
        assert!(b.app.at(at.0, at.1, &b.app.view()) == Where::Side(i), "button {i}");
    }
    b.shot(&format!("model-{name}"));
    // Its picture is there, up to where the corners begin.
    let shot = fs::read(b.home.join(format!("model-{name}.pam"))).unwrap();
    let ((wide, high), [x, y, w1, h1]) = (b.app.stage.window, b.app.stage.out(b.app.stage.picture));
    let dots = &shot[shot.len() - (wide * high * 4) as usize..];
    for (x, y) in [(x + w1 / 2, y + h1 / 2), (x + w1 / 2, y + 2), (x + 2, y + h1 / 2), (x + w1 - 3, y + h1 / 2), (x + w1 / 2, y + h1 - 3)] {
        let at = ((y * wide + x) * 4) as usize;
        assert!(dots[at + 3] == 255 && dots[at + 2] > 100, "nothing at {x} {y}: {:?}", &dots[at..at + 4]);
    }
    // Known at once the next time.
    b.until("kept", |a| !a.save.on());
    assert_eq!(b.settings().pixels, (w, h));
    assert_eq!(b.again().app.pixels, (w, h));
}
#[test] #[ignore] fn model_15() { model(1179, 2556, 3.0, "15") }
#[test] #[ignore] fn model_13_mini() { model(1080, 2340, 2.88, "13-mini") }
#[test] #[ignore] fn model_11() { model(828, 1792, 2.0, "11") }
#[test] #[ignore] fn model_se() { model(750, 1334, 2.0, "se") }
