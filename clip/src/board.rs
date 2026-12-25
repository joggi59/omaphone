//! The desktop's clipboard: tells when something is copied, hands it out, and is filled.
//! It is read only when it is about to be sent.
use std::{io::{self, Read, Write}, os::fd::{AsFd, AsRawFd}, sync::Arc, time::{Duration, Instant}};

use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop, event_created_child, globals::{GlobalListContents, registry_queue_init}, protocol::{wl_registry, wl_seat}};
use wayland_protocols::ext::data_control::v1::client::{ext_data_control_device_v1::{self as device, ExtDataControlDeviceV1 as Device}, ext_data_control_manager_v1::ExtDataControlManagerV1 as Manager, ext_data_control_offer_v1::{self as offer, ExtDataControlOfferV1 as Offer}, ext_data_control_source_v1::{self as source, ExtDataControlSourceV1 as Source}};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { Text, Png, Jpeg }
impl Kind {
    pub const ALL: [Self; 3] = [Self::Text, Self::Png, Self::Jpeg];
    pub fn word(self) -> &'static str { match self { Self::Text => "text", Self::Png => "png", Self::Jpeg => "jpeg" } }
    pub fn of(word: &str) -> Option<Self> { Self::ALL.into_iter().find(|k| k.word() == word) }
    fn names(self) -> &'static [&'static str] { match self { Self::Text => &["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING"], Self::Png => &["image/png"], Self::Jpeg => &["image/jpeg"] } }
}
pub type Copied = (Kind, Vec<u8>);

/// What goes over at once.
pub const MOST: usize = 8 << 20;
/// What a password manager adds to what should stay where it is.
const SECRET: &str = "x-kde-passwordManagerHint";
/// What Omaphone and this program add to what they put there: it came from the iPhone.
const OURS: &str = "application/x-omaphone.";

struct Way {
    offers: Vec<(Offer, Vec<String>)>, held: Option<Offer>,
    given: Option<(Source, Arc<Vec<u8>>)>,
    /// What it held at first is known. It isn't news.
    known: bool,
    /// Whether what was copied since may go to the iPhone.
    news: Option<bool>,
}
impl Way { fn kinds(&self) -> Option<(&Offer, &[String])> { self.offers.iter().find(|o| Some(&o.0) == self.held.as_ref()).map(|o| (&o.0, &o.1[..])) } }
fn best(kinds: &[String]) -> Option<(Kind, &'static str)> {
    if kinds.iter().any(|k| k == SECRET || k.starts_with(OURS)) { return None }
    Kind::ALL.into_iter().find_map(|k| Some((k, *k.names().iter().find(|n| kinds.iter().any(|k| k == *n))?)))
}

pub struct Board { connection: Connection, queue: EventQueue<Way>, way: Way, manager: Manager, device: Device }
impl Board {
    /// What went wrong, and whether it would be of use to try again: some desktops don't let
    /// a program without a window near the clipboard.
    pub fn open() -> Result<Self, (bool, String)> {
        let (again, never) = (|e: &dyn std::fmt::Display| (true, e.to_string()), |e: &dyn std::fmt::Display| (false, e.to_string()));
        let connection = Connection::connect_to_env().map_err(|e| again(&e))?;
        let (globals, mut queue) = registry_queue_init::<Way>(&connection).map_err(|e| again(&e))?;
        let q = queue.handle();
        let seat: wl_seat::WlSeat = globals.bind(&q, 1..=1, ()).map_err(|e| never(&e))?;
        let manager: Manager = globals.bind(&q, 1..=1, ()).map_err(|e| never(&e))?;
        let device = manager.get_data_device(&seat, &q, ());
        let mut way = Way { offers: Vec::new(), held: None, given: None, known: false, news: None };
        queue.roundtrip(&mut way).map_err(|e| again(&e))?;
        way.known = true;
        Ok(Self { connection, queue, way, manager, device })
    }
    pub fn fd(&self) -> i32 { self.connection.as_fd().as_raw_fd() }
    /// Takes what has come. Whether something was copied, and may go to the iPhone.
    pub fn hear(&mut self, ready: bool) -> Result<Option<bool>, String> {
        let bad = |e: &dyn std::fmt::Display| e.to_string();
        self.queue.dispatch_pending(&mut self.way).map_err(|e| bad(&e))?;
        if ready && let Some(r) = self.connection.prepare_read() {
            match r.read() { Ok(_) => {} Err(wayland_client::backend::WaylandError::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => {} Err(e) => return Err(bad(&e)) }
            self.queue.dispatch_pending(&mut self.way).map_err(|e| bad(&e))?;
        }
        self.connection.flush().map_err(|e| bad(&e))?;
        Ok(self.way.news.take())
    }
    /// What it holds, if that may go. Whoever copied it may never answer: then it is nothing.
    pub fn read(&self) -> Option<Copied> {
        let (o, kinds) = self.way.kinds()?;
        let (kind, name) = best(kinds)?;
        let (from, to) = io::pipe().ok()?;
        o.receive(name.into(), to.as_fd());
        self.connection.flush().ok()?;
        drop(to);
        all(from).ok().filter(|b| !b.is_empty()).map(|b| (kind, b))
    }
    pub fn fill(&mut self, (kind, bytes): Copied) -> Result<(), String> {
        let q = self.queue.handle();
        let source = self.manager.create_data_source(&q, ());
        for n in kind.names() { source.offer((*n).into()) }
        source.offer(format!("{OURS}{}", std::process::id()));
        self.device.set_selection(Some(&source));
        self.way.given = Some((source, Arc::new(bytes)));
        self.connection.flush().map_err(|e| e.to_string())
    }
}

/// Gives back what isn't used any more: a picture is large, and rare.
pub fn tidy() { unsafe { libc::malloc_trim(0); } }

fn all(mut from: io::PipeReader) -> io::Result<Vec<u8>> {
    unsafe { libc::fcntl(from.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };
    let end = Instant::now() + Duration::from_secs(2);
    let (mut data, mut room) = (Vec::new(), [0u8; 1 << 14]);
    loop {
        match from.read(&mut room) { Ok(0) => return Ok(data), Ok(n) => { data.extend(&room[..n]); if data.len() > MOST { return Err(io::ErrorKind::FileTooLarge.into()) } continue } Err(e) if e.kind() == io::ErrorKind::WouldBlock => {} Err(e) => return Err(e) }
        let mut p = libc::pollfd { fd: from.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        if unsafe { libc::poll(&mut p, 1, end.saturating_duration_since(Instant::now()).as_millis() as i32) } <= 0 { return Err(io::ErrorKind::TimedOut.into()) }
    }
}

delegate_noop!(Way: ignore wl_seat::WlSeat);
delegate_noop!(Way: ignore Manager);
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Way { fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {} }
impl Dispatch<Device, ()> for Way {
    fn event(way: &mut Self, _: &Device, event: device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            device::Event::DataOffer { id } => way.offers.push((id, Vec::new())),
            device::Event::Selection { id } => {
                way.held = id;
                way.offers.retain(|o| { let keep = Some(&o.0) == way.held.as_ref(); if !keep { o.0.destroy() } keep });
                // Emptied, as when a program ends: nobody copied anything.
                if way.known && let Some((_, kinds)) = way.kinds() && !kinds.iter().any(|k| k.starts_with(OURS)) { way.news = Some(best(kinds).is_some()) }
            }
            // The one a middle click pastes is nothing to the iPhone.
            device::Event::PrimarySelection { id: Some(id) } if Some(&id) != way.held.as_ref() => way.offers.retain(|o| { if o.0 == id { o.0.destroy() } o.0 != id }),
            _ => {}
        }
    }
    event_created_child!(Way, Device, [device::EVT_DATA_OFFER_OPCODE => (Offer, ())]);
}
impl Dispatch<Offer, ()> for Way {
    fn event(way: &mut Self, o: &Offer, event: offer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let offer::Event::Offer { mime_type } = event && let Some(o) = way.offers.iter_mut().find(|f| f.0 == *o) { o.1.push(mime_type) }
    }
}
impl Dispatch<Source, ()> for Way {
    fn event(way: &mut Self, s: &Source, event: source::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            // Whoever pastes may be slow to read it.
            source::Event::Send { fd, .. } => if let Some((g, data)) = &way.given && g == s {
                let data = data.clone();
                let _ = std::thread::Builder::new().stack_size(64 << 10).spawn(move || { let _ = std::fs::File::from(fd).write_all(&data); });
            },
            source::Event::Cancelled => { s.destroy(); if way.given.take_if(|g| g.0 == *s).is_some() { tidy() } }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_may_go() {
        let of = |all: &[&str]| best(&all.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(of(&["text/html", "text/plain", "image/png"]), Some((Kind::Text, "text/plain")));
        assert_eq!(of(&["image/jpeg", "image/png"]), Some((Kind::Png, "image/png")));
        assert_eq!(of(&["image/jpeg"]), Some((Kind::Jpeg, "image/jpeg")));
        for no in [&["text/uri-list"][..], &[], &["text/plain", SECRET], &["text/plain", "application/x-omaphone.12"]] { assert_eq!(of(no), None) }
    }
    #[test]
    fn whoever_copied_it_may_never_answer() {
        let (from, _to) = io::pipe().unwrap(); let t = Instant::now();
        assert!(all(from).is_err() && t.elapsed() < Duration::from_secs(3));
    }
}
