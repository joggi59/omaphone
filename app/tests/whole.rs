//! The whole program, driven from outside: a pointer and a keyboard as any other for the compositor, a fake iPhone, and
//! what the program asks it. Run by tests/whole.sh, in an invisible desktop of its own.
use std::{fs, io::Write, os::fd::AsFd, path::PathBuf, process::{Child, Command}, thread::sleep, time::{Duration, Instant}};

use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop, globals::{GlobalList, GlobalListContents, registry_queue_init}, protocol::{wl_buffer::WlBuffer, wl_compositor::WlCompositor, wl_data_device::{self, WlDataDevice}, wl_data_device_manager::{DndAction, WlDataDeviceManager}, wl_data_offer::WlDataOffer, wl_data_source::{self, WlDataSource}, wl_keyboard::KeymapFormat, wl_output::WlOutput, wl_pointer::{self, Axis, AxisSource, ButtonState, WlPointer}, wl_registry, wl_seat, wl_surface::WlSurface}};
use wayland_protocols::{xdg::shell::client::{xdg_surface::{self, XdgSurface}, xdg_toplevel::XdgToplevel, xdg_wm_base::{self, XdgWmBase}}, ext::session_lock::v1::client::{ext_session_lock_manager_v1::ExtSessionLockManagerV1, ext_session_lock_surface_v1::{self, ExtSessionLockSurfaceV1}, ext_session_lock_v1::ExtSessionLockV1}, wp::{single_pixel_buffer::v1::client::wp_single_pixel_buffer_manager_v1::WpSinglePixelBufferManagerV1, viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter}}};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1, zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1};
use wayland_protocols_wlr::virtual_pointer::v1::client::{zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1, zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1};

struct Nothing;
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Nothing { fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {} }
delegate_noop!(Nothing: ignore wl_seat::WlSeat);
delegate_noop!(Nothing: ZwpVirtualKeyboardManagerV1);
delegate_noop!(Nothing: ZwpVirtualKeyboardV1);
delegate_noop!(Nothing: ZwlrVirtualPointerManagerV1);
delegate_noop!(Nothing: ZwlrVirtualPointerV1);
delegate_noop!(Nothing: WlCompositor);
delegate_noop!(Nothing: ignore WlSurface);
delegate_noop!(Nothing: ignore WlOutput);
delegate_noop!(Nothing: ignore WlBuffer);
delegate_noop!(Nothing: WpSinglePixelBufferManagerV1);
delegate_noop!(Nothing: WpViewporter);
delegate_noop!(Nothing: WpViewport);
delegate_noop!(Nothing: ExtSessionLockManagerV1);
delegate_noop!(Nothing: ignore ExtSessionLockV1);
impl Dispatch<ExtSessionLockSurfaceV1, (WlSurface, WpViewport, WlBuffer)> for Nothing {
    fn event(_: &mut Self, lock: &ExtSessionLockSurfaceV1, e: ext_session_lock_surface_v1::Event, (surface, view, dot): &(WlSurface, WpViewport, WlBuffer), _: &Connection, _: &QueueHandle<Self>) {
        let ext_session_lock_surface_v1::Event::Configure { serial, width, height } = e else { return };
        lock.ack_configure(serial);
        surface.attach(Some(dot), 0, 0);
        view.set_destination(width as i32, height as i32);
        surface.commit();
    }
}

/// The screen, in points.
const SCREEN: (f64, f64) = (1512.0, 982.0);
const CTRL: u32 = 4;
const ALT: u32 = 8;
const LOGO: u32 = 64;

struct Hands { globals: GlobalList, queue: EventQueue<Nothing>, pointer: ZwlrVirtualPointerV1, keys: ZwpVirtualKeyboardV1, start: Instant }
impl Hands {
    fn new() -> Self {
        let c = Connection::connect_to_env().unwrap();
        let (globals, queue) = registry_queue_init::<Nothing>(&c).unwrap();
        let q = queue.handle();
        let seat: wl_seat::WlSeat = globals.bind(&q, 1..=5, ()).unwrap();
        let pointer = globals.bind::<ZwlrVirtualPointerManagerV1, _, _>(&q, 1..=2, ()).unwrap().create_virtual_pointer(Some(&seat), &q, ());
        let keys = globals.bind::<ZwpVirtualKeyboardManagerV1, _, _>(&q, 1..=1, ()).unwrap().create_virtual_keyboard(&seat, &q, ());
        let map = Command::new("xkbcli").args(["compile-keymap", "--layout", "fr"]).output().unwrap().stdout;
        let path = home().join("keymap");
        fs::File::create(&path).unwrap().write_all(&[&map[..], &[0]].concat()).unwrap();
        keys.keymap(KeymapFormat::XkbV1 as u32, fs::File::open(path).unwrap().as_fd(), map.len() as u32 + 1);
        let mut h = Self { globals, queue, pointer, keys, start: Instant::now() };
        h.pause(150);
        h
    }
    /// Locks the session, as Omarchy does before it turns the screen off.
    fn lock(&mut self) -> ExtSessionLockV1 {
        let (g, q) = (&self.globals, self.queue.handle());
        let lock = g.bind::<ExtSessionLockManagerV1, _, _>(&q, 1..=1, ()).unwrap().lock(&q, ());
        let surface = g.bind::<WlCompositor, _, _>(&q, 1..=6, ()).unwrap().create_surface(&q, ());
        let view = g.bind::<WpViewporter, _, _>(&q, 1..=1, ()).unwrap().get_viewport(&surface, &q, ());
        let dot = g.bind::<WpSinglePixelBufferManagerV1, _, _>(&q, 1..=1, ()).unwrap().create_u32_rgba_buffer(u32::MAX / 8, u32::MAX / 8, u32::MAX / 8, u32::MAX, &q, ());
        lock.get_lock_surface(&surface, &g.bind::<WlOutput, _, _>(&q, 1..=4, ()).unwrap(), &q, (surface.clone(), view, dot));
        self.pause(100);
        self.pause(100);
        lock
    }
    fn now(&self) -> u32 { self.start.elapsed().as_millis() as u32 }
    fn pause(&mut self, ms: u64) { self.queue.flush().unwrap(); sleep(Duration::from_millis(ms)); self.queue.roundtrip(&mut Nothing).unwrap(); }
    fn go(&mut self, x: f64, y: f64) { self.pointer.motion_absolute(self.now(), (x * 100.0) as u32, (y * 100.0) as u32, (SCREEN.0 * 100.0) as u32, (SCREEN.1 * 100.0) as u32); self.pointer.frame(); self.pause(12) }
    fn button(&mut self, down: bool) { self.pointer.button(self.now(), 0x110, if down { ButtonState::Pressed } else { ButtonState::Released }); self.pointer.frame(); self.pause(12) }
    /// As a touchpad does when it doesn't wait for a drag: over as it begins.
    fn tap(&mut self, x: f64, y: f64) { self.go(x, y); self.pause(40); for state in [ButtonState::Pressed, ButtonState::Released] { self.pointer.button(self.now(), 0x110, state); self.pointer.frame() } self.pause(12) }
    fn click(&mut self, x: f64, y: f64) { self.go(x, y); self.pause(40); self.button(true); self.pause(50); self.button(false) }
    /// Two fingers on the touchpad.
    fn slide(&mut self, x: f64, y: f64) { self.glide(x, y, 10) }
    /// The same, in so many steps.
    fn glide(&mut self, x: f64, y: f64, steps: usize) {
        for _ in 0..steps { self.pointer.axis_source(AxisSource::Finger); if x != 0.0 { self.pointer.axis(self.now(), Axis::HorizontalScroll, x / steps as f64) } if y != 0.0 { self.pointer.axis(self.now(), Axis::VerticalScroll, y / steps as f64) } self.pointer.frame(); self.pause(8) }
        self.pointer.axis_source(AxisSource::Finger);
        self.pointer.axis_stop(self.now(), if x != 0.0 { Axis::HorizontalScroll } else { Axis::VerticalScroll });
        self.pointer.frame();
        self.pause(30);
    }
    /// Keys by the number Linux gives them, with others held.
    fn key(&mut self, mods: u32, code: u32) { self.keys.modifiers(mods, 0, 0, 0); for down in [1, 0] { self.keys.key(self.now(), code, down); self.pause(20) } self.keys.modifiers(0, 0, 0, 0); self.pause(20) }
}

/// In the place of the service that brings notifications. It sends nothing to
/// anybody.
struct Cards(std::sync::mpsc::Sender<String>);
#[zbus::interface(name = "org.omaphone.Notifications")]
impl Cards {
    fn read(&self, card: u32) -> (String, String) { assert_eq!(card, 7); ("Barnaby".into(), "On mange à 20 h ?".into()) }
    fn reply(&self, card: u32, text: String) -> bool { assert_eq!(card, 7); self.0.send(text).is_ok() }
}

/// In its place too, with what it says of the iPhone. It is told from outside,
/// and leaves when this is dropped.
struct Service { link: String, call: String }
#[zbus::interface(name = "org.omaphone.Notifications")]
impl Service {
    async fn call_over(&mut self, #[zbus(signal_emitter)] to: zbus::object_server::SignalEmitter<'_>) { self.call.clear(); let _ = self.call_changed(&to).await; }
    #[zbus(property)] fn link(&self) -> String { self.link.clone() }
    #[zbus(property)] fn set_link(&mut self, v: String) { self.link = v }
    #[zbus(property)] fn call(&self) -> String { self.call.clone() }
    #[zbus(property)] fn set_call(&mut self, v: String) { self.call = v }
}
fn service(link: &str, call: &str) -> tokio::sync::oneshot::Sender<()> {
    let (leave, left) = tokio::sync::oneshot::channel();
    let (up, ready) = std::sync::mpsc::channel();
    let s = Service { link: link.into(), call: call.into() };
    std::thread::spawn(move || tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async move {
        let _bus = zbus::connection::Builder::session().unwrap().serve_at("/org/omaphone/Notifications", s).unwrap().name("org.omaphone.Notifications").unwrap().build().await.unwrap();
        up.send(()).unwrap();
        let _ = left.await;
    }));
    ready.recv().unwrap();
    leave
}
fn busctl(words: &[&str]) -> String { let o = Command::new("busctl").args(["--user", "--json=short"]).args(words).output().unwrap(); String::from_utf8(o.stdout).unwrap() }
fn tells(what: &str, v: &str) { busctl(&["set-property", "org.omaphone.Notifications", "/org/omaphone/Notifications", "org.omaphone.Notifications", what, "s", v]); }
/// What the mirror says of itself.
fn state(what: &str) -> serde_json::Value { serde_json::from_str::<serde_json::Value>(&busctl(&["call", "org.omaphone.Mirror", "/org/omaphone/Mirror", "org.omaphone.Mirror", "State"])).map_or(serde_json::Value::Null, |v| v["data"][0][what]["data"].clone()) }

/// With the service, a call is left alone, and it is said when the iPhone is
/// waited for. Without it, its program clears the notice, as long as it is needed.
#[test]
#[ignore]
fn with_its_service() {
    fs::write(std::env::var("FAKE_SECRET").unwrap(), "1234").unwrap();
    let quiet = home().join("quiet");
    fs::write(home().join("notify"), format!("#!/bin/sh\necho \"$1 $$\" >> {}\nexec sleep 100\n", quiet.display())).unwrap();
    fs::set_permissions(home().join("notify"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let started = || fs::read_to_string(&quiet).unwrap_or_default().lines().map(|l| l.strip_prefix("quiet ").expect("quiet").to_owned()).collect::<Vec<_>>();
    let runs = |pid: &str| fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.contains(") Z "));
    let mut hands = Hands::new();
    hands.go(5.0, 900.0);

    // It rings: neither its side button nor the passcode, and the call shows.
    let there = service("waiting", "ringing");
    let mut p = Phone { child: Phone::play("screen 1320 2868,locks,unlocks,locked,state ready,play 90", &[]), read: 0 };
    until("the call", 5000, || (state("open") == true).then_some(()));
    let began = Instant::now();
    assert_eq!(state("locked"), true);
    hands.pause(900);
    assert_eq!(p.orders(), [""; 0]);
    let [x, y, w, h] = p.at();
    hands.click(x + w / 2.0, y + h / 2.0);
    let o = p.orders();
    assert!(o.len() == 2 && o[0].starts_with("c 0.50") && o[1].starts_with("r 0.50"), "{o:?}");
    // Answered, then over: the iPhone waits for a click, which opens it.
    tells("Call", "taken");
    hands.pause(300);
    assert_eq!((state("open"), p.orders().len()), (true.into(), 0));
    tells("Call", "");
    until("its end", 2000, || (state("open") == false).then_some(()));
    hands.pause(600);
    hands.click(x + w / 2.0, y + h / 2.0);
    until("open", 4000, || (state("open") == true && state("locked") == false).then_some(()));
    assert_eq!(p.orders(), ["w", "p 1234"]);
    // A moment without the iPhone isn't worth a word; a longer one is.
    assert!(!p.log().contains("CARDS Waiting"));
    until("what it waits for", 8000, || p.log().contains("CARDS Waiting").then_some(()));
    println!("it says that it waits after {:.1} s", began.elapsed().as_secs_f64());
    tells("Link", "ready");
    until("the iPhone", 2000, || p.log().lines().rev().find_map(|l| l.split_once("CARDS ")).is_some_and(|c| c.1 == "On").then_some(()));
    assert_eq!(started(), [""; 0], "the service does it");
    // Its two buttons, by hand: one is for the iPhone, the other for here.
    control(&mut hands, &p, "log", "Center");
    assert_eq!(p.orders(), ["open notifications"]);
    let sound = || (state("muted"), state("volume"));
    assert_eq!(sound(), (false.into(), 1.0.into()));
    control(&mut hands, &p, "log", "Mute");
    until("no sound", 1000, || (sound() == (true.into(), 1.0.into())).then_some(()));
    control(&mut hands, &p, "log", "Mute");
    until("the sound", 1000, || (sound() == (false.into(), 1.0.into())).then_some(()));
    assert_eq!(p.orders(), [""; 0]);

    // The service leaves, comes back, and leaves again.
    drop(there);
    let one = until("its program", 2000, || started().first().cloned());
    assert!(runs(&one));
    let there = service("ready", "");
    until("one of them", 2000, || (!runs(&one)).then_some(()));
    drop(there);
    let two = until("its program again", 2000, || started().get(1).cloned());
    assert!(runs(&two));
    assert!(Phone::tell(&["--close"]));
    p.over(9000);
    // The real one sees by itself that the mirror is gone.
    assert!(Command::new("kill").arg(&two).status().unwrap().success());
    assert_eq!((p.orders(), started().len()), (vec!["quit".to_owned()], 2));
}

/// Omarchy makes other keys of those that a Mac has to copy, cut and mark. They are no
/// letters for the iPhone. And what is copied here is there too, but for what is secret.
#[test]
#[ignore]
fn copied_as_on_a_mac() {
    let mut hands = Hands::new();
    let copy = |words: &[&str]| assert!(Command::new("wl-copy").args(words).status().unwrap().success());
    // It was there before: nobody asked for it.
    copy(&["before"]);
    let mut p = Phone::open(&[]);
    let [x, y, w, h] = p.at();
    hands.go(x + w / 2.0, y + h / 2.0);
    say("hl.dsp.focus({ window = \"class:omaphone\" })");
    say("(function() require(\"default.hypr.bindings.clipboard\"); return hl.dsp.no_op() end)()");
    hands.pause(200);
    assert_eq!(p.orders(), [""; 0]);
    for (code, asks) in [(46, "chord 227 6"), (45, "chord 227 27"), (16, "chord 227 20"), (47, "paste t 6265666f7265 25")] {
        hands.key(LOGO, code);
        hands.pause(150);
        assert_eq!(p.orders(), [asks]);
    }
    copy(&["café à 20 h"]);
    assert_eq!(p.orders(), ["copied 636166c3a920c3a02032302068"]);
    // Only to be pasted.
    copy(&["--sensitive", "secret"]);
    assert_eq!(p.orders(), ["copied"]);
    hands.key(LOGO, 47);
    hands.pause(150);
    assert_eq!(p.orders(), ["paste t 736563726574 25"]);
}

/// In the place of the desktop's notifications: which one each takes the place of, and
/// what it says.
struct Notes(std::sync::mpsc::Sender<(u32, String)>);
#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Notes {
    #[allow(clippy::too_many_arguments)]
    fn notify(&self, app: String, before: u32, icon: String, title: String, body: String, actions: Vec<String>, hints: std::collections::HashMap<String, zbus::zvariant::OwnedValue>, _lasts: i32) -> u32 {
        assert_eq!((&app[..], &icon[..], &body[..], actions.len(), hints.contains_key("transient")), ("Omaphone", "omaphone", "", 0, true));
        self.0.send((before, title)).unwrap();
        41
    }
}

/// Another program's window, from which something can be dragged: what it offers, and what it was told.
struct Source { offers: &'static str, holds: Vec<u8>, told: std::sync::mpsc::Sender<&'static str>, surface: WlSurface, dot: WlBuffer, view: WpViewport, manager: WlDataDeviceManager, device: WlDataDevice }
delegate_noop!(Source: ignore WlCompositor);
delegate_noop!(Source: ignore WlSurface);
delegate_noop!(Source: ignore WlBuffer);
delegate_noop!(Source: ignore wl_seat::WlSeat);
delegate_noop!(Source: ignore WpViewporter);
delegate_noop!(Source: ignore WpViewport);
delegate_noop!(Source: ignore WpSinglePixelBufferManagerV1);
delegate_noop!(Source: ignore WlDataDeviceManager);
delegate_noop!(Source: ignore WlDataOffer);
delegate_noop!(Source: ignore XdgToplevel);
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Source { fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {} }
impl Dispatch<XdgWmBase, ()> for Source { fn event(_: &mut Self, b: &XdgWmBase, e: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) { if let xdg_wm_base::Event::Ping { serial } = e { b.pong(serial) } } }
impl Dispatch<XdgSurface, ()> for Source { fn event(s: &mut Self, x: &XdgSurface, e: xdg_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) { if let xdg_surface::Event::Configure { serial } = e { x.ack_configure(serial); s.surface.attach(Some(&s.dot), 0, 0); s.view.set_destination(400, 400); s.surface.damage(0, 0, 400, 400); s.surface.commit() } } }
impl Dispatch<WlDataDevice, ()> for Source {
    fn event(_: &mut Self, _: &WlDataDevice, _: wl_data_device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    wayland_client::event_created_child!(Source, WlDataDevice, [wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ())]);
}
impl Dispatch<WlPointer, ()> for Source {
    fn event(s: &mut Self, _: &WlPointer, e: wl_pointer::Event, _: &(), _: &Connection, q: &QueueHandle<Self>) {
        let wl_pointer::Event::Button { serial, state: wayland_client::WEnum::Value(ButtonState::Pressed), .. } = e else { return };
        let d = s.manager.create_data_source(q, ());
        d.offer(s.offers.into());
        d.set_actions(DndAction::Copy | DndAction::Move);
        s.device.start_drag(Some(&d), &s.surface, None, serial);
    }
}
impl Dispatch<WlDataSource, ()> for Source {
    fn event(s: &mut Self, d: &WlDataSource, e: wl_data_source::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use wl_data_source::Event as E;
        let _ = s.told.send(match e {
            E::Send { fd, .. } => { fs::File::from(fd).write_all(&s.holds).unwrap(); "read" }
            E::DndFinished => { d.destroy(); "finished" }
            E::Cancelled => { d.destroy(); "cancelled" }
            _ => return,
        });
    }
}
/// It stays until the end.
fn source(offers: &'static str, holds: Vec<u8>) -> std::sync::mpsc::Receiver<&'static str> {
    let (told, hears) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let c = Connection::connect_to_env().unwrap();
        let (g, mut queue) = registry_queue_init::<Source>(&c).unwrap();
        let q = queue.handle();
        let seat: wl_seat::WlSeat = g.bind(&q, 1..=5, ()).unwrap();
        let surface = g.bind::<WlCompositor, _, _>(&q, 1..=6, ()).unwrap().create_surface(&q, ());
        let manager: WlDataDeviceManager = g.bind(&q, 3..=3, ()).unwrap();
        let shell: XdgWmBase = g.bind(&q, 1..=2, ()).unwrap();
        let top = shell.get_xdg_surface(&surface, &q, ()).get_toplevel(&q, ());
        top.set_app_id(format!("source-{}", offers.replace('/', "-")));
        seat.get_pointer(&q, ());
        let mut s = Source { offers, holds, told, dot: g.bind::<WpSinglePixelBufferManagerV1, _, _>(&q, 1..=1, ()).unwrap().create_u32_rgba_buffer(u32::MAX / 2, 0, u32::MAX / 2, u32::MAX, &q, ()), view: g.bind::<WpViewporter, _, _>(&q, 1..=1, ()).unwrap().get_viewport(&surface, &q, ()), device: manager.get_data_device(&seat, &q, ()), manager, surface: surface.clone() };
        surface.commit();
        while queue.blocking_dispatch(&mut s).is_ok() {}
    });
    hears
}

/// From another window, by hand: as from a file manager.
#[test]
#[ignore]
fn dropped_from_elsewhere() {
    let (here, there) = (home().join("here"), home().join("there"));
    for d in [&here, &there] { fs::create_dir_all(d).unwrap() }
    unsafe { std::env::set_var("FAKE_FILES", &there) }
    let big: Vec<u8> = (0..3_000_000u32).map(|i| (i / 5) as u8).collect();
    fs::write(here.join("Été 100%.pdf"), &big).unwrap();
    fs::write(here.join("vue.png"), b"\x89PNG one").unwrap();
    let list = format!("file://{0}/%C3%89t%C3%A9%20100%25.pdf\r\nfile://{0}/vue.png\r\n", here.display());
    let (files, words) = (source("text/uri-list", list.into_bytes()), source("text/plain", b"words".into()));
    let mut hands = Hands::new();
    hands.go(5.0, 900.0);
    let mut p = Phone::open(&[]);
    let [x, y, w, h] = p.at();
    let over = (x + w / 2.0, y + h / 2.0);
    // Beside the iPhone, where that window can be reached.
    let from = |class: &str| { let [a, b, c, d] = until("a source", 3000, || windows(class).first().copied()); let at = [(a + 20.0, b + d / 2.0), (a + c - 20.0, b + d / 2.0), (a + 20.0, b + d - 20.0), (a + c - 20.0, b + d - 20.0)]; at.into_iter().find(|s| s.0 < x - 10.0 || s.0 > x + w + 10.0).expect("a free side") };
    let drag = |hands: &mut Hands, class: &str, to: (f64, f64)| {
        let at = from(class);
        hands.go(at.0, at.1); hands.pause(60); hands.button(true); hands.pause(60);
        for i in 1..=12 { let k = i as f64 / 12.0; hands.go(at.0 + (to.0 - at.0) * k, at.1 + (to.1 - at.1) * k) }
        hands.pause(350);
    };
    let says = |r: &std::sync::mpsc::Receiver<&'static str>| r.recv_timeout(Duration::from_secs(3)).unwrap_or("nothing");
    let middle = [over.0 - 60.0, over.1 - 40.0, 120.0, 80.0];
    let has = || { let mut n: Vec<String> = fs::read_dir(&there).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect(); n.sort(); n };

    // Over it and away again: nothing is left of it.
    let bare = look(middle);
    drag(&mut hands, "source-text-uri-list", over);
    let card = look(middle);
    assert!(differs(&bare, &card, None) > 50, "no card shows");
    let away = from("source-text-uri-list");
    hands.go(away.0, away.1);
    hands.pause(350);
    assert!(differs(&card, &look(middle), None) > 50, "the card stays");
    hands.button(false);
    hands.pause(200);
    let _ = files.try_iter().count();

    // Let go there, each of them gets where it belongs, and whoever gave them is told.
    drag(&mut hands, "source-text-uri-list", over);
    hands.button(false);
    assert_eq!([says(&files), says(&files)], ["read", "finished"]);
    until("the file", 3000, || (has() == ["Été 100%.pdf"]).then_some(()));
    assert!(fs::read(there.join("Été 100%.pdf")).unwrap() == big);
    assert_eq!(p.orders(), ["photos public.png:8"]);

    // What isn't a file shows no card, and isn't read.
    until("the picture as it was", 6000, || (differs(&bare, &look(middle), None) < 50).then_some(()));
    drag(&mut hands, "source-text-plain", over);
    assert!(differs(&card, &look(middle), None) > 50, "a card for a text");
    hands.button(false);
    assert_eq!(says(&words), "cancelled");

    // All is as before: a click reaches the iPhone.
    hands.pause(200);
    hands.click(over.0, over.1);
    let o = p.orders();
    assert!(o.len() == 2 && o[0].starts_with("c 0.50") && o[1].starts_with("r 0.50"), "{o:?}");
    assert!(Phone::tell(&["--close"]));
    p.over(6000);
}

/// From the menu of a file or the bubble of a screenshot: nobody looks at a terminal.
#[test]
#[ignore]
fn pictures_for_its_photos() {
    let (to, notes) = std::sync::mpsc::channel();
    let (up, ready) = std::sync::mpsc::channel();
    std::thread::spawn(move || tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async move {
        let _bus = zbus::connection::Builder::session().unwrap().serve_at("/org/freedesktop/Notifications", Notes(to)).unwrap().name("org.freedesktop.Notifications").unwrap().build().await.unwrap();
        up.send(()).unwrap();
        std::future::pending::<()>().await
    }));
    ready.recv().unwrap();
    let says = |most| notes.recv_timeout(Duration::from_millis(most)).unwrap_or((99, "nothing".into()));
    let file = |name: &str, holds: &[u8]| { let p = home().join(name); fs::write(&p, holds).unwrap(); p.to_str().unwrap().to_owned() };
    let (one, two, words) = (file("une capture é.png", b"\x89PNG one"), file("two.jpg", b"\xff\xd8\xff two"), file("words.png", b"words"));
    let send = |files: &[&String], sent: &str| Phone::command("", &[&["--photo"], &files.iter().map(|f| &f[..]).collect::<Vec<_>>()[..]].concat()).env("FAKE_SENT", sent).spawn().unwrap();
    let ends = |mut c: Child, most: u64| until("its end", most, || c.try_wait().unwrap()).success();
    let orders = || fs::read_to_string(std::env::var("FAKE_ORDERS").unwrap()).unwrap_or_default().lines().filter(|l| l.starts_with("photos")).map(str::to_owned).collect::<Vec<_>>();
    let alone = || fs::read_to_string(std::env::var("FAKE_ORDERS").unwrap() + ".sent").unwrap_or_default().len();
    let (locked, sent) = ("Unlock the iPhone: the picture goes as soon as it is open.", "Sent to the iPhone.");

    // The mirror is closed. It waits for the iPhone to be opened, and says so once.
    let began = Instant::now();
    let c = send(&[&one, &two], "locked locked there");
    assert_eq!(says(1000), (0, locked.into()));
    assert_eq!(says(3000), (41, sent.into()));
    println!("gone {:.1} s after the click, with an iPhone that is locked twice", began.elapsed().as_secs_f64());
    assert!(ends(c, 500));
    assert_eq!((orders(), alone()), (vec!["photos public.png:8 public.jpeg:7".to_owned(); 3], 3));
    // At once: a single word.
    let c = send(&[&one], "there");
    assert_eq!(says(900), (0, sent.into()));
    assert!(ends(c, 500));
    // Something else, or nothing at all: the iPhone isn't even asked.
    for (f, why) in [(words, "The iPhone only takes pictures: PNG, JPEG, HEIC or GIF."), (one.clone() + ".gone", "This picture can't be read.")] {
        let c = send(&[&one, &f], "there");
        assert_eq!(says(1000), (0, why.into()));
        assert!(!ends(c, 500));
    }
    assert_eq!(alone(), 4);
    // It can't be: it is tried twice, and said.
    let c = send(&[&one], "lost");
    assert_eq!(says(3000).1, "The picture could not be sent.");
    assert!(!ends(c, 500));
    assert_eq!((orders().len(), alone()), (6, 6));

    // The mirror is open: it goes through it, and waits for it too.
    let mut p = Phone { child: Phone::play("state searching,screen 1320 2868,locked,state ready,play 90,pause 3,unlocked", &[]), read: 0 };
    until("the mirror", 5000, || (state("locked") == true).then_some(()));
    let c = send(&[&one], "lost");
    assert_eq!(says(1500), (0, locked.into()));
    assert_eq!((says(5000), state("locked")), ((41, sent.into()), false.into()));
    assert!(ends(c, 500));
    assert_eq!((orders().len(), orders().pop().unwrap(), alone()), (7, "photos public.png:8".into(), 6));
    // Closed meanwhile: it goes on by itself.
    assert!(Phone::tell(&["--close"]));
    let c = send(&[&one], "there");
    assert_eq!(says(9000).1, sent);
    assert!(ends(c, 500));
    p.over(9000);
    assert!(notes.try_recv().is_err());
}

/// Written with a French keyboard, accents and all.
#[test]
#[ignore]
fn a_message_is_answered() {
    let (to, sent) = std::sync::mpsc::channel();
    let (up, ready) = std::sync::mpsc::channel();
    std::thread::spawn(move || tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async move {
        let _bus = zbus::connection::Builder::session().unwrap().name("org.omaphone.Notifications").unwrap().serve_at("/org/omaphone/Notifications", Cards(to)).unwrap().build().await.unwrap();
        up.send(()).unwrap();
        std::future::pending::<()>().await
    }));
    ready.recv().unwrap();
    let mut hands = Hands::new();
    let began = Instant::now();
    let mut p = Phone { child: Phone::start(&["--reply", "7"]), read: 0 };
    let [x, y, w, h] = until("the window", 3000, || windows("omaphone-reply").first().copied());
    println!("opened in {} ms", began.elapsed().as_millis());
    assert!((x + w / 2.0 - SCREEN.0 / 2.0).abs() < 2.0 && w == 420.0 && h < 220.0, "{x} {y} {w} {h}");
    hands.pause(200);
    // The keyboard is there without a click. A capital, accents of both kinds,
    // and digits that need Shift.
    let shift = 1;
    for (mods, key) in [(shift, 46), (0, 16), (0, 57), (0, 47), (0, 16), (0, 50), (0, 57), (0, 11), (0, 57), (shift, 3), (shift, 11), (0, 57), (0, 35), (0, 26), (0, 18), (0, 57), (0, 53)] { hands.key(mods, key) }
    // Held down, a key counts again.
    hands.keys.key(hands.now(), 22, 1);
    hands.pause(1000);
    hands.keys.key(hands.now(), 22, 0);
    hands.pause(150);
    assert!(Command::new("grim").args(["-g", &format!("{x},{y} {w}x{h}")]).arg(home().join("controls.png")).status().unwrap().success());
    assert!(sent.try_recv().is_err());
    hands.key(0, 28);
    let text = sent.recv_timeout(Duration::from_secs(3)).unwrap();
    let held = text.chars().rev().take_while(|c| *c == 'u').count();
    assert!((5..24).contains(&held), "{text}");
    assert_eq!(&text[..text.len() - held], "Ca va, à 20 hê !");
    p.over(3000);
    assert!(sent.try_recv().is_err(), "sent once");
    // Nobody to ask: it says so, and Escape closes it.
    let mut p = Phone { child: Phone::start(&["--reply", "7"]), read: 0 };
    until("the window", 3000, || windows("omaphone-reply").first().copied());
    hands.pause(200);
    hands.key(0, 1);
    p.over(1000);
}

/// Not a test: how many drawing turns the program gets while the session is
/// locked, then with the screen off.
#[test]
#[ignore]
fn turns_while_locked() {
    let mut hands = Hands::new();
    let p = Phone::open(&[]);
    let count = |what: &str, word: &str| { let n = p.log().matches(word).count(); sleep(Duration::from_secs(1)); println!("{what}: {} {word} in a second", p.log().matches(word).count() - n) };
    count("in use", "TURN"); count("in use", "SEEN");
    let lock = hands.lock();
    count("locked", "TURN"); count("locked", "SEEN");
    say("hl.dsp.dpms({ action = \"disable\" })");
    count("locked, screen off", "TURN"); count("locked, screen off", "SEEN");
    say("hl.dsp.dpms({ action = \"enable\" })");
    lock.unlock_and_destroy();
    hands.pause(300);
    count("back", "TURN"); count("back", "SEEN");
    println!("{:?}", p.log().lines().filter(|l| l.contains("HIDDEN")).collect::<Vec<_>>());
}

fn home() -> PathBuf { PathBuf::from(std::env::var("BENCH").expect("run by tests/whole.sh")) }
fn desktop(words: &[&str]) -> String { String::from_utf8(Command::new("hyprctl").args(words).output().unwrap().stdout).unwrap() }
/// What the compositor finds wrong in its settings. It writes it across the top of the screen.
fn complaints() -> String { desktop(&["configerrors"]).trim().into() }
fn say(what: &str) { let a = desktop(&["dispatch", what]); assert!(a.starts_with("ok"), "{what}: {a}") }
fn number(s: &str) -> i32 { s.trim_matches(|c: char| !c.is_ascii_digit() && c != '-').parse().unwrap() }
fn workspace() -> i32 { let t = desktop(&["activeworkspace", "-j"]); number(t.split("\"id\":").nth(1).unwrap().split(',').next().unwrap()) }

/// A window of this kind, as the compositor has it: x, y, width and height.
fn windows(class: &str) -> Vec<[f64; 4]> {
    let all: serde_json::Value = serde_json::from_str(&desktop(&["clients", "-j"])).unwrap();
    all.as_array().unwrap().iter().filter(|w| w["class"] == class && w["mapped"] == true).map(|w| [&w["at"][0], &w["at"][1], &w["size"][0], &w["size"][1]].map(|v| v.as_f64().unwrap())).collect()
}
fn until<T>(what: &str, most: u64, mut f: impl FnMut() -> Option<T>) -> T { let end = Instant::now() + Duration::from_millis(most); loop { if let Some(t) = f() { return t } assert!(Instant::now() < end, "never: {what}"); sleep(Duration::from_millis(10)) } }

struct Phone { child: Child, read: usize }
impl Phone {
    fn start(words: &[&str]) -> Child { Self::play("state searching,screen 1320 2868,state ready,play 90", words) }
    fn play(scene: &str, words: &[&str]) -> Child { Self::command(scene, words).spawn().unwrap() }
    fn command(scene: &str, words: &[&str]) -> Command {
        let mut c = Command::new(std::env::var("PROGRAM").unwrap_or(env!("CARGO_BIN_EXE_omaphone").into()));
        c.args(words).env("FAKE_SCENE", scene).env("OMAPHONE_NOTIFY", home().join("notify")).env("OMAPHONE_LOG", home().join(format!("log{}", words.join("")))).env("OMAPHONE_TAP", format!("@{}", home().join("tap").display())).env("OMAPHONE_QUICK", format!("@{}", home().join("quick").display())).env("OMAPHONE_PACE", format!("@{}", home().join("pace").display())).env("OMAPHONE_ROOM", format!("@{}", home().join("room").display())).env("OMAPHONE_SIZE", format!("@{}", home().join("size").display())).env("OMAPHONE_SLOW", format!("@{}", home().join("slow").display())).env("OMAPHONE_COUNT", format!("@{}", home().join("count").display())).env("OMAPHONE_BACK", format!("@{}", home().join("back").display())).env("OMAPHONE_LOST", format!("@{}", home().join("lost").display()));
        c
    }
    fn open(words: &[&str]) -> Self {
        let mut p = Self { child: Self::start(words), read: 0 };
        until("a window", 5000, || (!windows("omaphone").is_empty()).then_some(()));
        until("the picture", 5000, || p.log().contains("SEEN").then_some(()));
        sleep(Duration::from_millis(700)); // the arrival goes
        p.orders();
        p
    }
    fn log(&self) -> String { fs::read_to_string(home().join("log")).unwrap_or_default() }
    fn at(&self) -> [f64; 4] { let w = windows("omaphone"); assert_eq!(w.len(), 1, "{w:?}"); w[0] }
    /// What the iPhone was asked since the last time.
    fn orders(&mut self) -> Vec<String> {
        sleep(Duration::from_millis(150));
        let all: Vec<String> = fs::read_to_string(std::env::var("FAKE_ORDERS").unwrap()).unwrap_or_default().lines().map(str::to_owned).collect();
        let new = all[self.read.min(all.len())..].iter().filter(|l| *l != "key" && !l.starts_with("watched ") && !l.starts_with("clip ") && *l != "pull" && !l.starts_with("light ")).cloned().collect();
        self.read = all.len();
        new
    }
    /// It is asked something from the command line, as the bar does.
    fn tell(words: &[&str]) -> bool { let mut c = Self::start(words); let end = Instant::now() + Duration::from_secs(4); while Instant::now() < end { if let Some(s) = c.try_wait().unwrap() { return s.success() } sleep(Duration::from_millis(10)) } let _ = c.kill(); panic!("{words:?} never came back") }
    fn over(&mut self, most: u64) { let s = until("its end", most, || self.child.try_wait().unwrap()); assert!(s.success()) }
}
/// A click on one of the controls, by its name, once they are out.
fn control(hands: &mut Hands, p: &Phone, log: &str, name: &str) {
    let [x, y, w, h] = p.at();
    hands.go(x + w / 2.0, y + h / 2.0);
    hands.go(x + w / 2.0, y + h * 0.035);
    hands.pause(700);
    let log = fs::read_to_string(home().join(log)).unwrap();
    let at: Vec<f64> = log.lines().rev().find_map(|l| l.split_once(&format!("KNOB {name} "))).expect(name).1.split(' ').map(|v| v.parse().unwrap()).collect();
    hands.click(x + at[0], y + at[1]);
}
impl Drop for Phone {
    fn drop(&mut self) {
        // The real iPhone gets its light and its lock back first, however the trial ended.
        if std::env::var_os("OMAPHONE_ENGINE").is_none() && matches!(self.child.try_wait(), Ok(None)) && let Ok(mut c) = Self::command("", &["--close"]).spawn() {
            let end = Instant::now() + Duration::from_secs(9);
            while matches!(self.child.try_wait(), Ok(None)) && Instant::now() < end { sleep(Duration::from_millis(20)) }
            let _ = c.kill().and_then(|_| c.wait().map(|_| ()));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Its controls lie above the iPhone, and move the window. Under the desktop's bar nobody
/// could reach them any more: it comes back from there.
#[test]
#[ignore]
fn held_by_what_is_above() {
    let mut hands = Hands::new();
    hands.go(5.0, 900.0);
    let mut p = Phone::open(&[]);
    let [_, _, w, h] = p.at();
    let put = |x: f64, y: f64| { say(&format!("hl.dsp.window.move({{ x = {x}, y = {y}, window = \"class:omaphone\" }})")); sleep(Duration::from_millis(400)) };
    let near = |p: &Phone, x: f64, y: f64| { let at = p.at(); (at[0] - x).abs() < 2.0 && (at[1] - y).abs() < 2.0 };
    // Left where it was put, until the pointer comes to it.
    put(400.0, -30.0);
    assert!(near(&p, 400.0, -30.0), "{:?}", p.at());
    hands.go(400.0 + w / 2.0, 300.0);
    until("back below the bar", 1500, || near(&p, 400.0, 32.0).then_some(()));
    // Anywhere else it stays, though part of it can't be seen.
    hands.go(5.0, 900.0);
    put(SCREEN.0 - w / 2.0, 500.0);
    hands.go(SCREEN.0 - w / 4.0, 700.0);
    hands.pause(400);
    assert!(near(&p, SCREEN.0 - w / 2.0, 500.0), "{:?}", p.at());
    // By the dots between the buttons, beside them, and on its edge.
    hands.go(5.0, 900.0);
    put(400.0, 200.0);
    let (mut x, mut y) = (400.0, 200.0);
    for (name, dx, dy) in [("controls", w * 0.55, h * 0.027), ("beside", 6.0, h * 0.027), ("edge", 5.0, h * 0.6)] {
        hands.go(x + dx, y + dy);
        hands.pause(400);
        hands.button(true);
        for i in 1..=10 { hands.go(x + dx + 9.0 * i as f64, y + dy - 6.0 * i as f64) }
        hands.button(false);
        hands.pause(300);
        (x, y) = (x + 90.0, y - 60.0);
        assert!(near(&p, x, y), "{name}: {:?}, not {x} {y}", p.at());
        hands.go(5.0, 900.0);
        hands.pause(200);
        if name == "controls" { put(400.0, 260.0); (x, y) = (400.0, 260.0) }
    }
    assert_eq!(p.orders(), [""; 0], "none of this is for the iPhone");
    // What lies at its top is its own: its island gets the click, and nothing comes out.
    hands.go(x + w / 2.0, y + h * 0.085);
    hands.pause(500);
    hands.click(x + w / 2.0, y + h * 0.085);
    let o = p.orders();
    assert!(o.len() == 2 && o[0].starts_with("c 0.50") && o[1].starts_with("r 0.50"), "{o:?}");
    assert!(!p.log().contains("KNOB Home") || p.log().lines().filter(|l| l.contains("KNOB Home")).count() == 1, "the controls came too");
    assert!(tell_closes(&mut p));
}
/// Closed from elsewhere, as the bar does.
fn tell_closes(p: &mut Phone) -> bool { let done = Phone::tell(&["--close"]); p.over(6000); done }

#[test]
#[ignore]
fn the_whole_program() {
    let mut hands = Hands::new();
    hands.go(5.0, 900.0);
    let began = Instant::now();
    let mut p = Phone::open(&[]);
    println!("opened, with a picture, in {} ms", began.elapsed().as_millis() - 700);

    // Where the rules say, and with the iPhone's own shape.
    let [x, y, w, h] = p.at();
    assert!((x + w - (SCREEN.0 - 24.0)).abs() < 2.0 && (y - 36.0).abs() < 2.0, "{:?}", p.at());
    let side = (w - (h - w * 2868.0 / 1320.0)).max(0.0); // the metal around it
    assert!(side > 0.8 * w, "{w} {h}");

    // In front, a tap on the touchpad doesn't wait to see whether a drag follows.
    // Anywhere else it is as the config has it.
    let waits = || desktop(&["getoption", "input:touchpad:tap_and_drag", "-j"]).contains("\"bool\": true");
    until("taps that don't wait", 1000, || (!waits()).then_some(()));

    // A finger where the pointer clicks.
    hands.click(x + w / 2.0, y + h / 2.0);
    let o = p.orders();
    assert_eq!(o.len(), 2, "{o:?}");
    assert!(o[0].starts_with("c 0.50") && o[1].starts_with("r 0.50"), "{o:?}");
    // Dragged, then held still.
    hands.go(x + w / 2.0, y + h * 0.7); hands.button(true);
    for i in 0..20 { hands.go(x + w / 2.0, y + h * (0.7 - 0.02 * i as f64)) }
    hands.button(false);
    let o = p.orders();
    assert!(o.len() > 8 && o.last().unwrap().starts_with("r 0.5"), "{o:?}");
    // Two fingers slide what is under the pointer.
    hands.go(x + w / 2.0, y + h / 2.0);
    hands.slide(0.0, 120.0);
    hands.pause(250);
    let o = p.orders();
    assert!(o.iter().filter(|l| l.starts_with("c ")).count() > 5 && o.iter().any(|l| l.starts_with("r ")), "{o:?}");

    // Three fingers are the iPhone's where it is, and the desktop's beside it, though nothing else is open there.
    let swipe = |way: &str| say(&format!("(function() swipe(\"{way}\"); return hl.dsp.no_op() end)()"));
    let console = || desktop(&["monitors", "-j"]).contains("special:qconsole");
    for way in ["3 left", "3 right", "3 up", "3 down"] { swipe(way) }
    hands.pause(200);
    assert!(workspace() == 1 && !console());
    hands.go(x / 2.0, y + h / 2.0);
    hands.pause(100);
    swipe("3 right");
    until("the workspace beside", 1000, || (workspace() == 2).then_some(()));
    swipe("3 left");
    until("the iPhone's own", 1000, || (workspace() == 1).then_some(()));
    swipe("3 up");
    until("the console", 1000, || console().then_some(()));
    swipe("3 up");
    until("the console gone", 1000, || (!console()).then_some(()));
    say("hl.dsp.focus({ window = \"class:omaphone\" })");
    hands.go(x + w / 2.0, y + h / 2.0);
    p.orders();

    // What is typed goes by the place of the keys, and the iPhone's own layout.
    hands.key(0, 16); // A on this keyboard, Q on others
    hands.key(1, 30);
    assert_eq!(p.orders(), ["k 20 1", "k 20 0", "k 225 1", "k 4 1", "k 4 0", "k 225 0"].map(String::from).to_vec().into_iter().filter(|l| !l.starts_with("k 225")).collect::<Vec<_>>());

    // Smaller, three times over, and it stays so wherever it goes.
    for _ in 0..3 { hands.key(CTRL, 74); hands.pause(350) }
    let small = p.at();
    assert!(small[3] < h - 100.0, "{small:?} after {h}");
    for _ in 0..3 { say("hl.dsp.window.move({ x = -40, y = 20, relative = true, window = \"class:omaphone\" })"); hands.pause(120) }
    let mut away = Command::new("foot").args(["-T", "other", "sh", "-c", "sleep 60"]).spawn().unwrap();
    until("the other window", 3000, || (!windows("foot").is_empty()).then_some(()));
    until("taps as they were", 1000, || waits().then_some(()));
    say("(function() assert(swipes[\"3 up\"].action == \"special\", \"the console no longer follows the fingers\"); return hl.dsp.no_op() end)()");
    hands.pause(300);
    say("hl.dsp.focus({ window = \"class:omaphone\" })");
    hands.pause(300);
    let moved = p.at();
    assert_eq!((moved[2], moved[3]), (small[2], small[3]));
    assert!(!waits());
    // Read again, the config has the last word, and so has the window in front.
    assert!(desktop(&["reload"]).starts_with("ok"));
    assert_eq!(complaints(), "", "Hyprland has something against its settings");
    hands.pause(300);
    assert!(!waits());
    assert!((moved[0] - small[0] + 120.0).abs() < 2.0, "{small:?} {moved:?}");
    // The compositor may give it another size: it is taken, with the shape kept.
    say("hl.dsp.window.resize({ x = 330, y = 700, window = \"class:omaphone\" })");
    hands.pause(500);
    let other = p.at();
    assert!((other[2] / other[3] - w / h).abs() < 0.02, "{other:?} {w} {h}");
    for _ in 0..3 { hands.key(CTRL, 78); hands.pause(350) }
    assert!(p.at()[3] > other[3] + 60.0, "{:?}", p.at());
    p.orders();

    // The controls come out above the iPhone when the pointer goes there.
    let [x, y, w, h] = p.at();
    hands.go(x + w / 2.0, y + h / 2.0);
    hands.go(x + w / 2.0, y + h * 0.035);
    hands.pause(700);
    let picture = home().join("controls.png");
    assert!(Command::new("grim").args(["-g", &format!("{},{} {}x{}", x, y, w, h)]).arg(&picture).status().unwrap().success());
    assert!(p.orders().is_empty());

    // It lies down inside the screen, then stands up again where it was.
    hands.go(20.0, 900.0);
    say("hl.dsp.focus({ window = \"class:omaphone\" })");
    hands.key(CTRL | ALT, 105);
    until("lying down", 3000, || { let [_, _, w, h] = p.at(); (w > h * 1.6).then_some(()) });
    hands.pause(700);
    let flat = p.at();
    assert!(flat[0] >= 0.0 && flat[1] >= 0.0 && flat[0] + flat[2] <= SCREEN.0 + 1.0 && flat[1] + flat[3] <= SCREEN.1 + 1.0, "{flat:?}");
    hands.key(CTRL | ALT, 106);
    until("standing up", 3000, || { let [_, _, w, h] = p.at(); (h > w * 1.6).then_some(()) });
    assert_eq!(p.orders(), ["turn left", "turn right"]);

    // From another workspace, the bar's click goes to it, and leaves it open.
    say("hl.dsp.focus({ workspace = 2 })");
    hands.pause(600);
    assert_eq!(workspace(), 2);
    assert!(p.log().contains("HIDDEN"), "nobody sees it, and it goes on");
    assert!(Phone::tell(&[]));
    until("its workspace", 3000, || (workspace() == 1).then_some(()));
    assert_eq!(windows("omaphone").len(), 1);
    // An app asked for from a notification opens in the same one.
    assert!(Phone::tell(&["--open", "com.apple.calculator"]));
    assert_eq!(p.orders(), ["open com.apple.calculator"]);
    assert!(!Phone::tell(&["--open", "../../etc/passwd"]));
    assert_eq!(windows("omaphone").len(), 1);

    // Closed, it is gone at once, though the iPhone takes a moment to get its
    // light back.
    let asked = Instant::now();
    assert!(Phone::tell(&["--toggle"]));
    until("no window", 1000, || windows("omaphone").is_empty().then_some(()));
    println!("gone in {} ms, program and all in {} ms", asked.elapsed().as_millis(), { p.over(9000); asked.elapsed().as_millis() });
    assert_eq!(p.orders(), ["quit"]);
    assert!(Phone::tell(&["--close"]), "nothing to close is no mistake");
    assert!(windows("omaphone").is_empty());
    until("taps as they were", 1000, || waits().then_some(()));
    let _ = away.kill();
    let _ = away.wait();
}

/// The sliders, with a pad that is pressed and slid across as a hand does it.
#[test]
#[ignore]
fn sliders_by_hand() {
    let mut hands = Hands::new();
    let mut p = Phone::open(&[]);
    let [x, y, w, h] = p.at();
    // The controls, then their settings.
    hands.go(x + w / 2.0, y + h / 2.0);
    hands.key(0, 59);
    hands.pause(500);
    p.orders();
    let light = || fs::read_to_string(std::env::var("FAKE_ORDERS").unwrap()).unwrap_or_default().lines().filter_map(|l| l.strip_prefix("light ")).map(|l| l.parse::<i32>().unwrap()).collect::<Vec<_>>();
    let at = |p: &Phone, n: u8| -> [f64; 4] { let log = p.log(); let l = log.lines().rev().find_map(|l| l.split_once(&format!("SLIDER {n} "))).expect("the settings"); let v: Vec<f64> = l.1.split(' ').map(|v| v.parse().unwrap()).collect(); [x + v[0], y + v[1], v[2], v[3]] };
    let place = at(&p, 1);
    let on = |part: f64| (place[0] + 7.0 + part * (place[2] - 14.0), place[1] + place[3] / 2.0);
    println!("before: {:?}, the slider at {place:?} in {:?}", light(), [x, y, w, h]);
    let drag = |hands: &mut Hands, name: &str, which: u32, from: f64, to: f64, out: bool| {
        let was = light().len();
        let (a, b) = (on(from), on(to));
        hands.go(a.0, a.1);
        hands.pause(120);
        let press = |hands: &mut Hands, s| { hands.pointer.button(hands.now(), which, s); hands.pointer.frame(); hands.pause(12) };
        press(hands, ButtonState::Pressed);
        for i in 1..=30 { let t = i as f64 / 30.0; hands.go(a.0 + (b.0 - a.0) * t, a.1 + 3.0 * t); }
        if out { for i in 1..=6 { hands.go(b.0 + 9.0 * i as f64, b.1) } hands.pause(60) }
        hands.pause(80);
        press(hands, ButtonState::Released);
        hands.pause(400);
        println!("{name}: {:?}", &light()[was..]);
        light()[was..].last().copied()
    };
    let up = drag(&mut hands, "pressed, from its end", 0x110, 0.0, 0.5, false);
    let down = drag(&mut hands, "and back", 0x110, 0.5, 0.0, false);
    let away = drag(&mut hands, "let go outside of the window", 0x110, 0.0, 1.0, true);
    drag(&mut hands, "back", 0x110, 1.0, 0.0, false);
    let two = drag(&mut hands, "with two fingers on the pad", 0x111, 0.0, 0.5, false);
    assert_eq!((up, down, away, two), (Some(8), Some(0), Some(16), Some(8)), "{}", light().len());
    assert!(complaints().is_empty());
}

/// Opened again while it is still leaving: at whatever moment that is, there is
/// a mirror in the end, and one only.
#[test]
#[ignore]
fn closed_and_opened_at_once() {
    let all = |class: &str| windows(class).len();
    let mut open: Vec<Child> = vec![Phone::start(&[])];
    until("a window", 5000, || (all("omaphone") == 1).then_some(()));
    for round in 0..50 {
        // More often in the first moments, while it still has its window.
        let after = Duration::from_micros(round * round * 25);
        // The shortcut closes it and opens it with the same words.
        let words: [&[&str]; 2] = if round % 2 == 0 { [&["--close"], &[]] } else { [&["--toggle"]; 2] };
        assert!(Phone::tell(words[0]));
        sleep(after);
        open.push(Phone::start(words[1]));
        until(&format!("a window again, {after:?} after"), 3000, || { open.retain_mut(|c| c.try_wait().unwrap().is_none()); (all("omaphone") == 1 && open.len() == 1).then_some(()) });
        sleep(Duration::from_millis(60));
        assert_eq!((all("omaphone"), open[0].try_wait().unwrap()), (1, None), "{after:?} after");
    }
    assert!(Phone::tell(&["--close"]));
    assert!(open.remove(0).wait().unwrap().success());
}

/// What shows in a part of the screen: its size in pixels, and their colours.
fn look([x, y, w, h]: [f64; 4]) -> (usize, usize, Vec<u8>) {
    let shot = Command::new("grim").args(["-t", "ppm", "-g", &format!("{x:.0},{y:.0} {w:.0}x{h:.0}"), "-"]).output().unwrap().stdout;
    let head: Vec<&[u8]> = shot.splitn(4, |b| *b == b'\n' || *b == b' ').collect();
    let n = |b: &[u8]| std::str::from_utf8(b).unwrap().parse::<usize>().unwrap();
    (n(head[1]), n(head[2]), head[3].splitn(2, |b| *b == b'\n').nth(1).unwrap().to_vec())
}

/// Where two looks differ, and how each is there, seen from too far to be read.
fn apart((w, h, a): &(usize, usize, Vec<u8>), (_, _, b): &(usize, usize, Vec<u8>)) -> String {
    let light = |d: &[u8], c: usize, r: usize| {
        let all: Vec<usize> = (r * h / 40..(r + 1) * h / 40).flat_map(|y| (c * w / 36..(c + 1) * w / 36).map(move |x| (y * w + x) * 3 + 1)).map(|i| d[i] as usize).collect();
        b" .:-=+*#%@"[(all.iter().sum::<usize>() / all.len().max(1) * 10 / 256).min(9)] as char
    };
    (0..40).map(|r| { let [x, y] = [a, b].map(|d| (0..36).map(|c| light(d, c, r)).collect::<String>()); format!("{r:2} |{x}| {} |{y}|\n", if x == y { ' ' } else { '*' }) }).collect()
}

/// When something else was at the top of the screen, such as a banner: from and to,
/// in milliseconds, and where. Told apart from what is there once the app has
/// opened, before iOS shows any. Something may be asked for in between.
fn at_the_top([x, y, w, h]: [f64; 4], began: Instant, until: u64, mut meanwhile: impl FnMut(u64)) -> Vec<(u64, u64, String)> {
    let mut seen = Vec::new();
    while began.elapsed() < Duration::from_millis(until) {
        meanwhile(began.elapsed().as_millis() as u64);
        seen.push((began.elapsed().as_millis() as u64, look([x, y, w, h * 0.2])))
    }
    let end = seen[seen.len() - 1].0;
    let last = seen.iter().find(|s| s.0 >= 1300).expect("looked at for longer").1.clone();
    let (wide, high) = (last.0, last.1);
    // The parts of it that aren't the same, in hundredths of the whole.
    let other = |d: &[u8]| {
        let rows: Vec<usize> = (0..high).filter(|r| (0..wide).filter(|c| { let i = (r * wide + c) * 3; (0..3).any(|k| d[i + k].abs_diff(last.2[i + k]) > 24) }).count() * 4 > wide).collect();
        (rows.len() * 50 > high * 5).then(|| format!("{:.1} to {:.1} % down", rows[0] as f64 * 20.0 / high as f64, rows[rows.len() - 1] as f64 * 20.0 / high as f64))
    };
    let (mut all, mut from): (Vec<(u64, u64, String)>, Option<(u64, String)>) = (Vec::new(), None);
    for (t, d) in &seen {
        match (other(&d.2), &mut from) { (Some(at), None) => from = Some((*t, at)), (Some(at), Some(f)) if *t < f.0 + 700 => f.1 = at, (None, Some(_)) => { let f = from.take().unwrap(); all.push((f.0, *t, f.1)) } _ => {} }
    }
    if let Some(f) = from { all.push((f.0, end, f.1)) }
    if let Some((a, b)) = std::env::var("ROWS").ok().and_then(|r| r.split_once('-').map(|(a, b)| (a.parse::<u64>().unwrap(), b.parse::<u64>().unwrap()))) {
        for (t, d) in seen.iter().filter(|s| (a..b).contains(&s.0)) { println!("  {t}: {}", other(&d.2).unwrap_or("nothing".into())) }
    }
    println!("{} looks", seen.len());
    all
}

/// How much of two looks isn't the same, in hundredths, around a point or everywhere.
fn differs((w, h, a): &(usize, usize, Vec<u8>), (v, g, b): &(usize, usize, Vec<u8>), around: Option<(f64, f64, f64)>) -> usize {
    if (w, h) != (v, g) { return 100 }
    let [l, t, r, d] = around.map_or([0, 0, *w, *h], |(x, y, far)| [(x - far).max(0.0) as usize, (y - far).max(0.0) as usize, ((x + far) as usize).min(*w), ((y + far) as usize).min(*h)]);
    let all = ((r - l) * (d - t)).max(1);
    let other = (t..d).flat_map(|y| (l..r).map(move |x| (y * w + x) * 3)).filter(|&i| (0..3).any(|k| a[i + k].abs_diff(b[i + k]) > 40)).count();
    (other * 100).div_ceil(all)
}

#[test]
fn what_changed_is_seen() {
    let (w, h) = (300, 600);
    let was = (w, h, vec![40u8; w * h * 3]);
    // A square of 40 points a side, lit.
    let lit = |x: usize, y: usize| { let mut d = was.2.clone(); for r in y..y + 40 { d[(r * w + x) * 3..(r * w + x + 40) * 3].fill(200) } (w, h, d) };
    assert_eq!(differs(&was, &was, None), 0);
    assert!(differs(&was, &lit(100, 100), Some((120.0, 120.0, 30.0))) > 30);
    assert_eq!(differs(&was, &lit(100, 100), Some((120.0, 400.0, 30.0))), 0);
    assert_eq!(differs(&was, &lit(100, 100), None), 1);
    assert_eq!(differs(&was, &(h, w, was.2.clone()), None), 100, "it was turned");
}

/// The keys that write this letter, by their place on a French keyboard.
fn french(c: char) -> Option<Vec<u32>> {
    if let Some(i) = "âêîôû".chars().position(|h| h == c) { return Some([vec![26], french("aeiou".chars().nth(i)?)?].concat()) }
    [" azertyuiop", "qsdfghjklm", "wxcvbn,;:!"].iter().zip([15, 30, 44]).find_map(|(row, first)| row.chars().position(|r| r == c && r != ' ').map(|i| first + i as u32))
        .or(match c { ' ' => Some(57), 'é' => Some(3), '\'' => Some(5), 'è' => Some(8), 'ç' => Some(10), 'à' => Some(11), 'ù' => Some(40), _ => None }).map(|k| vec![k])
}

/// Step by step, for whoever looks at each picture first: they say in the file `do` of the
/// folder BY_HAND what comes next, a line for each, and `said` tells how it went. Places are
/// in the iPhone's points. Nothing is touched nor typed where it isn't as they saw it last,
/// nor on an iPhone that has got locked. Looks in the middle of a message don't count, since
/// nobody saw them: once, somebody took the iPhone in hand, and typing went on in
/// another app. APP=<what is opened>. After three minutes without
/// a word it is over: the iPhone gets its light and its lock back.
#[test]
#[ignore]
fn by_hand() {
    let mut hands = Hands::new();
    hands.go(5.0, 900.0);
    let (place, app) = (PathBuf::from(std::env::var("BY_HAND").expect("BY_HAND=<folder>")), std::env::var("APP").expect("APP=<what is opened>"));
    let log = home().join(format!("log--open{app}"));
    let read = || fs::read_to_string(&log).unwrap_or_default();
    let mut p = Phone { child: Phone::start(&["--open", &app]), read: 0 };
    until("its picture", 25_000, || read().contains(" OPEN true").then_some(()));
    let answer = |what: &str| { fs::write(place.join("new"), what).unwrap(); fs::rename(place.join("new"), place.join("said")).unwrap() };
    let (mut seen, mut looks, mut idle, mut pace, mut before) = (None::<(usize, usize, Vec<u8>)>, 0, Instant::now(), 60, Vec::<u32>::new());
    let open = || read().lines().rev().find_map(|l| l.split_once(" OPEN ").map(|(_, o)| o.starts_with("true"))) == Some(true);
    answer("it is open");
    'all: while idle.elapsed() < Duration::from_secs(180) {
        if let Some(s) = p.child.try_wait().unwrap() { answer(&format!("the mirror ended: {s}")); return }
        let Ok(asked) = fs::read_to_string(place.join("do")) else { hands.pause(40); continue };
        fs::remove_file(place.join("do")).unwrap();
        let mut said = Vec::new();
        // What they had before them when they asked for all of this.
        let mut known_to_them = seen.clone();
        'lines: for line in asked.lines() {
            let words: Vec<&str> = line.split_whitespace().collect();
            let number = |i: usize| words.get(i).and_then(|w| w.parse::<f64>().ok()).unwrap_or_else(|| panic!("{line}"));
            // Where its screen is, on the desktop.
            let [x, y, ..] = p.at();
            let g: Vec<f64> = read().lines().rev().find_map(|l| l.split_once("GLASS ")).unwrap().1.split(' ').map(|v| v.parse().unwrap()).collect();
            let glass = [x + g[0], y + g[1], g[2], g[3]];
            let point = |x: f64, y: f64| (glass[0] + glass[2] * x / 440.0, glass[1] + glass[3] * y / 956.0);
            match words[..] {
                ["end"] => { said.push("over".into()); answer(&said.join("\n")); break 'all }
                ["wait", _] => hands.pause(number(1) as u64),
                // Between two keys, besides the 60 ms that each takes.
                ["pace", _] => pace = number(1) as u64,
                // What is pressed before each space, from now on.
                ["before", ..] => before = words[1..].iter().map(|w| w.parse().unwrap()).collect(),
                ["look"] => {
                    hands.go(5.0, 900.0);
                    let (mut now, end) = (look(glass), Instant::now() + Duration::from_secs(3));
                    while Instant::now() < end { hands.pause(250); let next = look(glass); let calm = differs(&now, &next, None) == 0; now = next; if calm { break } }
                    looks += 1;
                    let file = place.join(format!("look-{looks}.ppm"));
                    fs::write(&file, [format!("P6 {} {} 255\n", now.0, now.1).as_bytes(), &now.2].concat()).unwrap();
                    said.push(format!("{}", file.display()));
                    seen = Some(now);
                }
                ["tap", ..] | ["slide", ..] | ["type", ..] | ["erase", ..] | ["enter"] | ["press", ..] => {
                    // Escape and the four arrows, and what a French keyboard writes with a key or two.
                    let known = match words[0] { "press" => words[1..].iter().all(|w| ["1", "103", "105", "106", "108"].contains(w)), "type" => line.to_lowercase().chars().all(|c| french(c).is_some()), _ => true };
                    if !known { said.push(format!("REFUSED {line}: there is a key it doesn't know")); break }
                    let open_ = open();
                    let (Some(was), Some(theirs)) = (&seen, &known_to_them) else { said.push(format!("REFUSED {line}: nobody looked")); break };
                    let now = look(glass);
                    let part = now.1 as f64 / 956.0;
                    let there = if matches!(words[0], "tap" | "slide") { differs(was, &now, Some((number(1) * part, number(2) * part, 26.0 * part))) } else { 0 };
                    let whole = differs(was, &now, None).max(differs(theirs, &now, None));
                    if !open_ || there > 4 || whole > 12 { said.push(format!("REFUSED {line}: open {open_}, {there} % of it changed there, {whole} % in all")); break }
                    // The same again on the way, since a line takes seconds.
                    let elsewhere = || !open() || differs(theirs, &look(glass), None) > 12;
                    match words[0] {
                        "tap" => { let (x, y) = point(number(1), number(2)); hands.click(x, y); hands.go(5.0, 900.0) }
                        "slide" => { let (x, y) = point(number(1), number(2)); hands.go(x, y); hands.pause(60); hands.glide(0.0, number(3), 30); hands.pause(500); hands.go(5.0, 900.0) }
                        "erase" => for i in 0..number(1) as usize {
                            if i % 8 == 7 && elsewhere() { said.push(format!("STOPPED {line}: it shows something else")); break 'lines }
                            hands.key(0, 14); hands.pause(60)
                        },
                        "enter" => hands.key(0, 28),
                        "press" => for w in &words[1..] { hands.key(0, w.parse().unwrap()) },
                        _ => for c in line.trim_start().strip_prefix("type ").unwrap().chars() {
                            if c == ' ' && elsewhere() { said.push(format!("STOPPED {line}: it shows something else")); break 'lines }
                            if c == ' ' { for k in &before { hands.key(0, *k) } }
                            for k in french(c.to_lowercase().next().unwrap()).unwrap() {
                                if c.is_uppercase() { hands.keys.key(hands.now(), 42, 1); hands.pause(40) }
                                hands.key(c.is_uppercase() as u32, k);
                                if c.is_uppercase() { hands.keys.key(hands.now(), 42, 0) }
                            }
                            hands.pause(pace);
                        },
                    }
                    said.push(format!("done {line}"));
                    // It has to be looked at again before the next one that changes something.
                    if words[0] == "tap" { (seen, known_to_them) = (None, None) }
                }
                _ => { said.push(format!("REFUSED {line}: what is that?")); break }
            }
        }
        answer(&said.join("\n"));
        idle = Instant::now();
    }
    assert!(Phone::tell(&["--close"]));
    p.over(9000);
}

/// The keys of the iPhone's Calculator, by its five orange ones on the right:
/// the four columns and the five rows, as parts of the screen.
fn calculator((w, h, dots): &(usize, usize, Vec<u8>)) -> Option<([f64; 4], [f64; 5])> {
    let orange = |x: usize, y: usize| { let p = &dots[(y * w + x) * 3..]; p[0] > 200 && (90..190).contains(&p[1]) && p[2] < 90 };
    let (mut rows, mut from, mut sides) = (Vec::new(), None, (*w, 0));
    for y in h * 2 / 5..*h {
        let hit: Vec<usize> = (w * 7 / 10..*w).filter(|x| orange(*x, y)).collect();
        if hit.len() > w / 20 { from.get_or_insert(y); sides = (sides.0.min(hit[0]), sides.1.max(hit[hit.len() - 1])) }
        else if let Some(f) = from.take() && y - f > h / 30 { rows.push((f + y) as f64 / 2.0 / *h as f64) }
    }
    let rows: [f64; 5] = rows.try_into().ok()?;
    let step = (rows[4] - rows[0]) / 4.0;
    if rows.windows(2).any(|r| (r[1] - r[0] - step).abs() > step * 0.1) { return None }
    let last = (sides.0 + sides.1) as f64 / 2.0 / *w as f64;
    let part = (2.0 * last - 1.0) / 3.0;
    Some(([1.0 - last, 1.0 - last + part, last - part, last], rows))
}

/// With the real iPhone, which tests/real.sh makes sure nobody holds. Only its
/// Calculator is opened, and nothing is touched before it is recognised: a tap
/// in the dark may land anywhere.
#[test]
#[ignore]
fn with_the_iphone() {
    let mut hands = Hands::new();
    hands.go(5.0, 900.0);
    let log = home().join("log--opencom.apple.calculator");
    let read = || fs::read_to_string(&log).unwrap_or_default();
    // Whatever happens, what was noted is kept.
    struct Keep(PathBuf);
    impl Drop for Keep { fn drop(&mut self) { let _ = fs::copy(&self.0, std::env::var("REPORT").expect("REPORT=<file>")); } }
    let _keep = Keep(log.clone());
    let mut p = Phone { child: Phone::start(&["--open", "com.apple.calculator"]), read: 0 };
    until("the Calculator is asked for", 12_000, || read().contains("ORDER Open").then_some(()));
    hands.pause(2500);
    let glass: Vec<f64> = read().lines().rev().find_map(|l| l.split_once("GLASS ")).unwrap().1.split(' ').map(|v| v.parse().unwrap()).collect();
    let [x, y, ..] = p.at();
    let glass = [x + glass[0], y + glass[1], glass[2], glass[3]];
    let first = look(glass);
    let keys = calculator(&first);
    println!("Calculator: {keys:?}");
    if let Some((columns, rows)) = keys {
        let place = |c: usize, r: usize| (glass[0] + glass[2] * columns[c], glass[1] + glass[3] * rows[r]);
        let still = |hands: &mut Hands| hands.pause(600);
        still(&mut hands);
        let taps = [(0, 3), (1, 3), (2, 3), (0, 2), (1, 2), (2, 2), (0, 1), (1, 1)]; // 1 to 8
        if std::env::var("TAPS").is_err() {
            let between = |usual| std::env::var("BETWEEN").ok().and_then(|b| b.parse().ok()).unwrap_or(usual);
            // As a mouse clicks, or held for as long as a touchpad's driver says.
            let held = std::env::var("HELD").ok().and_then(|h| h.parse::<u64>().ok());
            let press = |hands: &mut Hands, (x, y): (f64, f64)| match held { None => hands.click(x, y), Some(0) => hands.tap(x, y), Some(ms) => { hands.go(x, y); hands.button(true); hands.pause(ms); hands.button(false) } };
            let some = std::env::var("MANY").ok().and_then(|n| n.parse().ok()).unwrap_or(taps.len());
            for (c, r) in &taps[..some] { press(&mut hands, place(*c, *r)); hands.pause(between(550)) }
            // As many taken away again.
            for _ in 0..some { press(&mut hands, place(0, 0)); hands.pause(between(350)) }
        }
        hands.go(5.0, 900.0);
        // A digit, and whether the picture answers. It is taken away again.
        let answers = |hands: &mut Hands| {
            let size = |l: &str| l.split_once("PIC ").and_then(|(_, r)| r.split_once(' ')).and_then(|(_, s)| s.parse::<usize>().ok());
            let sizes = |t: &str| t.lines().filter_map(size).collect::<Vec<_>>();
            let n = read().len();
            hands.pause(400);
            let still = sizes(&read()[n..]).into_iter().max().unwrap_or(1500);
            let n = read().len();
            let (x, y) = place(1, 2);
            hands.click(x, y);
            hands.pause(400);
            let most = sizes(&read()[n..]).into_iter().max().unwrap_or(0);
            if most > still + 700 { let (x, y) = place(0, 0); hands.click(x, y); hands.pause(300) }
            hands.go(5.0, 900.0);
            println!("still {still}, touched {most}");
            most > still + 700
        };
        let id = p.child.id();
        let spent = || -> u64 { fs::read_dir(format!("/proc/{id}/task")).unwrap().filter_map(|t| fs::read_to_string(t.ok()?.path().join("schedstat")).ok()?.split(' ').next()?.parse::<u64>().ok()).sum() };
        if let Ok(away) = std::env::var("AWAY") {
            say("hl.dsp.focus({ workspace = 2 })");
            let was = spent();
            sleep(Duration::from_secs(away.parse().unwrap()));
            println!("unseen, it takes {:.2} % of a core", (spent() - was) as f64 / away.parse::<f64>().unwrap() / 1e7);
            let (n, back) = (read().len(), Instant::now());
            say("hl.dsp.focus({ workspace = 1 })");
            until("a picture again", 40_000, || read()[n..].contains("SEEN").then_some(()));
            println!("{away} s on another workspace: a picture {} ms after", back.elapsed().as_millis());
            hands.pause(1000);
            println!("it answers: {}", answers(&mut hands));
        }
        // As if the computer were out of reach for a while.
        if let Ok(cut) = std::env::var("CUT") {
            let to = |signal: &str| assert!(Command::new("kill").args([signal, &p.child.id().to_string()]).status().unwrap().success());
            to("-STOP");
            sleep(Duration::from_secs(cut.parse().unwrap()));
            let (n, back) = (read().len(), Instant::now());
            to("-CONT");
            until("a picture again", 40_000, || read()[n..].contains("SEEN").then_some(()));
            println!("{cut} s away: a picture {} ms after", back.elapsed().as_millis());
            hands.pause(1500);
            println!("it answers: {}", answers(&mut hands));
        }
        // Locked with the button on its side, then opened by a click, or two.
        if std::env::var("RELOCK").is_ok() {
            let ([x, _, w, _], n) = (p.at(), read().len());
            hands.click(x + w * (1.0 - 6.0 / 477.6), glass[1] + glass[3] * 300.0 / 956.0);
            until("locked", 5000, || read()[n..].contains("OPEN false").then_some(()));
            hands.pause(2500);
            let (n, asked) = (read().len(), Instant::now());
            for _ in 0..2 { hands.click(glass[0] + glass[2] / 2.0, glass[1] + glass[3] / 2.0) }
            until("open again", 15_000, || read()[n..].contains("OPEN true").then_some(()));
            println!("locked, then open again {} ms after a click", asked.elapsed().as_millis());
            hands.pause(1500);
            assert!(calculator(&look(glass)).is_some(), "something else is open");
            println!("it answers: {}", answers(&mut hands));
        }
        // What is written above the keys now, and wasn't.
        let shown = |(w, h, dots): &(usize, usize, Vec<u8>)| dots[w * (h / 5) * 3..w * (h * 2 / 5) * 3].to_vec();
        let written = || shown(&first).iter().zip(shown(&look(glass))).filter(|(a, b)| a.abs_diff(*b) > 60).count();
        let wish = |name: &str, to: &str| fs::write(home().join(name), to).unwrap();
        let differs = |a: &(usize, usize, Vec<u8>), b: &(usize, usize, Vec<u8>)| shown(a).iter().zip(shown(b)).filter(|(a, b)| a.abs_diff(*b) > 60).count();
        // How short a tap can be. Six digits, five of them taken away again: the
        // first is left, or one of them was missed. Then that one too.
        if let Ok(lengths) = std::env::var("SHORT") {
            wish("tap", "50");
            let (x, y) = place(0, 3);
            hands.tap(x, y); hands.pause(700);
            let one = look(glass);
            let back = place(0, 0);
            hands.tap(back.0, back.1); hands.pause(700);
            println!("with one digit {}, without {}", written(), differs(&look(glass), &first));
            for ms in lengths.split(',') {
                wish("tap", ms);
                hands.pause(150);
                for (c, r) in &taps[..6] { let (x, y) = place(*c, *r); hands.tap(x, y); hands.pause(330) }
                for _ in 0..5 { hands.tap(back.0, back.1); hands.pause(330) }
                hands.pause(400);
                let left = look(glass);
                hands.tap(back.0, back.1); hands.pause(600);
                let (missed, over) = (differs(&left, &one), differs(&look(glass), &first));
                println!("{ms} ms: {} (off by {missed}, then {over})", if missed < 40 && over < 40 { "every tap counted" } else { "MISSED" });
                // Whatever is left goes, for the next.
                if over >= 40 { for _ in 0..6 { hands.click(back.0, back.1); hands.pause(250) } }
            }
        }
        // The same digits, then nothing for a while, one way and the other in turn.
        if let Ok(ways) = std::env::var("QUICK") {
            for way in ways.split(',') {
                wish("quick", way);
                hands.pause(400);
                for (c, r) in &taps[..6] { let (x, y) = place(*c, *r); hands.tap(x, y); hands.pause(300) }
                hands.pause(1200);
                for _ in 0..6 { let (x, y) = place(0, 0); hands.tap(x, y); hands.pause(300) }
                hands.pause(1200);
                let was = spent();
                sleep(Duration::from_secs(5));
                println!("confirmed at once: {way}, left over: {}, at rest it takes {:.2} % of a core", differs(&look(glass), &first), (spent() - was) as f64 / 5e7);
            }
        }
        // The way to the iPhone's modes, tried on keys: found by their names,
        // then held. The one before is written once it is.
        if std::env::var("LEAVE").is_err() && let Ok(names) = std::env::var("OMAPHONE_FIND") {
            for (i, name) in names.split(',').enumerate() {
                let n = Instant::now();
                assert!(Phone::tell(&["--open", "focus"]));
                let found = until("found", 9000, || (read().matches("STEP found").count() > i).then(|| (n.elapsed().as_millis(), written())));
                until("held", 3000, || (read().matches("STEP held").count() > i).then_some(()));
                hands.pause(600);
                println!("{name}: found in {} ms, changed above the keys by then: {}, once held: {}", found.0, found.1, written());
            }
        }
        // How often its threads were woken.
        let woken = || -> u64 { fs::read_dir(format!("/proc/{id}/task")).unwrap().filter_map(|t| fs::read_to_string(t.ok()?.path().join("status")).ok()?.lines().find_map(|l| l.strip_prefix("voluntary_ctxt_switches:")?.trim().parse::<u64>().ok())).sum() };
        let (was, woke, long) = (spent(), woken(), std::env::var("STAY").ok().and_then(|s| s.parse().ok()).unwrap_or(3000));
        // Each of its threads by itself, in thousandths of a core.
        let each = || -> std::collections::BTreeMap<String, u64> { let mut all = std::collections::BTreeMap::new(); for t in fs::read_dir(format!("/proc/{id}/task")).unwrap().flatten() { let read = |n: &str| fs::read_to_string(t.path().join(n)).unwrap_or_default(); *all.entry(read("comm").trim().to_owned()).or_default() += read("schedstat").split(' ').next().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) } all };
        let threads = each();
        hands.pause(long);
        println!("by thread: {:?}", each().iter().map(|(n, v)| (n.as_str(), (v - threads.get(n).unwrap_or(&0)) / long / 1000)).filter(|t| t.1 > 0).collect::<Vec<_>>());
        println!("changed above the keys: {}, and at rest it takes {:.2} % of a core, woken {} times a second", written(), (spent() - was) as f64 / long as f64 / 1e4, (woken() - woke) * 1000 / long);
        if written() > 60 { println!("{}", apart(&first, &look(glass))) }
        // The Calculator in the place of iOS's passcode screen: with the trial build
        // and OMAPHONE_ASKS=Calculator, 123456 is what gets typed.
        if std::env::var("OMAPHONE_ASKS").is_ok_and(|a| a == "Calculator") {
            // Never a click that could be the iPhone's.
            let offered = || read().lines().rev().find_map(|l| l.split_once("OFFER ").map(|(_, o)| o == "true")).unwrap_or(false);
            until("it is offered", 9000, || offered().then_some(()));
            hands.pause(1700);
            println!("offered: {}", offered());
        }
        if std::env::var("OMAPHONE_ASKS").is_ok_and(|a| a == "Calculator") && read().lines().rev().find_map(|l| l.split_once("OFFER ")).is_some_and(|(_, o)| o == "true") {
            let n = Instant::now();
            hands.click(glass[0] + glass[2] * 0.5, glass[1] + glass[3] * 75.0 / 956.0);
            hands.go(5.0, 900.0);
            let how = until("it is typed", 9000, || read().lines().find_map(|l| l.split_once("STEP filled ").map(|(_, h)| h.to_owned())));
            println!("the passcode's way: {how} in {} ms, changed above the keys: {}", n.elapsed().as_millis(), written());
            hands.pause(4500);
            for _ in 0..6 { let (x, y) = place(0, 0); hands.click(x, y); hands.pause(350) }
            hands.go(5.0, 900.0);
            hands.pause(400);
            println!("and once erased: {}", written());
        }
        // Closed while it looks for a key that isn't there.
        if let Ok(ms) = std::env::var("LEAVE") { assert!(Phone::tell(&["--open", "focus"])); hands.pause(ms.parse().unwrap()) }
        if std::env::var("ERASE").is_ok() && written() > 60 { for _ in 0..3 { let (x, y) = place(0, 0); hands.click(x, y); hands.pause(350) } println!("and once erased: {}", written()); }
    }
    assert!(Phone::tell(&["--close"]));
    let asked = Instant::now();
    p.over(9000);
    println!("closed, light and lock given back, in {} ms", asked.elapsed().as_millis());
    assert!(keys.is_some(), "the Calculator wasn't recognised: nothing was touched");
}

/// Back with three fingers, in the iPhone's Tips, where there is nothing but
/// pages of help. Each page is told by its names; what OMAPHONE_TIP calls is
/// opened, and WAYS are the gestures tried from there: back.<times>.<how far>.
/// The list of its notifications, opened by its button so many TIMES, five at most,
/// and closed by the home screen's, then by its own. The picture is only compared,
/// and never kept. Before that, how long the notice that it is mirrored shows.
#[test]
#[ignore]
fn the_list_comes_and_goes() {
    let mut hands = Hands::new();
    hands.go(5.0, 900.0);
    let name = "log--opencom.apple.calculator";
    let log = home().join(name);
    let read = || fs::read_to_string(&log).unwrap_or_default();
    struct Keep(PathBuf);
    impl Drop for Keep { fn drop(&mut self) { let _ = fs::copy(&self.0, std::env::var("REPORT").expect("REPORT=<file>")); } }
    let _keep = Keep(log.clone());
    let mut p = Phone { child: Phone::start(&["--open", "com.apple.calculator"]), read: 0 };
    until("the Calculator is asked for", 12_000, || read().contains("ORDER Open").then_some(()));
    until("the picture is there", 9000, || read().contains(" OPEN true").then_some(()));
    let began = Instant::now();
    let glass: Vec<f64> = read().lines().rev().find_map(|l| l.split_once("GLASS ")).unwrap().1.split(' ').map(|v| v.parse().unwrap()).collect();
    let [x, y, ..] = p.at();
    let glass = [x + glass[0], y + glass[1], glass[2], glass[3]];
    // EARLY: the list is asked for so long after the picture came.
    let (mut early, mut came) = (std::env::var("EARLY").ok().map(|t| t.parse::<u64>().unwrap()), None);
    let meanwhile = |now: u64| {
        if early.is_none() { return }
        if came.is_none() && read().contains(" OPEN true") { came = Some(now) }
        if came.is_some_and(|c| now >= c + early.unwrap()) { early = None; assert!(Phone::tell(&["--open", "notifications"])) }
    };
    println!("something at its top, in ms after the picture came: {:?}", at_the_top(glass, began, std::env::var("LOOK").map_or(6000, |t| t.parse().unwrap()), meanwhile));
    let mut opened = 0;
    if std::env::var("EARLY").is_ok() {
        let n = read().len();
        println!("asked for early, its list: {}", read().contains("its list true"));
        control(&mut hands, &p, name, "Home");
        hands.go(5.0, 900.0);
        hands.pause(1300);
        println!("closed by Home: {}", read()[n..].contains("LOCKED false, its list false"));
        opened += 1;
    }
    let first = look(glass);
    let known = calculator(&first).is_some();
    println!("Calculator: {known}");
    let changed = |now: &(usize, usize, Vec<u8>)| 100 * first.2.iter().zip(&now.2).filter(|(a, b)| a.abs_diff(**b) > 40).count() / first.2.len();
    let most = std::env::var("TIMES").map_or(1, |t| t.parse::<u32>().unwrap()).min(5);
    while known && opened < most {
        let n = read().len();
        control(&mut hands, &p, name, "Center");
        hands.go(5.0, 900.0);
        hands.pause(1300);
        let there = look(glass);
        let list = read()[n..].contains("its list true");
        println!("its list {list}, {} % of the picture changed", changed(&there));
        if !list { break }
        opened += 1;
        let n = read().len();
        // By Home, or by its own button again: BY=Center.
        let by = std::env::var("BY").unwrap_or("Home".into());
        control(&mut hands, &p, name, &by);
        hands.go(5.0, 900.0);
        hands.pause(1300);
        let after = look(glass);
        println!("closed by {by}: {}, {} % changed, the Calculator is there: {}", read()[n..].contains("LOCKED false, its list false"), changed(&after), calculator(&after).is_some());
        if calculator(&after).is_none() { break }
    }
    assert!(Phone::tell(&["--close"]));
    p.over(9000);
    assert!(known, "the Calculator wasn't recognised: nothing was touched");
}

/// The light of its screen, for LIGHTS from 0 to 16, as told and as it is. ALREADY:
/// it is found open and lit, as after somebody used it, or ALREADY=killed: as a mirror
/// that was killed leaves it. It is left open then with UNTIDY, for real.sh to tidy.
#[test]
#[ignore]
fn the_light_follows() {
    let log = home().join("log--opencom.apple.calculator");
    let read = || fs::read_to_string(&log).unwrap_or_default();
    struct Keep(PathBuf);
    impl Drop for Keep { fn drop(&mut self) { let _ = fs::copy(&self.0, std::env::var("REPORT").expect("REPORT=<file>")); } }
    let _keep = Keep(log.clone());
    let already = std::env::var("ALREADY").ok();
    if let Some(how) = &already {
        let before = || fs::read_to_string(home().join("log")).unwrap_or_default();
        let mut p = Phone { child: Phone::command("", &[]).env("OMAPHONE_LEAVES_OPEN", "1").spawn().unwrap(), read: 0 };
        until("that notice", 15_000, || before().contains(" OPEN true").then_some(()));
        sleep(Duration::from_millis(1500));
        if how == "killed" { p.child.kill().unwrap(); p.child.wait().unwrap(); } else { assert!(Phone::tell(&["--close"])); p.over(9000) }
    }
    let began = Instant::now();
    let mut p = Phone { child: Phone::start(&["--open", "com.apple.calculator"]), read: 0 };
    until("the picture is there", 60_000, || read().contains(" OPEN true").then_some(()));
    println!("open after {} ms, found locked: {}", began.elapsed().as_millis(), read().contains("LOCKED true"));
    let light = |l: &str| { busctl(&["call", "org.omaphone.Mirror", "/org/omaphone/Mirror", "org.omaphone.Mirror", "SetLight", "i", l]); };
    // CROSS: its light goes up and down as soon as it is open.
    if std::env::var_os("CROSS").is_some() {
        until("that notice", 6000, || read().contains(" OPEN true").then_some(()));
        for l in ["9", "3", "9", "3"] { light(l); sleep(Duration::from_millis(110)) }
        sleep(Duration::from_millis(2500));
    } else { sleep(Duration::from_millis(1500)) }
    for l in std::env::var("LIGHTS").unwrap_or("4,8,12,16,6,1,0".into()).split(',') {
        light(l);
        let is = until("its light", 4000, || read().lines().rev().find_map(|n| n.split_once(&format!("LIGHT at {l} is ")).map(|n| n.1.to_owned())));
        println!("{l}: {is}");
    }
    if already.is_some() && std::env::var_os("UNTIDY").is_none() {
        // Found open, it would be left open.
        sleep(Duration::from_millis(3000));
        control(&mut Hands::new(), &p, "log--opencom.apple.calculator", "Lock");
        until("locked", 5000, || read().contains("LOCKED true").then_some(()));
    }
    assert!(Phone::tell(&["--close"]));
    p.over(9000);
}

#[test]
#[ignore]
fn back_in_tips() {
    let log = home().join("log--opencom.apple.tips");
    let read = || fs::read_to_string(&log).unwrap_or_default();
    struct Keep(PathBuf);
    impl Drop for Keep { fn drop(&mut self) { let _ = fs::copy(&self.0, std::env::var("REPORT").expect("REPORT=<file>")); } }
    let _keep = Keep(log.clone());
    let mut p = Phone { child: Phone::start(&["--open", "com.apple.tips"]), read: 0 };
    until("Tips is asked for", 12_000, || read().contains("ORDER Open").then_some(()));
    sleep(Duration::from_millis(4000));
    let tell = |what: &str, said: &str| {
        let n = read().len();
        assert!(Phone::tell(&["--open", what]));
        until(what, 15_000, || read()[n..].lines().find_map(|l| l.split_once(said).map(|(_, r)| r.to_owned())))
    };
    let first = tell("trial.names", "TIPS ");
    println!("first: {first}");
    if std::env::var("OMAPHONE_TIP").is_ok() && !first.starts_with("failed") {
        for way in std::env::var("WAYS").expect("WAYS").split(',') {
            let tapped = tell("trial.tap", "TIPS ");
            sleep(Duration::from_millis(1800));
            let page = tell("trial.names", "TIPS ");
            if page == first || page.starts_with("failed") { println!("{way}: no page came ({tapped})"); break }
            tell(&format!("trial.swipe.{way}"), "SWIPED ");
            sleep(Duration::from_millis(1500));
            let after = tell("trial.names", "TIPS ");
            println!("{way}: {}", if after == first { "BACK" } else if after == page { "nothing" } else { "elsewhere" });
            if after != first { println!("  page: {page}\n  then: {after}"); break }
        }
    }
    assert!(Phone::tell(&["--close"]));
    p.over(9000);
}

/// The first page of Tips goes up and down, as with two fingers: what comes, how
/// evenly, and with DUMP=<file> all of it, from there on. PACES=no,yes: each picture
/// is shown at once, or for as long as it was there.
#[test]
#[ignore]
fn in_motion() {
    let mut hands = Hands::new();
    hands.go(5.0, 900.0);
    if let Ok(size) = std::env::var("SIZE") { fs::write(home().join("size"), size).unwrap() }
    let log = home().join("log--opencom.apple.tips");
    let read = || fs::read_to_string(&log).unwrap_or_default();
    struct Keep(PathBuf);
    impl Drop for Keep { fn drop(&mut self) { let _ = fs::copy(&self.0, std::env::var("REPORT").expect("REPORT=<file>")); } }
    let _keep = Keep(log.clone());
    let mut p = Phone { child: Phone::start(&["--open", "com.apple.tips"]), read: 0 };
    until("Tips is asked for", 16_000, || read().contains("ORDER Open").then_some(()));
    hands.pause(4000);
    let front = || {
        let n = read().len();
        assert!(Phone::tell(&["--open", "trial.names"]));
        until("what is in front", 15_000, || read()[n..].lines().find_map(|l| l.split_once("TIPS ").map(|(_, r)| r.to_owned())))
    };
    let first = front();
    println!("in front: {first}");
    if !first.starts_with("failed") {
        let glass: Vec<f64> = read().lines().rev().find_map(|l| l.split_once("GLASS ")).unwrap().1.split(' ').map(|v| v.parse().unwrap()).collect();
        let [x, y, ..] = p.at();
        hands.go(x + glass[0] + glass[2] * 0.5, y + glass[1] + glass[3] * 0.5);
        hands.pause(800);
        assert!(Phone::tell(&["--open", "trial.record"]));
        hands.pause(1200);
        let mark = |what: &str| println!("{} {what}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_micros());
        for step in std::env::var("STEPS").unwrap_or("plates,fling,gently".into()).split(',') {
            mark(step);
            match step.split_once('.').unwrap_or((step, "")) {
                // Up by less than a screen each time, and a rest: all of the page is seen at rest.
                ("plates", _) => { for _ in 0..4 { hands.slide(0.0, 50.0); hands.pause(1500) } hands.slide(0.0, -130.0); hands.pause(1900) }
                // Slowly, as when it is read; then as fast as one goes, there and back.
                ("fling", _) => {
                    hands.glide(0.0, 190.0, 180);
                    hands.pause(700);
                    for far in [120.0, -130.0] { for _ in 0..3 { hands.slide(0.0, far); hands.pause(170) } hands.pause(1600) }
                }
                // Pushed gently, then with the fingers on it, there and back.
                ("gently", _) => {
                    for far in [7.0, 7.0, -7.0, -7.0] { hands.slide(0.0, far); hands.pause(1300) }
                    for far in [40.0, -40.0] { hands.glide(0.0, far, 170); hands.pause(700) }
                }
                ("rest", ms) => hands.pause(ms.parse().unwrap_or(9000)),
                // Out of sight while the page still glides, and back long after.
                ("away", ms) => {
                    hands.slide(0.0, 60.0);
                    say("hl.dsp.focus({ workspace = 2 })");
                    hands.pause(ms.parse().unwrap_or(9000));
                    say("hl.dsp.focus({ workspace = 1 })");
                    mark("back");
                    hands.pause(600);
                    let [x, y, w, h] = p.at();
                    assert!(Command::new("grim").args(["-g", &format!("{x},{y} {w}x{h}")]).arg(PathBuf::from(std::env::var("REPORT").unwrap()).with_file_name("back.png")).status().unwrap().success());
                    hands.pause(400);
                }
                ("record", _) => { assert!(Phone::tell(&["--open", "trial.record"])); hands.pause(1500) }
                // Locked with the button on its side, then opened by a click: as always, or as
                // if the iPhone had missed it, `once` or at `all`.
                ("relock", how) => {
                    let ([x, y, w, _], n) = (p.at(), read().len());
                    hands.click(x + w * (1.0 - 6.0 / 477.6), y + glass[1] + glass[3] * 300.0 / 956.0);
                    until("locked", 5000, || read()[n..].contains("OPEN false").then_some(()));
                    hands.pause(2500);
                    fs::write(home().join("lost"), how).unwrap();
                    let (n, asked) = (read().len(), Instant::now());
                    for _ in 0..2 { hands.click(x + glass[0] + glass[2] * 0.5, y + glass[1] + glass[3] * 0.5) }
                    until("open again", 15_000, || read()[n..].contains("OPEN true").then_some(()));
                    println!("locked, then open again {} ms after a click {how}", asked.elapsed().as_millis());
                    hands.pause(1500);
                }
                // What the program reads on the way: pace, room, size, slow, count, back.
                (name, value) => fs::write(home().join(name), value).unwrap(),
            }
        }
        mark("END");
        println!("still in front: {}", !front().starts_with("failed"));
    }
    assert!(Phone::tell(&["--close"]));
    p.over(9000);
}

#[test]
fn the_calculator_is_recognised() {
    let picture = |discs: &[f64]| {
        let (w, h) = (330usize, 717usize);
        let mut dots = vec![12u8; w * h * 3];
        for y in discs { for (i, x) in [0.14, 0.38, 0.62, 0.86].into_iter().enumerate() { for v in 0..h { for u in 0..w {
            if (u as f64 - x * w as f64).hypot(v as f64 - y * h as f64) < 33.0 { dots[(v * w + u) * 3..][..3].copy_from_slice(if i == 3 { &[255, 159, 10] } else { &[60, 60, 62] }) }
        } } } }
        (w, h, dots)
    };
    let rows = [0.50, 0.605, 0.71, 0.815, 0.92];
    let (columns, found) = calculator(&picture(&rows)).unwrap();
    for (a, b) in columns.iter().zip([0.14, 0.38, 0.62, 0.86]) { assert!((a - b).abs() < 0.01, "{columns:?}") }
    for (a, b) in found.iter().zip(rows) { assert!((a - b).abs() < 0.01, "{found:?}") }
    assert!(calculator(&picture(&rows[..4])).is_none());
    assert!(calculator(&picture(&[0.45, 0.605, 0.71, 0.815, 0.92])).is_none());
    assert!(calculator(&(330, 717, vec![200; 330 * 717 * 3])).is_none());
}
