//! Brings the iPhone's notifications to the desktop, over the Bluetooth
//! service made for watches (ANCS), and sends the answers typed there to
//! messages. For the mirror, it has the iPhone keep quiet while the computer plays
//! its sound. It only waits: nothing here runs on a clock while the iPhone is
//! connected. No name nor text is ever logged.
mod ancs;
mod att;
mod card;
mod loud;
mod messages;
mod watch;

use std::{collections::{HashMap, HashSet, VecDeque}, io, path::PathBuf, pin::Pin, process::Stdio, sync::{Arc, LazyLock, atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed}}, time::{Duration, SystemTime, UNIX_EPOCH}};

use futures_util::StreamExt;
use tokio::{sync::{mpsc, oneshot}, time::{Instant, sleep_until, timeout}};
use zbus::{Connection, MatchRule, Message, MessageStream, fdo, interface, message::Type, object_server::InterfaceRef, zvariant::{OwnedObjectPath, OwnedValue, Value}};

use ancs::{Answer, Ask, Event, Notice};
use loud::Loud;
use card::{Card, MESSAGES, ToldHere, WATCHED, Wishes, card};
use messages::{Messages, Sender};

type Props = HashMap<String, OwnedValue>;
type Objects = HashMap<OwnedObjectPath, HashMap<String, Props>>;
pub type Res<T> = zbus::Result<T>;

const BLUEZ: &str = "org.bluez";
const NOTES: (&str, &str) = ("org.freedesktop.Notifications", "/org/freedesktop/Notifications");
const MIRROR: (&str, &str) = ("org.omaphone.Mirror", "/org/omaphone/Mirror");
const SELF: (&str, &str) = ("org.omaphone.Notifications", "/org/omaphone/Notifications");

/// Given as they are to the real iPhone, ten times shorter to the tests' own.
fn seconds(n: f32) -> Duration {
    static TRIAL: LazyLock<bool> = LazyLock::new(|| std::env::var_os("OMAPHONE_TEST_BUS").is_some());
    Duration::from_secs_f32(if *TRIAL { n / 10.0 } else { n })
}
/// How long an iPhone that has just come is left to open its side by itself.
const GRACE: f32 = 3.0;
/// Told while the link was broken, a notification is still worth showing for
/// that long, and no more of them than this at once.
const LATE: (Duration, usize) = (Duration::from_secs(3600), 10);
/// Nobody lets it ring longer.
const RINGS: Duration = Duration::from_secs(120);
/// How long a call waits for this computer's own app to ring, and how much
/// closer to it than for a message the app must have spoken: what it told
/// before that was something else, and no call may be lost.
const CALL_HELD: Duration = Duration::from_secs(3);
const CALL_SINCE: Duration = Duration::from_secs(15);
/// How long somebody may be talking on the iPhone after a call was answered.
const TALKS: Duration = Duration::from_secs(2 * 3600);

/// Omaphone itself, installed beside this service.
fn program() -> tokio::process::Command {
    let near = std::env::current_exe().ok().and_then(|p| Some(p.ancestors().nth(3)?.join("bin/omaphone"))).filter(|p| p.exists());
    tokio::process::Command::new(near.unwrap_or_else(|| "omaphone".into()))
}

/// The name of an app's logo among the desktop's icons, where Omaphone puts
/// those it asks the iPhone for.
fn logo(app: &str) -> Option<String> {
    if !app.chars().all(|c| c.is_ascii_alphanumeric() || ".-".contains(c)) { return None }
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"));
    let name = format!("omaphone.{app}");
    data.join(format!("icons/hicolor/256x256/apps/{name}.png")).exists().then_some(name)
}

fn text(p: &Props, k: &str) -> Option<String> { p.get(k).and_then(|v| String::try_from(v.clone()).ok()) }
fn yes(p: &Props, k: &str) -> bool { p.get(k).is_some_and(|v| bool::try_from(v).unwrap_or(false)) }
fn bytes(v: &OwnedValue) -> Option<Vec<u8>> { Vec::<u8>::try_from(v.clone()).ok() }

fn french() -> bool { std::env::var("HOME").ok().and_then(|h| std::fs::read_to_string(h + "/.config/omarchy/language").ok()).or_else(|| std::env::var("LANG").ok()).is_some_and(|l| l.trim().starts_with("fr")) }

/// When the iPhone was last heard of, kept while it can't be: what it told since
/// then was missed. Nothing else is ever written down.
mod last {
    use super::*;
    pub fn place() -> PathBuf { std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state")).join("omaphone/heard") }
    pub fn read() -> Option<SystemTime> { Some(UNIX_EPOCH + Duration::from_secs(std::fs::read_to_string(place()).ok()?.trim().parse().ok()?)) }
    pub fn write(when: SystemTime) {
        let place = place();
        if let Some(d) = place.parent() { let _ = std::fs::create_dir_all(d); }
        let _ = std::fs::write(place, when.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs().to_string());
    }
    pub fn forget() { let _ = std::fs::remove_file(place()); }
}

/// How loud the iPhone was before it was to be quiet, kept until it gets it back: this
/// service may end meanwhile.
mod owed {
    use super::*;
    fn place() -> PathBuf { last::place().with_file_name("loud") }
    pub fn read() -> Option<f32> { std::fs::read_to_string(place()).ok()?.trim().parse().ok().filter(|l| *l > 0.0 && *l <= 1.0) }
    pub fn write(loud: Option<f32>) {
        let place = place();
        match loud { Some(l) => { if let Some(d) = place.parent() { let _ = std::fs::create_dir_all(d); } let _ = std::fs::write(place, l.to_string()); } None => { let _ = std::fs::remove_file(place); } }
    }
}

/// Which way it is reached: through what BlueZ shows of it, when the iPhone
/// opened its side by itself, or on a channel opened from here.
enum Way { Bluez { source: OwnedObjectPath, control: OwnedObjectPath, data: OwnedObjectPath }, Own(att::Link) }

/// The iPhone, once its notifications can be reached.
struct Phone { device: OwnedObjectPath, address: String, way: Way }

/// A card on the desktop. The iPhone's own number for it doesn't outlive the
/// connection.
struct Shown { uid: Option<u32>, app: String, to: Option<Sender>, title: String, body: String }

/// A notification as the iPhone tells it.
struct Told { uid: u32, app: String, title: String, subtitle: String, text: String }

struct Call { since: Instant, refused: bool }

/// How things are, for the mirror and the bar: the places in these lists.
#[derive(Default)]
struct Said { link: AtomicUsize, call: AtomicUsize, loud: AtomicU32, owed: AtomicU32, player: AtomicUsize }
const LINK: [&str; 3] = ["waiting", "ready", "refused"];
const PLAYER: [&str; 4] = ["", "paused", "playing", "louder"];
const CALL: [&str; 3] = ["", "ringing", "taken"];

/// What the window that takes an answer asks for.
enum Order { Over, Quiet(bool, bool), Messages(oneshot::Sender<&'static str>), Read(u32, oneshot::Sender<Option<(String, String)>>), Reply(u32, String, oneshot::Sender<bool>) }

struct Door { orders: mpsc::UnboundedSender<Order>, said: Arc<Said> }

#[interface(name = "org.omaphone.Notifications")]
impl Door {
    /// Who wrote, and what, for the card of this number.
    async fn read(&self, card: u32) -> fdo::Result<(String, String)> {
        let (tx, rx) = oneshot::channel();
        let _ = self.orders.send(Order::Read(card, tx));
        rx.await.ok().flatten().ok_or_else(|| fdo::Error::Failed("gone".into()))
    }
    /// Whether messages can be answered: "ready", "refused" or "unknown".
    async fn messages(&self) -> String {
        let (tx, rx) = oneshot::channel();
        let _ = self.orders.send(Order::Messages(tx));
        rx.await.unwrap_or("unknown").into()
    }
    /// Answers the person who wrote it, and nobody else: the address comes
    /// from their own message, never from the caller.
    async fn reply(&self, card: u32, text: String) -> fdo::Result<bool> {
        let (tx, rx) = oneshot::channel();
        let _ = self.orders.send(Order::Reply(card, text, tx));
        Ok(rx.await.unwrap_or(false))
    }
    /// The mirror has looked: nobody is on the phone any more.
    async fn call_over(&self) { let _ = self.orders.send(Order::Over); }
    /// The iPhone is to be quiet, since its sound plays here, or gets back how loud it was.
    /// It does as well when the mirror ends, however it does. Whether something surely
    /// plays: not every app says so.
    async fn quiet(&self, on: bool, sure: bool) { let _ = self.orders.send(Order::Quiet(on, sure)); }
    /// "playing" or "paused" as the iPhone says, "louder" once somebody made it so there
    /// while it was to be quiet, and nothing when it can't be known.
    #[zbus(property)]
    async fn player(&self) -> &str { PLAYER[self.said.player.load(Relaxed)] }
    /// How loud the iPhone plays, from 0 to 1, and below when it can't be known.
    #[zbus(property(emits_changed_signal = "false"))]
    async fn loudness(&self) -> f64 { f32::from_bits(self.said.loud.load(Relaxed)) as f64 }
    /// Whether the iPhone's notifications come: "ready", "waiting" for it to be
    /// within reach, or "refused" when it doesn't share them.
    #[zbus(property)]
    async fn link(&self) -> String { LINK[self.said.link.load(Relaxed)].into() }
    /// "ringing", or "taken" when somebody may be talking on the iPhone.
    #[zbus(property)]
    async fn call(&self) -> String { CALL[self.said.call.load(Relaxed)].into() }
}

/// No answer is waited for without an end: nobody reads what else comes
/// meanwhile, and behind too much of that, no answer comes through.
async fn within<T>(seconds: u64, call: impl Future<Output = Res<T>>) -> Res<T> { timeout(Duration::from_secs(seconds), call).await.unwrap_or_else(|_| Err(zbus::Error::Failure("no answer".into()))) }

struct Service {
    system: Connection, session: Connection,
    door: Option<InterfaceRef<Door>>, said: Arc<Said>,
    phone: Option<Phone>,
    /// Since when it is there without anything of it to be seen in BlueZ, then
    /// the channel to open, and whether it is being opened.
    bare: Option<Instant>, wanted: Option<(OwnedObjectPath, String)>, opening: bool,
    /// Why it couldn't be, the last time.
    failed: String,
    /// What was told after this was missed, until the iPhone has said again all
    /// that it still shows.
    missed: Option<SystemTime>, settles: Option<Instant>,
    late: Vec<(SystemTime, Told)>,
    slept: Option<SystemTime>,
    calls: HashMap<u32, Call>, taken: Option<Instant>,
    queue: VecDeque<Ask>, asked: Option<(Ask, Instant)>, answer: Vec<u8>,
    /// Asked once more, having had no answer.
    again: Option<u32>,
    notices: HashMap<u32, Notice>, names: HashMap<String, String>,
    /// Waiting for the name of their app.
    unnamed: Vec<Told>,
    held: Vec<(Instant, SystemTime, ToldHere, Option<u32>, String, Card)>,
    shown: HashMap<u32, Shown>,
    messages: Messages,
    loud: Loud,
    /// Apps whose logo was asked for already, found or not.
    drawn: HashSet<String>,
    retry: Option<Instant>, tries: usize,
}

impl Service {
    async fn write(&self, value: &[u8]) -> Result<(), String> {
        let control = match &self.phone { None => return Ok(()), Some(Phone { way: Way::Own(l), .. }) => return l.write(value).await, Some(Phone { way: Way::Bluez { control, .. }, .. }) => control };
        let options: HashMap<&str, Value> = [("type", Value::from("request"))].into();
        match within(3, self.system.call_method(Some(BLUEZ), control, Some("org.bluez.GattCharacteristic1"), "WriteValue", &(value, options))).await {
            // It was asked, and may have said what it knows already.
            Err(zbus::Error::Failure(_)) => Ok(()),
            r => r.map(|_| ()).map_err(|e| e.to_string()),
        }
    }

    /// Presses what it takes. The steps come back one by one, as the iPhone tells them.
    async fn press(&mut self, what: Option<loud::Press>) {
        if let (Some((button, times)), Some(Phone { way: Way::Own(l), .. })) = (what, &self.phone) {
            for _ in 0..times { if let Err(e) = l.press(button).await { println!("the iPhone stays as loud as it is: {e}"); break } }
        }
        self.say_loud().await;
    }
    async fn say_loud(&self) {
        if self.said.owed.swap(self.loud.was.unwrap_or(0.0).to_bits(), Relaxed) != self.loud.was.unwrap_or(0.0).to_bits() { owed::write(self.loud.was) }
        self.said.loud.store(self.loud.now.unwrap_or(-1.0).to_bits(), Relaxed);
        let now = self.loud.player();
        if self.said.player.swap(now, Relaxed) != now && let Some(d) = &self.door { let _ = d.get().await.player_changed(d.signal_emitter()).await; }
    }

    async fn say_link(&self, now: usize) { if self.said.link.swap(now, Relaxed) != now && let Some(d) = &self.door { let _ = d.get().await.link_changed(d.signal_emitter()).await; } }
    async fn say_call(&self) {
        let now = if !self.calls.is_empty() { 1 } else if self.taken.is_some() { 2 } else { 0 };
        if self.said.call.swap(now, Relaxed) != now && let Some(d) = &self.door { let _ = d.get().await.call_changed(d.signal_emitter()).await; }
    }

    /// Finds the paired iPhone and listens to it. When it isn't there, or when it is
    /// but BlueZ has nothing of it, its channel is opened, which calls it. Never all
    /// of it, as BlueZ's own `Connect` does: this computer would become its speaker
    /// and its hands-free kit, and its volume buttons no longer be its own.
    async fn attach(&mut self) -> Res<()> {
        if self.phone.is_some() || self.opening { return Ok(()) }
        let reply = within(5, self.system.call_method(Some(BLUEZ), "/", Some("org.freedesktop.DBus.ObjectManager"), "GetManagedObjects", &())).await?;
        let objects: Objects = reply.body().deserialize()?;
        let find = |under: &str, uuid: &str| objects.iter().find(|(p, i)| p.as_str().starts_with(under) && i.get("org.bluez.GattCharacteristic1").and_then(|c| text(c, "UUID")).as_deref() == Some(uuid)).map(|(p, _)| p.clone());
        let mut away = None;
        for (path, i) in &objects {
            let Some(d) = i.get("org.bluez.Device1") else { continue };
            if !yes(d, "Paired") || text(d, "Icon").as_deref() != Some("phone") { continue }
            let under = format!("{}/", path.as_str());
            let address = text(d, "Address").unwrap_or_default();
            if !yes(d, "Connected") { away = Some((path.clone(), address)); continue }
            if let (Some(source), Some(control), Some(data)) = (find(&under, ancs::SOURCE), find(&under, ancs::CONTROL), find(&under, ancs::DATA)) {
                for c in [&data, &source] { within(10, self.system.call_method(Some(BLUEZ), c, Some("org.bluez.GattCharacteristic1"), "StartNotify", &())).await?; }
                self.reached(Phone { device: path.clone(), address, way: Way::Bluez { source, control, data } }).await;
                return Ok(());
            }
            // One that is being paired opens its side a moment later.
            let since = *self.bare.get_or_insert_with(Instant::now);
            if since.elapsed() < seconds(GRACE) { self.retry = Some(since + seconds(GRACE)) } else { (self.wanted, self.opening) = (Some((path.clone(), address)), true) }
            return Ok(());
        }
        self.bare = None;
        if away.is_some() { (self.wanted, self.opening) = (away, true) }
        Ok(())
    }
    /// Once more, less and less often, but never for the last time: a call of a
    /// few seconds every ten minutes costs nothing.
    fn later(&mut self) {
        self.retry = Some(Instant::now() + seconds([5.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0][self.tries.min(6)]));
        self.tries += 1;
    }

    async fn opened(&mut self, device: OwnedObjectPath, address: String, link: io::Result<att::Link>) {
        self.opening = false;
        match link {
            Ok(l) => self.reached(Phone { device, address, way: Way::Own(l) }).await,
            Err(e) => {
                let why = e.to_string();
                self.later();
                self.say_link(if why == att::NOT_SHARED { 2 } else { 0 }).await;
                if why != self.failed { println!("no notifications from the iPhone for now: {why}"); self.failed = why }
            }
        }
    }
    async fn reached(&mut self, phone: Phone) {
        println!("iPhone connected{}", if matches!(phone.way, Way::Own(_)) { ", on a channel opened from here" } else { "" });
        self.phone = Some(phone);
        (self.retry, self.tries, self.bare) = (None, 0, None);
        self.settles = Some(Instant::now() + seconds(3.0));
        self.failed.clear();
        self.say_link(1).await;
        // Whoever calls won't wait for a logo.
        const PHONE: &str = "com.apple.mobilephone";
        if logo(PHONE).is_none() { tokio::spawn(draw(PHONE.into(), 20)); }
    }

    async fn lost(&mut self, why: String) {
        if self.phone.take().is_none() { return }
        println!("iPhone gone{why}");
        // Its last words may be older than the news of its going: this computer
        // was asleep.
        let last = self.slept.take().unwrap_or_else(SystemTime::now);
        if self.missed.is_none() { self.missed = Some(last); last::write(last) }
        self.asked = None; self.answer.clear(); self.settles = None;
        self.queue.clear(); self.notices.clear(); self.unnamed.clear(); self.late.clear();
        self.messages.forget();
        self.loud.lost();
        self.say_loud().await;
        self.hush(|_| true).await;
        for s in self.shown.values_mut() { s.uid = None }
        for h in &mut self.held { h.3 = None }
        (self.retry, self.tries, self.bare) = (Some(Instant::now() + seconds(5.0)), 0, None);
        self.say_link(0).await;
    }
    /// Takes away the cards of these calls.
    async fn hush(&mut self, which: impl Fn(&Call) -> bool) {
        let over: Vec<u32> = self.calls.extract_if(|_, c| which(c)).map(|(uid, _)| uid).collect();
        for uid in over { self.close(uid).await }
        self.say_call().await;
    }
    /// Read or cleared on the iPhone: its card goes too.
    async fn close(&mut self, uid: u32) {
        let gone: Vec<u32> = self.shown.iter().filter(|(_, s)| s.uid == Some(uid)).map(|(id, _)| *id).collect();
        for id in gone { self.shown.remove(&id); let _ = within(3, self.session.call_method(Some(NOTES.0), NOTES.1, Some(NOTES.0), "CloseNotification", &id)).await; }
    }

    async fn next(&mut self) {
        while self.asked.is_none() && let Some(ask) = self.queue.pop_front() {
            self.answer.clear();
            match self.write(&ask.bytes()).await {
                Ok(()) => self.asked = Some((ask, Instant::now() + Duration::from_secs(5))),
                // A notification can be gone by the time it is asked for.
                Err(_) => if let Ask::App(id) = ask { self.named(id, String::new()).await },
            }
        }
    }

    async fn from_bluez(&mut self, m: &Message) {
        let head = m.header();
        let (Some(path), Some(member)) = (head.path().map(|p| p.to_string()), head.member().map(|m| m.to_string())) else { return };
        if member == "InterfacesRemoved" { if self.phone.as_ref().is_some_and(|p| path == "/" && m.body().deserialize::<(OwnedObjectPath, Vec<String>)>().is_ok_and(|(o, _)| o == p.device || matches!(&p.way, Way::Bluez { source, .. } if o == *source))) { self.lost(String::new()).await } return }
        if member != "PropertiesChanged" { return }
        let body = m.body();
        let Ok((interface, changed, _)) = body.deserialize::<(String, Props, Vec<String>)>() else { return };
        match interface.as_str() {
            "org.bluez.GattCharacteristic1" => {
                let Some(value) = changed.get("Value").and_then(bytes) else { return };
                let Some(Phone { way: Way::Bluez { source, data, .. }, .. }) = &self.phone else { return };
                if path == source.as_str() { self.heard(Ok(att::Heard::Announced(value))).await }
                else if path == data.as_str() { self.heard(Ok(att::Heard::Answered(value))).await }
            }
            "org.bluez.Device1" => {
                if self.phone.as_ref().is_some_and(|p| p.device.as_str() == path) && changed.contains_key("Connected") && !yes(&changed, "Connected") { self.lost(String::new()).await }
                if yes(&changed, "Connected") && self.phone.is_none() { (self.tries, self.retry) = (0, Some(Instant::now() + seconds(0.5))) }
                if (yes(&changed, "ServicesResolved") || yes(&changed, "Paired")) && self.attach().await.is_err() { self.retry = Some(Instant::now() + Duration::from_secs(10)) }
            }
            "org.bluez.Adapter1" if yes(&changed, "Powered") => { self.tries = 0; self.retry = Some(Instant::now() + Duration::from_secs(3)) }
            _ => {}
        }
    }

    /// What it says, whichever way it comes.
    async fn heard(&mut self, what: io::Result<att::Heard>) {
        match what {
            Ok(att::Heard::Announced(v)) => if let Some(n) = ancs::notice(&v) { self.noticed(n).await },
            Ok(att::Heard::Answered(v)) => { self.answer.extend(v); self.answered().await }
            Ok(att::Heard::Plays(v)) if v.is_empty() => { self.loud.lost(); self.say_loud().await }
            Ok(att::Heard::Plays(v)) => if let Some(t) = loud::told(&v) {
                let press = self.loud.told(t, Instant::now());
                self.press(press).await;
            },
            Err(e) => self.lost(if e.kind() == io::ErrorKind::UnexpectedEof { String::new() } else { format!(": {e}") }).await,
        }
    }

    async fn noticed(&mut self, n: Notice) {
        if !n.old { self.slept = None }
        match n.event {
            Event::Removed => {
                self.notices.remove(&n.uid);
                self.queue.retain(|a| *a != Ask::Notification(n.uid));
                self.held.retain(|h| h.3 != Some(n.uid));
                self.late.retain(|l| l.1.uid != n.uid);
                // It rings no more: answered, unless a missed call is told next.
                if let Some(c) = self.calls.remove(&n.uid) { self.taken = (!c.refused).then(Instant::now); self.say_call().await }
                self.close(n.uid).await;
            }
            // Those from before the connection aren't news, unless it was broken.
            _ if n.old => if self.missed.is_some() {
                self.settles = self.settles.map(|t| t.max(Instant::now() + seconds(1.5)));
                self.notices.insert(n.uid, n);
                self.queue.push_back(Ask::Notification(n.uid));
            },
            Event::Changed if !self.notices.contains_key(&n.uid) => {}
            _ => {
                if n.category == ancs::MISSED && self.taken.take().is_some() { self.say_call().await }
                self.notices.insert(n.uid, n);
                // Whoever calls doesn't wait behind the others, nor what is new
                // behind what was there before.
                let old = |a: &Ask| matches!(a, Ask::Notification(u) if self.notices.get(u).is_some_and(|n| n.old));
                let at = if n.category == ancs::CALL { 0 } else { self.queue.iter().position(old).unwrap_or(self.queue.len()) };
                if at < 64 { self.queue.insert(at, Ask::Notification(n.uid)) }
            }
        }
        self.next().await;
    }

    async fn answered(&mut self) {
        let Some((ask, _)) = &self.asked else { self.answer.clear(); return };
        match ask.answer(&self.answer) {
            Ok(None) => return,
            Err(()) => { self.answer.clear(); return }
            Ok(Some(Answer::App(name))) => {
                let Ask::App(id) = ask.clone() else { return };
                self.asked = None;
                self.named(id, name).await;
            }
            Ok(Some(Answer::Notification { app, title, subtitle, text, date })) => {
                let Ask::Notification(uid) = *ask else { return };
                self.asked = None;
                let n = self.notices.get(&uid).copied();
                let call = n.is_some_and(|n| n.category == ancs::CALL);
                // Two clocks never quite agree. Further ahead than that, the
                // iPhone's is in another country.
                let age = date.and_then(|d| (SystemTime::now() + Duration::from_secs(60)).duration_since(d).ok());
                let told = Told { uid, app, title, subtitle, text };
                if told.app == WATCHED || !call && Wishes::read().exclude.contains(&told.app) {
                } else if n.is_some_and(|n| n.old) && !(call && age.is_some_and(|a| a < RINGS)) {
                    if let (Some(from), Some(date)) = (self.missed, date) && !call && date > from && age.is_some_and(|a| a < LATE.0) { self.late.push((date, told)) }
                } else { self.known(told).await }
            }
        }
        self.next().await;
    }
    /// It is shown under the name of its app, asked for the first time.
    async fn known(&mut self, told: Told) {
        if self.names.contains_key(&told.app) { return self.arrived(told).await }
        if !self.queue.contains(&Ask::App(told.app.clone())) { self.queue.push_front(Ask::App(told.app.clone())) }
        self.unnamed.push(told);
    }
    /// Without a name of its own, an app goes by the end of its identifier.
    async fn named(&mut self, id: String, name: String) {
        self.names.insert(id.clone(), if name.trim().is_empty() { id.rsplit('.').next().unwrap_or(&id).into() } else { name });
        for told in self.unnamed.extract_if(.., |t| t.app == id).collect::<Vec<_>>() { self.arrived(told).await }
    }
    /// What was told while the link was broken, the latest only, in its order.
    /// From then on nothing is missed.
    async fn catch_up(&mut self) {
        self.late.sort_by_key(|l| l.0);
        let from = self.late.len().saturating_sub(LATE.1);
        let late: Vec<_> = std::mem::take(&mut self.late).drain(from..).collect();
        if !late.is_empty() { println!("{} shown that came while the iPhone was out of reach", late.len()) }
        self.missed = None;
        last::forget();
        for (_, told) in late { self.known(told).await }
        self.next().await;
    }

    /// A mirror was just opened: the iPhone is near, and worth another try.
    fn mirrored(&mut self) { if self.phone.is_none() { (self.tries, self.retry) = (0, Some(Instant::now())) } }

    async fn arrived(&mut self, told: Told) {
        let Told { uid, app, title, subtitle, text } = told;
        let name = &self.names[&app];
        if let Some(n) = self.notices.get(&uid) && n.category == ancs::CALL {
            let card = card::call(name, &title, &text, french());
            // One that doesn't ring there doesn't here.
            if !n.silent && !self.calls.contains_key(&uid) { self.calls.insert(uid, Call { since: Instant::now(), refused: false }); self.say_call().await }
            // This computer's own app may be about to ring for it: two cards
            // for one call, and nobody knows which to press.
            if let Some(rule @ ToldHere::File(_)) = Wishes::read().told_here.remove(&app) {
                let (now, since) = (Instant::now(), SystemTime::now() + CALL_SINCE);
                return self.held.push((now + CALL_HELD, since, rule, Some(uid), app, card));
            }
            return self.show(Some(uid), app, card, None).await;
        }
        let card = card(name, &title, &subtitle, &text);
        // A subtitle tells who else is there: an answer would go to one of them
        // alone.
        let to = if app == MESSAGES && subtitle.trim().is_empty() && let Some(p) = &self.phone { self.messages.sender(&p.address, &title, &text).await } else { None };
        if let Some(rule) = Wishes::read().told_here.remove(&app) {
            if !rule.wait().is_zero() { self.held.push((Instant::now() + rule.wait(), SystemTime::now(), rule, Some(uid), app, card)); return }
            if rule.told(SystemTime::now()) { return }
        }
        self.show(Some(uid), app, card, to).await;
    }

    async fn show(&mut self, uid: Option<u32>, app: String, card: Card, to: Option<Sender>) {
        let (fr, rings) = (french(), uid.is_some_and(|u| self.calls.contains_key(&u)));
        let notice = uid.and_then(|u| self.notices.get(&u)).copied();
        if rings && do_not_disturb().await { return }
        let mut actions = vec!["default", if fr { "Ouvrir dans Omaphone" } else { "Open in Omaphone" }];
        if rings && notice.is_some_and(|n| n.yes) { actions.extend(["answer", if fr { "Décrocher" } else { "Answer" }]) }
        if rings && notice.is_some_and(|n| n.no) { actions.extend(["refuse", if fr { "Refuser" } else { "Decline" }]) }
        if to.is_some() { actions.extend(["reply", if fr { "Répondre" } else { "Reply" }]) }
        // An app seen for the first time: its logo takes a second or two. A call
        // doesn't wait for it.
        if logo(&app).is_none() && self.drawn.insert(app.clone()) { if rings { tokio::spawn(draw(app.clone(), 20)); } else { draw(app.clone(), 4).await } }
        let icon = logo(&app).unwrap_or_else(|| "omaphone".into());
        let mut hints: HashMap<&str, Value> = [("desktop-entry", Value::from("omaphone"))].into();
        if card.passing { hints.insert("transient", Value::from(true)); }
        if app == MESSAGES { hints.insert("category", Value::from("im.received")); }
        if notice.is_some_and(|n| n.silent) { hints.insert("urgency", Value::from(0u8)); }
        // It stays there as long as it rings, over a film too: Omarchy lets
        // what is urgent through from this sender, and from no other.
        if rings { hints.extend([("urgency", Value::from(2u8)), ("category", Value::from("call.incoming"))]) }
        let before = self.shown.iter().find(|(_, s)| uid.is_some() && s.uid == uid).map_or(0, |(id, _)| *id);
        let name = if rings { "notify-send".into() } else { self.names.get(&app).cloned().unwrap_or_else(|| "iPhone".into()) };
        let sent = within(5, self.session.call_method(Some(NOTES.0), NOTES.1, Some(NOTES.0), "Notify", &(name, before, icon, &card.title, &card.body, actions, hints, -1i32))).await;
        let Ok(id) = sent.and_then(|r| r.body().deserialize::<u32>()) else { return };
        self.shown.insert(id, Shown { uid, app, to, title: card.title, body: card.body });
        if self.shown.len() > 200 && let Some(first) = self.shown.keys().min().copied() { self.shown.remove(&first); }
    }

    async fn from_desktop(&mut self, m: &Message) {
        if m.header().member().map(|m| m.as_str()) != Some("ActionInvoked") { return }
        let body = m.body();
        let Ok((id, action)) = body.deserialize::<(u32, &str)>() else { return };
        let Some(s) = self.shown.get(&id) else { return };
        let call = s.uid.filter(|uid| self.calls.contains_key(uid));
        if let "answer" | "refuse" = action {
            let Some(uid) = call else { return };
            let yes = action == "answer";
            if let Err(e) = self.write(&ancs::act(uid, yes)).await { println!("the call goes on as it was: {e}") } else if let Some(c) = self.calls.get_mut(&uid) { c.refused = !yes }
            return;
        }
        // A call is on the iPhone's screen by itself.
        let words = match action { "default" if call.is_some() => vec![], "default" => vec!["--open".into(), s.app.clone()], "reply" if s.to.is_some() => vec!["--reply".into(), id.to_string()], _ => return };
        // A window isn't part of this service: it would have to do with its
        // means, which are small, and would end with it.
        let mut run = tokio::process::Command::new("uwsm-app");
        run.arg("--").arg(program().as_std().get_program());
        for mut run in [run, program()] { if let Ok(mut child) = run.args(&words).process_group(0).spawn() { tokio::spawn(async move { let _ = child.wait().await; }); return } }
    }

    async fn order(&mut self, order: Order) {
        match order {
            Order::Over => { self.taken = None; self.say_call().await }
            Order::Quiet(on, sure) => { let press = if on { self.loud.quiet(sure, Instant::now()) } else { self.loud.back(Instant::now()) }; self.press(press).await }
            Order::Messages(tx) => { let _ = tx.send(self.messages.state()); }
            Order::Read(id, tx) => { let _ = tx.send(self.shown.get(&id).filter(|s| s.to.is_some()).map(|s| (s.title.clone(), s.body.clone()))); }
            Order::Reply(id, text, tx) => match (self.shown.get(&id).and_then(|s| s.to.as_ref()), &self.phone) {
                (Some(to), Some(p)) if !text.trim().is_empty() => self.messages.send(&p.address, to, text.trim(), tx).await,
                _ => { let _ = tx.send(false); }
            },
        }
    }

    fn alarm(&self) -> Option<Instant> {
        [self.asked.as_ref().map(|a| a.1), self.retry, self.settles, self.held.iter().map(|h| h.0).min(),
            self.loud.alarm(), self.calls.values().map(|c| c.since + RINGS).min(), self.taken.map(|t| t + TALKS)].into_iter().flatten().min()
    }

    async fn rang(&mut self) {
        let now = Instant::now();
        let due = |t: &mut Option<Instant>| t.take_if(|t| *t <= now).is_some();
        if let Some((ask, _)) = self.asked.take_if(|a| a.1 <= now) {
            match ask {
                Ask::App(id) => self.named(id, String::new()).await,
                Ask::Notification(uid) => if self.again.replace(uid) != Some(uid) { self.queue.push_front(ask) },
            }
            self.next().await;
        }
        if self.loud.alarm().is_some_and(|t| t <= now) { let press = self.loud.rang(now); self.press(press).await }
        if due(&mut self.retry) && self.attach().await.is_err() { self.retry = Some(now + Duration::from_secs(30)) }
        if due(&mut self.settles) { if self.queue.is_empty() && self.asked.is_none() { self.catch_up().await } else { self.settles = Some(now + seconds(0.5)) } }
        self.taken.take_if(|t| *t + TALKS <= now);
        self.hush(|c| c.since + RINGS <= now).await;
        let (due, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.held).into_iter().partition(|h| h.0 <= now);
        self.held = rest;
        for (_, since, rule, uid, app, card) in due { if !rule.told(since) { self.show(uid, app, card, None).await } }
    }
}

/// Asks the iPhone for the logo of an app, which Omaphone then keeps.
async fn draw(app: String, most: u64) {
    let mut ask = program();
    ask.args(["--icons", &app]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
    let _ = timeout(Duration::from_secs(most), ask.status()).await;
}

/// The desktop was asked to keep quiet, which goes for calls as well.
async fn do_not_disturb() -> bool {
    let mut ask = tokio::process::Command::new("omarchy-shell");
    ask.args(["notifications", "isDnd"]).stdin(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
    timeout(Duration::from_secs(1), ask.output()).await.is_ok_and(|o| o.is_ok_and(|o| o.stdout.trim_ascii() == b"on"))
}

async fn listen(c: &Connection, sender: &str, interface: Option<&str>) -> Res<MessageStream> {
    let mut rule = MatchRule::builder().msg_type(Type::Signal).sender(sender)?;
    if let Some(i) = interface { rule = rule.interface(i)? }
    MessageStream::for_match_rule(rule.build(), c, Some(256)).await
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Res<()> {
    if std::env::args().nth(1).as_deref() == Some("watch") { return watch::run().await }
    // The tests give both their own bus, with a fake iPhone on it.
    let system = match std::env::var("OMAPHONE_TEST_BUS") { Ok(a) => zbus::connection::Builder::address(a.as_str())?.build().await?, Err(_) => Connection::system().await? };
    let session = Connection::session().await?;
    let names = fdo::DBusProxy::new(&session).await?;
    let mut mirrors = names.receive_name_owner_changed_with_args(&[(0, MIRROR.0)]).await?;
    let (tx, mut orders) = mpsc::unbounded_channel();
    let said = Arc::new(Said::default());
    session.object_server().at(SELF.1, Door { orders: tx.clone(), said: said.clone() }).await?;
    session.request_name(SELF.0).await?;
    let door = Some(session.object_server().interface(SELF.1).await?);
    let mut bluez = listen(&system, BLUEZ, None).await?;
    let mut sleep_signal = listen(&system, "org.freedesktop.login1", Some("org.freedesktop.login1.Manager")).await?;
    let mut desktop = listen(&session, NOTES.0, Some(NOTES.0)).await?;
    let messages = Messages::new(session.clone());
    let was = owed::read();
    said.loud.store((-1f32).to_bits(), Relaxed);
    said.owed.store(was.unwrap_or(0.0).to_bits(), Relaxed);
    let mut s = Service { system, session, door, said, loud: Loud::owing(was), bare: None, wanted: None, opening: false, failed: String::new(), missed: last::read(), settles: None,
        late: Vec::new(), slept: None, again: None, calls: HashMap::new(), taken: None, phone: None, queue: VecDeque::new(), asked: None, answer: Vec::new(), notices: HashMap::new(), names: HashMap::new(), unnamed: Vec::new(), held: Vec::new(), shown: HashMap::new(), messages, drawn: HashSet::new(), retry: None, tries: 0 };
    if s.attach().await.is_err() { s.retry = Some(Instant::now() + Duration::from_secs(10)) }
    let mut stop = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).map_err(|e| zbus::Error::InputOutput(e.into()))?;
    let work = async {
        type Opening = Pin<Box<dyn Future<Output = (OwnedObjectPath, String, io::Result<att::Link>)>>>;
        let mut opening: Option<Opening> = None;
        loop {
            // It takes a while when the iPhone is far: nothing waits for it.
            if let Some((device, address)) = s.wanted.take() { opening = Some(Box::pin(async move { let link = att::Link::open(&address).await; (device, address, link) })) }
            let press = s.loud.busy(!s.calls.is_empty() || s.taken.is_some(), Instant::now());
            if press.is_some() { s.press(press).await }
            let alarm = s.alarm();
            tokio::select! {
                (device, address, link) = async { match &mut opening { Some(o) => o.await, None => std::future::pending().await } } => { opening = None; s.opened(device, address, link).await }
                what = async { match &mut s.phone { Some(Phone { way: Way::Own(l), .. }) => l.next().await, _ => std::future::pending().await } } => s.heard(what).await,
                Some(Ok(m)) = bluez.next() => s.from_bluez(&m).await,
                Some(Ok(m)) = desktop.next() => s.from_desktop(&m).await,
                Some(Ok(m)) = sleep_signal.next() => if m.header().member().map(|m| m.as_str()) == Some("PrepareForSleep") && let Ok(asleep) = m.body().deserialize::<bool>() {
                    if asleep { s.slept = Some(SystemTime::now()) } else if s.phone.is_none() { (s.tries, s.retry) = (0, Some(Instant::now() + seconds(4.0))) }
                },
                Some(m) = mirrors.next() => if m.args().is_ok_and(|a| a.new_owner().is_some()) { s.mirrored() } else { s.order(Order::Quiet(false, false)).await },
                Some(o) = orders.recv() => s.order(o).await,
                _ = async { match alarm { Some(a) => sleep_until(a).await, None => std::future::pending().await } } => s.rang().await,
            }
        }
    };
    // Asked to leave, it does, whatever it waits for.
    tokio::select! { _ = work => {} _ = stop.recv() => {} }
    if s.phone.is_some() && s.missed.is_none() { last::write(SystemTime::now()) }
    let last = s.loud.last();
    let _ = timeout(Duration::from_secs(1), s.press(last)).await;
    let _ = timeout(Duration::from_secs(1), s.hush(|_| true)).await;
    let _ = timeout(Duration::from_secs(3), s.messages.close()).await;
    Ok(())
}
