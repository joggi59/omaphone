//! The window, straight from Wayland: its size, the pointer, the fingers on the
//! touchpad, the keys, and when each picture reached the screen.
use std::{collections::VecDeque, ffi::{CString, c_char, c_int, c_void}, io::{Read, Write}, os::fd::{AsFd, AsRawFd, OwnedFd}, sync::Arc};

use wayland_client::{
    event_created_child,
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_callback, wl_compositor, wl_data_device, wl_data_device_manager::{self, DndAction}, wl_data_offer, wl_keyboard, wl_output, wl_pointer, wl_region, wl_registry, wl_seat, wl_surface},
};
use wayland_protocols::{
    ext::data_control::v1::client::{ext_data_control_device_v1, ext_data_control_manager_v1, ext_data_control_offer_v1, ext_data_control_source_v1},
    wp::{
        cursor_shape::v1::client::{wp_cursor_shape_device_v1::{self, Shape}, wp_cursor_shape_manager_v1},
        fractional_scale::v1::client::{wp_fractional_scale_manager_v1, wp_fractional_scale_v1},
        pointer_gestures::zv1::client::{zwp_pointer_gesture_pinch_v1, zwp_pointer_gesture_swipe_v1, zwp_pointer_gestures_v1},
        presentation_time::client::{wp_presentation, wp_presentation_feedback},
        viewporter::client::{wp_viewport, wp_viewporter},
    },
    xdg::shell::client::{xdg_surface, xdg_toplevel::{self, ResizeEdge}, xdg_wm_base},
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    /// The window has another size or another scale.
    Size,
    Close,
    /// It came to another screen, or that one changed.
    Screen,
    Focus(bool),
    /// Nobody can see it: covered, or on another workspace.
    Hidden(bool),
    Move(f64, f64),
    Leave,
    /// What is held on the keyboard from here on.
    Mods(Mods),
    Button { right: bool, down: bool },
    /// Two fingers, in the window's points. `None` when they leave. `at` is the
    /// touchpad's own clock, in milliseconds: moves reach us in bunches.
    Slide { by: Option<(f64, f64)>, at: u32 },
    /// A mouse wheel, in notches.
    Wheel(f64, f64),
    /// Three fingers: how many, how far, and whether they left.
    Swipe(u32), SwipeBy(f64, f64), SwipeEnd,
    Pinch, PinchBy { scale: f64, turn: f64 }, PinchEnd,
    /// `code` is Linux's own, `sign` what the keyboard's layout makes of it.
    Key { code: u32, sign: u32, down: bool },
    /// Something was copied on the computer, by another program.
    Copied,
    /// Files are held over the window, or not any more; and let go there.
    Over(bool), Dropped,
    /// The compositor is ready for another picture.
    Turn,
    /// A picture reached the screen, at this time of the monotonic clock, in
    /// nanoseconds; how long each of the screen's turns is; and which one it was.
    Shown { at: i64, turn: i64, what: i64 },
    /// This one never did: something hides it, or the next one took its place.
    Thrown(i64),
}
/// What the compositor is told of besides the iPhone's pictures: that something else
/// changed in the window, and that nothing did but it is to tell whether it shows.
pub const OTHER: i64 = i64::MIN + 1;
pub const ASKED: i64 = i64::MIN;

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Mods { pub ctrl: bool, pub shift: bool, pub alt: bool, pub logo: bool }

#[link(name = "xkbcommon")]
unsafe extern "C" {
    fn xkb_context_new(flags: c_int) -> *mut c_void;
    fn xkb_keymap_new_from_string(context: *mut c_void, text: *const c_char, format: c_int, flags: c_int) -> *mut c_void;
    fn xkb_keymap_unref(keymap: *mut c_void);
    fn xkb_state_new(keymap: *mut c_void) -> *mut c_void;
    fn xkb_state_unref(state: *mut c_void);
    fn xkb_state_update_mask(state: *mut c_void, down: u32, latched: u32, locked: u32, a: u32, b: u32, group: u32) -> c_int;
    fn xkb_state_key_get_one_sym(state: *mut c_void, key: u32) -> u32;
    fn xkb_state_mod_name_is_active(state: *mut c_void, name: *const c_char, kind: c_int) -> c_int;
    fn xkb_state_key_get_utf8(state: *mut c_void, key: u32, to: *mut c_char, size: usize) -> c_int;
    fn xkb_compose_table_new_from_locale(context: *mut c_void, locale: *const c_char, flags: c_int) -> *mut c_void;
    fn xkb_compose_state_new(table: *mut c_void, flags: c_int) -> *mut c_void;
    fn xkb_compose_state_feed(state: *mut c_void, sign: u32) -> c_int;
    fn xkb_compose_state_get_status(state: *mut c_void) -> c_int;
    fn xkb_compose_state_get_utf8(state: *mut c_void, to: *mut c_char, size: usize) -> c_int;
}

/// What the keyboard's layout says of each key.
struct Layout { context: *mut c_void, state: *mut c_void, compose: *mut c_void }
unsafe impl Send for Layout {}
impl Layout {
    fn load(&mut self, fd: OwnedFd, size: u32) {
        let mut text = vec![0u8; size as usize];
        let file = std::fs::File::from(fd);
        if std::os::unix::fs::FileExt::read_exact_at(&file, &mut text, 0).is_err() { return }
        text.truncate(text.iter().position(|&b| b == 0).unwrap_or(text.len()));
        let Ok(text) = CString::new(text) else { return };
        unsafe {
            if self.context.is_null() { self.context = xkb_context_new(0) }
            let keymap = xkb_keymap_new_from_string(self.context, text.as_ptr(), 1, 0);
            if keymap.is_null() { return }
            if !self.state.is_null() { xkb_state_unref(self.state) }
            self.state = xkb_state_new(keymap);
            xkb_keymap_unref(keymap);
        }
    }
    /// What a key writes. Accents may take two of them.
    fn text(&mut self, code: u32) -> String {
        if self.state.is_null() { return String::new() }
        let mut to = [0u8; 64];
        unsafe {
            if self.compose.is_null() {
                let locale = ["LC_ALL", "LC_CTYPE", "LANG"].iter().filter_map(|n| std::env::var(n).ok()).find(|v| !v.is_empty()).unwrap_or_else(|| "C".into());
                let table = xkb_compose_table_new_from_locale(self.context, CString::new(locale).unwrap_or_default().as_ptr(), 0);
                if !table.is_null() { self.compose = xkb_compose_state_new(table, 0) }
            }
            // 1: it counts for an accent; then 0: none is under way, 1: more is
            // to come, 2: there it is, 3: it makes no sense.
            let status = if !self.compose.is_null() && xkb_compose_state_feed(self.compose, self.sign(code)) == 1 { xkb_compose_state_get_status(self.compose) } else { 0 };
            let n = match status { 0 => xkb_state_key_get_utf8(self.state, code + 8, to.as_mut_ptr().cast(), to.len()), 2 => xkb_compose_state_get_utf8(self.compose, to.as_mut_ptr().cast(), to.len()), _ => 0 };
            let text = String::from_utf8_lossy(&to[..(n.max(0) as usize).min(to.len() - 1)]).into_owned();
            if text.chars().any(char::is_control) { String::new() } else { text }
        }
    }
    fn sign(&self, code: u32) -> u32 { if self.state.is_null() { 0 } else { unsafe { xkb_state_key_get_one_sym(self.state, code + 8) } } }
    fn set(&self, down: u32, latched: u32, locked: u32, group: u32) -> Mods {
        if self.state.is_null() { return Mods::default() }
        unsafe {
            xkb_state_update_mask(self.state, down, latched, locked, 0, 0, group);
            let on = |name: &std::ffi::CStr| xkb_state_mod_name_is_active(self.state, name.as_ptr(), 1 << 3) == 1;
            Mods { ctrl: on(c"Control"), shift: on(c"Shift"), alt: on(c"Mod1"), logo: on(c"Mod4") }
        }
    }
}

/// What the compositor said, and the objects it said it through.
pub struct Way {
    pub events: VecDeque<Event>,
    surface: wl_surface::WlSurface,
    top: Option<xdg_toplevel::XdgToplevel>,
    seat: Option<wl_seat::WlSeat>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    shapes: Option<wp_cursor_shape_manager_v1::WpCursorShapeManagerV1>,
    shape: Option<wp_cursor_shape_device_v1::WpCursorShapeDeviceV1>,
    gestures: Option<zwp_pointer_gestures_v1::ZwpPointerGesturesV1>,
    layout: Layout,
    /// What each key written down in `events` writes, for who asks.
    pub typed: Option<VecDeque<String>>,
    /// How many times a second a key held down counts, and after how long.
    pub repeat: (u32, u32),
    /// The window's size in points, and how many pixels a point has, times 120.
    pub size: (i32, i32),
    pub scale: u32,
    asked: (i32, i32),
    pub ready: bool,
    pub hidden: bool,
    pub focused: bool,
    inside: bool,
    entered: u32,
    pressed: u32,
    shown_as: Option<Shape>,
    axis: Axis,
    spread: f64,
    pub waiting: bool,
    /// The screens there are, in pixels, and the one the window is on.
    outputs: Vec<Output>,
    on: Option<wl_output::WlOutput>,
    pub board: Board,
    pub drag: Drag,
}

/// What another window lets go over this one. Only files are of use, and only a copy is
/// asked for: what they are dragged from keeps them.
#[derive(Default)]
pub struct Drag {
    device: Option<wl_data_device::WlDataDevice>,
    /// Those that were shown, whether they are files, and whether a copy was agreed on.
    offers: Vec<(wl_data_offer::WlDataOffer, bool, bool)>,
    over: Option<wl_data_offer::WlDataOffer>,
    dropped: Option<(wl_data_offer::WlDataOffer, bool)>,
    /// The window takes them now.
    pub takes: bool,
}
const FILES: &str = "text/uri-list";

struct Output { it: wl_output::WlOutput, size: (i32, i32), turned: bool, scale: i32 }

/// The desktop's clipboard, which can be read and filled without having the
/// keyboard.
#[derive(Default)]
pub struct Board {
    manager: Option<ext_data_control_manager_v1::ExtDataControlManagerV1>,
    device: Option<ext_data_control_device_v1::ExtDataControlDeviceV1>,
    /// Those that were shown, with what they come as, and the one that counts.
    offers: Vec<(ext_data_control_offer_v1::ExtDataControlOfferV1, Vec<String>)>,
    held: Option<ext_data_control_offer_v1::ExtDataControlOfferV1>,
    given: Option<(ext_data_control_source_v1::ExtDataControlSourceV1, Arc<Vec<u8>>)>,
    /// What it held when the window opened is known. It isn't news.
    known: bool,
}
const TEXTS: [&str; 4] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING"];
const PNG: &str = "image/png";
/// What a password manager adds to what should stay where it is.
const SECRET: &str = "x-kde-passwordManagerHint";
/// Tells what was put there from here.
fn ours() -> String { format!("application/x-omaphone.{}", std::process::id()) }

#[derive(Default)]
struct Axis { x: f64, y: f64, notch: (f64, f64), finger: bool, stop: bool, any: bool, at: u32 }

pub struct Window {
    pub connection: Connection,
    queue: EventQueue<Way>,
    pub way: Way,
    compositor: wl_compositor::WlCompositor,
    surface: wl_surface::WlSurface,
    xdg: xdg_surface::XdgSurface,
    viewport: Option<wp_viewport::WpViewport>,
    presentation: Option<wp_presentation::WpPresentation>,
}

impl Window {
    pub fn open(name: &str, title: &str, size: impl FnOnce((f32, f32)) -> (i32, i32)) -> Result<Self, String> {
        let connection = Connection::connect_to_env().map_err(|e| e.to_string())?;
        let (globals, queue) = registry_queue_init::<Way>(&connection).map_err(|e| e.to_string())?;
        let q = queue.handle();
        let compositor: wl_compositor::WlCompositor = globals.bind(&q, 4..=6, ()).map_err(|e| e.to_string())?;
        let shell: xdg_wm_base::XdgWmBase = globals.bind(&q, 2..=6, ()).map_err(|e| e.to_string())?;
        let seat: Option<wl_seat::WlSeat> = globals.bind(&q, 7..=9, ()).ok();
        let outputs = globals.contents().with_list(|l| l.iter().filter(|g| g.interface == "wl_output").map(|g| (g.name, g.version.min(4))).collect::<Vec<_>>()).into_iter().map(|(n, v)| Output { it: globals.registry().bind(n, v, &q, ()), size: (0, 0), turned: false, scale: 1 }).collect();
        let mut board = Board { manager: globals.bind(&q, 1..=1, ()).ok(), ..Default::default() };
        if let (Some(m), Some(s)) = (&board.manager, &seat) { board.device = Some(m.get_data_device(s, &q, ())) }
        let mut drag = Drag::default();
        if let (Ok(m), Some(s)) = (globals.bind::<wl_data_device_manager::WlDataDeviceManager, _, _>(&q, 3..=3, ()), &seat) { drag.device = Some(m.get_data_device(s, &q, ())) }
        let surface = compositor.create_surface(&q, ());
        let viewport = globals.bind::<wp_viewporter::WpViewporter, _, _>(&q, 1..=1, ()).ok().map(|v| v.get_viewport(&surface, &q, ()));
        if let Ok(m) = globals.bind::<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1, _, _>(&q, 1..=1, ()) { m.get_fractional_scale(&surface, &q, ()); }
        let xdg = shell.get_xdg_surface(&surface, &q, ());
        let top = xdg.get_toplevel(&q, ());
        top.set_app_id(name.into());
        top.set_title(title.into());
        surface.commit();
        let way = Way {
            events: VecDeque::new(), surface: surface.clone(), top: Some(top), seat, keyboard: None, pointer: None,
            shapes: globals.bind(&q, 1..=1, ()).ok(), shape: None, gestures: globals.bind(&q, 1..=3, ()).ok(),
            layout: Layout { context: std::ptr::null_mut(), state: std::ptr::null_mut(), compose: std::ptr::null_mut() }, typed: None, repeat: (25, 600),
            size: (0, 0), scale: 120, asked: (0, 0), ready: false, hidden: false, focused: false, inside: false,
            entered: 0, pressed: 0, shown_as: None, axis: Axis::default(), spread: 1.0, waiting: false, outputs, on: None, board, drag,
        };
        let presentation = globals.bind(&q, 1..=2, ()).ok();
        let mut w = Self { connection, queue, way, compositor, surface, xdg, viewport, presentation };
        // The first answer tells the size, the second one the scale.
        while !w.way.ready { w.queue.roundtrip(&mut w.way).map_err(|e| e.to_string())?; }
        if w.way.size.0 == 0 { w.way.size = size(w.room()) }
        Ok(w)
    }

    /// The Wayland objects, as the graphics library wants them.
    pub fn raw(&self) -> (*mut c_void, *mut c_void) { (self.connection.backend().display_ptr().cast(), self.surface.id().as_ptr().cast()) }

    pub fn pixels(&self) -> (i32, i32) { let s = |v: i32| ((v as i64 * self.way.scale as i64 + 60) / 120).max(1) as i32; (s(self.way.size.0), s(self.way.size.1)) }

    /// Reads what has come. Waits for it, or for one of `others`, `most` long.
    /// Says which of them have something to say.
    pub fn wait(&mut self, others: &[i32], most: Option<std::time::Duration>) -> Result<u32, String> {
        let bad = |e: &dyn std::fmt::Display| e.to_string();
        if self.queue.dispatch_pending(&mut self.way).map_err(|e| bad(&e))? > 0 { return Ok(!0) }
        self.connection.flush().map_err(|e| bad(&e))?;
        let Some(reading) = self.connection.prepare_read() else { self.queue.dispatch_pending(&mut self.way).map_err(|e| bad(&e))?; return Ok(!0) };
        let mut list: Vec<libc::pollfd> = std::iter::once(reading.connection_fd().as_raw_fd()).chain(others.iter().copied()).map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 }).collect();
        let time = most.map(|d| libc::timespec { tv_sec: d.as_secs() as _, tv_nsec: d.subsec_nanos() as _ });
        unsafe { libc::ppoll(list.as_mut_ptr(), list.len() as _, time.as_ref().map_or(std::ptr::null(), |t| t), std::ptr::null()) };
        if list[0].revents & libc::POLLIN != 0 { reading.read().map_err(|e| bad(&e))?; } else if list[0].revents != 0 { return Err("the compositor is gone".into()) } else { drop(reading) }
        self.queue.dispatch_pending(&mut self.way).map_err(|e| bad(&e))?;
        Ok(list[1..].iter().enumerate().filter(|(_, f)| f.revents != 0).fold(0, |m, (i, _)| m | 1 << i))
    }

    /// Goes with the next picture: how large it is, what of it hides all that
    /// lies below, and a word when it reached the screen, by this name.
    pub fn prepare(&mut self, opaque: Option<&[[i32; 4]]>, tell: i64) {
        let q = self.queue.handle();
        if let Some(v) = &self.viewport { v.set_destination(self.way.size.0, self.way.size.1) }
        if let Some(rects) = opaque {
            let region = self.compositor.create_region(&q, ());
            for r in rects { region.add(r[0], r[1], r[2], r[3]) }
            self.surface.set_opaque_region(Some(&region));
            region.destroy();
        }
        if !self.way.waiting { self.surface.frame(&q, ()); self.way.waiting = true }
        if let Some(p) = &self.presentation { p.feedback(&self.surface, &q, tell); }
        let _ = &self.xdg;
    }

    /// Asks for a word when the screen would take a picture, with none to show. And, of the
    /// `whole` window, whether any of it can be seen: that has to be drawn once more.
    pub fn probe(&mut self, whole: bool) {
        let q = self.queue.handle();
        self.surface.frame(&q, ());
        self.way.waiting = true;
        if whole && let Some(p) = &self.presentation { p.feedback(&self.surface, &q, ASKED); self.surface.damage_buffer(0, 0, i32::MAX, i32::MAX) }
        self.surface.commit()
    }

    /// The screen the window is on, in points.
    pub fn room(&self) -> (f32, f32) {
        let size = |o: &Output, scale: f32| { let (w, h) = if o.turned { (o.size.1, o.size.0) } else { o.size }; (w as f32 / scale, h as f32 / scale) };
        if let Some(o) = self.way.outputs.iter().find(|o| Some(&o.it) == self.way.on.as_ref() && o.size.0 > 0) { return size(o, self.way.scale as f32 / 120.0) }
        // Not on any yet: it has to fit the smallest.
        self.way.outputs.iter().filter(|o| o.size.0 > 0).map(|o| size(o, o.scale.max(1) as f32)).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((1440.0, 900.0))
    }

    /// Takes another size. The compositor has the last word on it.
    pub fn resize(&mut self, size: (i32, i32)) { if self.way.size != size { self.way.size = size; self.way.events.push_back(Event::Size) } }

    /// Reads the clipboard, aside: `then` gets a text, or else a picture. Nothing when it
    /// holds none; when nobody pastes `any` of it, only a text that is no secret counts.
    pub fn read_board(&self, any: bool, then: impl FnOnce(std::io::Result<Option<(bool, Vec<u8>)>>) + Send + 'static) {
        let b = &self.way.board;
        // What was put there from here is at hand.
        let found = b.held.as_ref().and_then(|h| b.offers.iter().find(|o| o.0 == *h)).and_then(|(o, kinds)| {
            let has = |kind: &&str| kinds.iter().any(|k| k == kind) && (any || *kind != PNG && !kinds.iter().any(|k| k == SECRET));
            Some((o, TEXTS.into_iter().chain([PNG]).find(has)?))
        }).map(|(o, kind)| std::io::pipe().map(|(from, to)| { o.receive(kind.into(), to.as_fd()); (kind != PNG, from) })).transpose();
        let _ = self.connection.flush();
        std::thread::spawn(move || then(found.and_then(|f| f.map(|(text, from)| all(from).map(|d| (text, d))).transpose()).map(|f| f.filter(|f| !f.1.is_empty()))));
    }
    /// Reads the list of the files that were let go, aside. Nothing when it can't be read.
    pub fn read_drop(&mut self, then: impl FnOnce(Vec<u8>) + Send + 'static) {
        let Some((offer, copies)) = self.way.drag.dropped.take() else { return };
        let Ok((from, to)) = std::io::pipe() else { return offer.destroy() };
        offer.receive(FILES.into(), to.as_fd());
        drop(to);
        let _ = self.connection.flush();
        let connection = self.connection.clone();
        std::thread::spawn(move || {
            let list = all(from).unwrap_or_default();
            // Without an action that was agreed on, this would be a mistake, and end the window.
            if copies { offer.finish() }
            offer.destroy();
            let _ = connection.flush();
            then(list)
        });
    }
    /// Fills it.
    pub fn fill_board(&mut self, text: bool, data: Vec<u8>) {
        let q = self.queue.handle();
        let b = &mut self.way.board;
        let (Some(m), Some(d)) = (&b.manager, &b.device) else { return };
        let source = m.create_data_source(&q, ());
        for kind in if text { &TEXTS[..] } else { &[PNG][..] } { source.offer((*kind).into()) }
        source.offer(ours());
        d.set_selection(Some(&source));
        b.given = Some((source, Arc::new(data)));
    }

    /// The limits of the window's size, which the compositor follows.
    pub fn limits(&self, least: (i32, i32), most: (i32, i32)) {
        if let Some(t) = &self.way.top { t.set_min_size(least.0, least.1); t.set_max_size(most.0, most.1); self.surface.commit() }
    }
    pub fn start_move(&self) { if let (Some(t), Some(s)) = (&self.way.top, &self.way.seat) { t._move(s, self.way.pressed) } }
    pub fn start_resize(&self, left: bool, top: bool) {
        let edge = match (left, top) { (true, true) => ResizeEdge::TopLeft, (false, true) => ResizeEdge::TopRight, (true, false) => ResizeEdge::BottomLeft, _ => ResizeEdge::BottomRight };
        if let (Some(t), Some(s)) = (&self.way.top, &self.way.seat) { t.resize(s, self.way.pressed, edge) }
    }
    pub fn cursor(&mut self, shape: Shape) {
        if self.way.shown_as == Some(shape) || !self.way.inside { return }
        self.way.shown_as = Some(shape);
        if let Some(s) = &self.way.shape { s.set_shape(self.way.entered, shape) }
    }
}

/// What the iPhone takes at once.
const MOST: usize = 8 << 20;
/// All that comes out of it, unless that is too much, or takes too long: whoever copied it
/// may never answer.
fn all(mut from: std::io::PipeReader) -> std::io::Result<Vec<u8>> {
    unsafe { libc::fcntl(from.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };
    let end = std::time::Instant::now() + std::time::Duration::from_secs(3);
    let (mut data, mut room) = (Vec::new(), [0u8; 1 << 16]);
    loop {
        match from.read(&mut room) { Ok(0) => return Ok(data), Ok(n) => data.extend(&room[..n]), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {} Err(e) => return Err(e) }
        let left = end.saturating_duration_since(std::time::Instant::now()).as_millis() as i32;
        if left == 0 || data.len() > MOST { return Err(std::io::ErrorKind::TimedOut.into()) }
        unsafe { libc::poll(&mut libc::pollfd { fd: from.as_raw_fd(), events: libc::POLLIN, revents: 0 }, 1, left) };
    }
}

impl Way {
    fn grown(&mut self, size: (i32, i32), scale: u32) { if (self.size, self.scale) != (size, scale) { self.size = size; self.scale = scale; self.events.push_back(Event::Size) } }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Way { fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {} }
delegate_noop!(Way: ignore wl_compositor::WlCompositor);
delegate_noop!(Way: ignore wl_region::WlRegion);
delegate_noop!(Way: ignore ext_data_control_manager_v1::ExtDataControlManagerV1);
delegate_noop!(Way: ignore wp_viewporter::WpViewporter);
delegate_noop!(Way: ignore wp_viewport::WpViewport);
delegate_noop!(Way: ignore wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1);
delegate_noop!(Way: ignore wp_cursor_shape_manager_v1::WpCursorShapeManagerV1);
delegate_noop!(Way: ignore wp_cursor_shape_device_v1::WpCursorShapeDeviceV1);
delegate_noop!(Way: ignore zwp_pointer_gestures_v1::ZwpPointerGesturesV1);
delegate_noop!(Way: ignore wp_presentation::WpPresentation);

impl Dispatch<wl_surface::WlSurface, ()> for Way {
    fn event(way: &mut Self, _: &wl_surface::WlSurface, event: wl_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_surface::Event::Enter { output } => { way.on = Some(output); way.events.push_back(Event::Screen) }
            // Only of use where scales can't be fractions.
            wl_surface::Event::PreferredBufferScale { factor } if way.scale == 120 && factor > 1 => { let size = way.size; way.grown(size, factor as u32 * 120) }
            _ => {}
        }
    }
}
impl Dispatch<wl_output::WlOutput, ()> for Way {
    fn event(way: &mut Self, output: &wl_output::WlOutput, event: wl_output::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some(o) = way.outputs.iter_mut().find(|o| o.it == *output) else { return };
        match event {
            wl_output::Event::Scale { factor } => o.scale = factor,
            wl_output::Event::Geometry { transform: WEnum::Value(t), .. } => o.turned = matches!(t, wl_output::Transform::_90 | wl_output::Transform::_270 | wl_output::Transform::Flipped90 | wl_output::Transform::Flipped270),
            wl_output::Event::Mode { flags: WEnum::Value(f), width, height, .. } if f.contains(wl_output::Mode::Current) => { let new = (width, height); if std::mem::replace(&mut o.size, new) != new && way.on.as_ref() == Some(output) { way.events.push_back(Event::Screen) } }
            _ => {}
        }
    }
}
impl Dispatch<ext_data_control_device_v1::ExtDataControlDeviceV1, ()> for Way {
    fn event(way: &mut Self, _: &ext_data_control_device_v1::ExtDataControlDeviceV1, event: ext_data_control_device_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use ext_data_control_device_v1::Event as E;
        let b = &mut way.board;
        match event {
            E::DataOffer { id } => b.offers.push((id, Vec::new())),
            E::Selection { id } => {
                b.held = id;
                b.offers.retain(|o| { let keep = Some(&o.0) == b.held.as_ref(); if !keep { o.0.destroy() } keep });
                if std::mem::replace(&mut b.known, true) && b.offers.first().is_some_and(|o| !o.1.contains(&ours())) { way.events.push_back(Event::Copied) }
            }
            // The one a middle click pastes is nothing to the iPhone.
            E::PrimarySelection { id: Some(id) } if Some(&id) != b.held.as_ref() => b.offers.retain(|o| { if o.0 == id { o.0.destroy() } o.0 != id }),
            _ => {}
        }
    }
    event_created_child!(Way, ext_data_control_device_v1::ExtDataControlDeviceV1, [ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ext_data_control_offer_v1::ExtDataControlOfferV1, ())]);
}
impl Dispatch<ext_data_control_offer_v1::ExtDataControlOfferV1, ()> for Way {
    fn event(way: &mut Self, offer: &ext_data_control_offer_v1::ExtDataControlOfferV1, event: ext_data_control_offer_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let ext_data_control_offer_v1::Event::Offer { mime_type } = event && let Some(o) = way.board.offers.iter_mut().find(|o| o.0 == *offer) { o.1.push(mime_type) }
    }
}
impl Dispatch<ext_data_control_source_v1::ExtDataControlSourceV1, ()> for Way {
    fn event(way: &mut Self, source: &ext_data_control_source_v1::ExtDataControlSourceV1, event: ext_data_control_source_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            // Whoever pastes may be slow to read it.
            ext_data_control_source_v1::Event::Send { fd, .. } => if let Some((s, data)) = &way.board.given && s == source { let data = data.clone(); std::thread::spawn(move || { let _ = std::fs::File::from(fd).write_all(&data); }); },
            ext_data_control_source_v1::Event::Cancelled => { source.destroy(); if way.board.given.as_ref().is_some_and(|g| g.0 == *source) { way.board.given = None } }
            _ => {}
        }
    }
}
delegate_noop!(Way: ignore wl_data_device_manager::WlDataDeviceManager);
impl Dispatch<wl_data_device::WlDataDevice, ()> for Way {
    fn event(way: &mut Self, _: &wl_data_device::WlDataDevice, event: wl_data_device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use wl_data_device::Event as E;
        let d = &mut way.drag;
        match event {
            E::DataOffer { id } => d.offers.push((id, false, false)),
            E::Enter { serial, id: Some(id), .. } => {
                let files = d.takes && d.offers.iter().any(|o| o.0 == id && o.1);
                // Refused, the pointer shows it.
                id.accept(serial, files.then(|| FILES.into()));
                let wants = if files { DndAction::Copy } else { DndAction::None };
                id.set_actions(wants, wants);
                d.over = Some(id);
                if files { way.events.push_back(Event::Over(true)) }
            }
            E::Leave => {
                if let Some(id) = d.over.take() { d.offers.retain(|o| o.0 != id); id.destroy() }
                way.events.push_back(Event::Over(false));
            }
            E::Drop => if let Some(id) = d.over.take() {
                let copies = d.offers.iter().any(|o| o.0 == id && o.2);
                d.offers.retain(|o| o.0 != id);
                if let Some((old, _)) = d.dropped.replace((id, copies)) { old.destroy() }
                way.events.extend([Event::Over(false), Event::Dropped]);
            },
            // The clipboard is read in another way.
            E::Selection { .. } => { let over = d.over.clone(); d.offers.retain(|o| { let keep = Some(&o.0) == over.as_ref(); if !keep { o.0.destroy() } keep }) }
            _ => {}
        }
    }
    event_created_child!(Way, wl_data_device::WlDataDevice, [wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ())]);
}
impl Dispatch<wl_data_offer::WlDataOffer, ()> for Way {
    fn event(way: &mut Self, offer: &wl_data_offer::WlDataOffer, event: wl_data_offer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some(o) = way.drag.offers.iter_mut().find(|o| o.0 == *offer) else { return };
        match event {
            wl_data_offer::Event::Offer { mime_type } => o.1 |= mime_type == FILES,
            wl_data_offer::Event::Action { dnd_action } => o.2 = dnd_action == WEnum::Value(DndAction::Copy),
            _ => {}
        }
    }
}
impl Dispatch<wp_fractional_scale_v1::WpFractionalScaleV1, ()> for Way {
    fn event(way: &mut Self, _: &wp_fractional_scale_v1::WpFractionalScaleV1, event: wp_fractional_scale_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event { let size = way.size; way.grown(size, scale) }
    }
}
impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Way {
    fn event(_: &mut Self, base: &xdg_wm_base::XdgWmBase, event: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) { if let xdg_wm_base::Event::Ping { serial } = event { base.pong(serial) } }
}
impl Dispatch<xdg_surface::XdgSurface, ()> for Way {
    fn event(way: &mut Self, surface: &xdg_surface::XdgSurface, event: xdg_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = event {
            surface.ack_configure(serial);
            way.ready = true;
            let asked = way.asked;
            if asked.0 > 0 && asked.1 > 0 { let scale = way.scale; way.grown(asked, scale) }
        }
    }
}
impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Way {
    fn event(way: &mut Self, _: &xdg_toplevel::XdgToplevel, event: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            xdg_toplevel::Event::Configure { width, height, states } => {
                way.asked = (width, height);
                let hidden = states.chunks_exact(4).any(|s| u32::from_ne_bytes([s[0], s[1], s[2], s[3]]) == xdg_toplevel::State::Suspended as u32);
                if hidden != way.hidden { way.hidden = hidden; way.events.push_back(Event::Hidden(hidden)) }
            }
            xdg_toplevel::Event::Close => way.events.push_back(Event::Close),
            _ => {}
        }
    }
}
impl Dispatch<wl_callback::WlCallback, ()> for Way {
    fn event(way: &mut Self, _: &wl_callback::WlCallback, _: wl_callback::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) { way.waiting = false; way.events.push_back(Event::Turn) }
}
impl Dispatch<wp_presentation_feedback::WpPresentationFeedback, i64> for Way {
    fn event(way: &mut Self, _: &wp_presentation_feedback::WpPresentationFeedback, event: wp_presentation_feedback::Event, what: &i64, _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wp_presentation_feedback::Event::Presented { tv_sec_hi, tv_sec_lo, tv_nsec, refresh, .. } => way.events.push_back(Event::Shown { at: (((tv_sec_hi as i64) << 32) + tv_sec_lo as i64) * 1_000_000_000 + tv_nsec as i64, turn: refresh as i64, what: *what }),
            wp_presentation_feedback::Event::Discarded => way.events.push_back(Event::Thrown(*what)),
            _ => {}
        }
    }
}
impl Dispatch<wl_seat::WlSeat, ()> for Way {
    fn event(way: &mut Self, seat: &wl_seat::WlSeat, event: wl_seat::Event, _: &(), _: &Connection, q: &QueueHandle<Self>) {
        let wl_seat::Event::Capabilities { capabilities: WEnum::Value(has) } = event else { return };
        if has.contains(wl_seat::Capability::Pointer) && way.pointer.is_none() {
            let p = seat.get_pointer(q, ());
            way.shape = way.shapes.as_ref().map(|s| s.get_pointer(&p, q, ()));
            if let Some(g) = &way.gestures { g.get_swipe_gesture(&p, q, ()); g.get_pinch_gesture(&p, q, ()); }
            way.pointer = Some(p);
        }
        if has.contains(wl_seat::Capability::Keyboard) && way.keyboard.is_none() { way.keyboard = Some(seat.get_keyboard(q, ())) }
    }
}
impl Dispatch<wl_keyboard::WlKeyboard, ()> for Way {
    fn event(way: &mut Self, _: &wl_keyboard::WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_keyboard::Event::Keymap { format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1), fd, size } => way.layout.load(fd, size),
            wl_keyboard::Event::Enter { .. } => { way.focused = true; way.events.push_back(Event::Focus(true)) }
            wl_keyboard::Event::Leave { .. } => { way.focused = false; way.events.extend([Event::Focus(false), Event::Mods(Mods::default())]) }
            wl_keyboard::Event::Key { key, state: WEnum::Value(state), .. } => {
                let down = match state { wl_keyboard::KeyState::Pressed => true, wl_keyboard::KeyState::Released => false, _ => return };
                way.events.push_back(Event::Key { code: key, sign: way.layout.sign(key), down });
                if down && let Some(t) = &mut way.typed { t.push_back(way.layout.text(key)) }
            }
            wl_keyboard::Event::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => { let m = way.layout.set(mods_depressed, mods_latched, mods_locked, group); way.events.push_back(Event::Mods(m)) }
            wl_keyboard::Event::RepeatInfo { rate, delay } => way.repeat = (rate.max(0) as u32, delay.max(0) as u32),
            _ => {}
        }
    }
}
impl Dispatch<wl_pointer::WlPointer, ()> for Way {
    fn event(way: &mut Self, _: &wl_pointer::WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use wl_pointer::{Axis as A, AxisSource, Event as E};
        match event {
            E::Enter { serial, surface, surface_x, surface_y } if surface == way.surface => {
                (way.entered, way.shown_as, way.inside) = (serial, None, true);
                way.events.push_back(Event::Move(surface_x, surface_y));
            }
            E::Leave { .. } => { way.inside = false; way.events.push_back(Event::Leave) }
            E::Motion { surface_x, surface_y, .. } => {
                // Only the last place counts of those that came together.
                if let Some(Event::Move(x, y)) = way.events.back_mut() { (*x, *y) = (surface_x, surface_y) } else { way.events.push_back(Event::Move(surface_x, surface_y)) }
            }
            E::Button { serial, button, state: WEnum::Value(state), .. } => {
                let down = state == wl_pointer::ButtonState::Pressed;
                if down { way.pressed = serial }
                if button == 0x110 || button == 0x111 { way.events.push_back(Event::Button { right: button == 0x111, down }) }
            }
            E::Axis { time, axis: WEnum::Value(axis), value } => { (way.axis.any, way.axis.at) = (true, time); if axis == A::HorizontalScroll { way.axis.x += value } else { way.axis.y += value } }
            E::AxisSource { axis_source: WEnum::Value(source) } => way.axis.finger = source == AxisSource::Finger || source == AxisSource::Continuous,
            E::AxisStop { time, .. } => (way.axis.any, way.axis.stop, way.axis.at) = (true, true, time),
            E::AxisValue120 { axis: WEnum::Value(axis), value120 } => { let n = value120 as f64 / 120.0; if axis == A::HorizontalScroll { way.axis.notch.0 += n } else { way.axis.notch.1 += n } }
            E::Frame if way.axis.any => {
                let a = std::mem::take(&mut way.axis);
                // What goes down here pushes the page up.
                if a.stop && a.x == 0.0 && a.y == 0.0 { way.events.push_back(Event::Slide { by: None, at: a.at }) }
                else if a.finger { way.events.push_back(Event::Slide { by: Some((-a.x, -a.y)), at: a.at }) }
                else if a.notch != (0.0, 0.0) { way.events.push_back(Event::Wheel(-a.notch.0, -a.notch.1)) }
                else { way.events.push_back(Event::Wheel(-a.x / 15.0, -a.y / 15.0)) }
            }
            _ => {}
        }
    }
}
impl Dispatch<zwp_pointer_gesture_swipe_v1::ZwpPointerGestureSwipeV1, ()> for Way {
    fn event(way: &mut Self, _: &zwp_pointer_gesture_swipe_v1::ZwpPointerGestureSwipeV1, event: zwp_pointer_gesture_swipe_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use zwp_pointer_gesture_swipe_v1::Event as E;
        way.events.push_back(match event { E::Begin { fingers, .. } => Event::Swipe(fingers), E::Update { dx, dy, .. } => Event::SwipeBy(dx, dy), _ => Event::SwipeEnd })
    }
}
impl Dispatch<zwp_pointer_gesture_pinch_v1::ZwpPointerGesturePinchV1, ()> for Way {
    fn event(way: &mut Self, _: &zwp_pointer_gesture_pinch_v1::ZwpPointerGesturePinchV1, event: zwp_pointer_gesture_pinch_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use zwp_pointer_gesture_pinch_v1::Event as E;
        way.events.push_back(match event {
            E::Begin { .. } => { way.spread = 1.0; Event::Pinch }
            E::Update { scale, rotation, .. } => { let by = scale / way.spread; way.spread = scale; Event::PinchBy { scale: by, turn: rotation } }
            _ => Event::PinchEnd,
        })
    }
}

/// Lets another thread wake the window.
#[derive(Clone)]
pub struct Bell(std::sync::Arc<OwnedFd>);
impl Bell {
    pub fn new() -> Self { Self(std::sync::Arc::new(unsafe { std::os::fd::FromRawFd::from_raw_fd(libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC)) })) }
    pub fn ring(&self) { let one = 1u64; unsafe { libc::write(self.0.as_raw_fd(), (&raw const one).cast(), 8) }; }
    pub fn hush(&self) { let mut n = 0u64; unsafe { libc::read(self.0.as_raw_fd(), (&raw mut n).cast(), 8) }; }
    pub fn fd(&self) -> i32 { self.0.as_fd().as_raw_fd() }
}
