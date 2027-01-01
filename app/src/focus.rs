//! The iPhone's focus modes, such as Sleep or Work. Nothing tells them to a
//! computer, nor changes them, so this goes the way a hand would: it pulls the
//! control centre down, looks there for the button by its name, and holds it
//! until the iPhone shows its own list. What is chosen there is up to the user.
//!
//! The names come from the iPhone's accessibility service. Asked to, it tells
//! what lies under a finger instead of letting it press: wherever the finger
//! goes to look for the button, nothing changes.
use std::{sync::atomic::{AtomicBool, Ordering::Relaxed}, time::Duration};

use idevice::{Idevice, IdeviceError, ReadWrite, core_device::{DigitizerEventType, TOUCHSCREEN_STATE_CONTACT, TOUCHSCREEN_STATE_RELEASE}, dvt::{message::AuxValue, remote_server::RemoteServerClient}};
use plist::Value;
use tokio::time::{Instant, sleep, timeout_at};

use crate::{link::Res, mark, phone::Side, session::{Hands, Way, part}};

/// What is asked to be opened, in the place of an app: its list of modes, and
/// the one of its notifications.
pub const NAME: &str = "focus";
pub const LIST: &str = "notifications";
/// The apps that are open, and the control centre.
pub const APPS: &str = "apps";
pub const CONTROL: &str = "control";

type Spot = (f32, f32);
const fn ms(n: u64) -> Duration { Duration::from_millis(n) }

/// Shows the iPhone's list, when the button is found. When it isn't, the control
/// centre stays open: the rest is one press by hand. `turn` tells how the app in
/// front is held, in quarters to the right. It gives up after a while, or when
/// the mirror is `leaving`, and never leaves its finger there.
pub async fn show(way: &mut Way, hands: &Hands, turn: u8, leaving: &AtomicBool) -> Res<bool> {
    let (looked, end) = (looked_for(), Instant::now() + ms(8000));
    let (names, pulled) = tokio::join!(timeout_at(end, Names::new(way)), async { if looked.is_none() { pull(hands, turn, 0.9, 0.4).await?; sleep(ms(350)).await } Ok::<_, IdeviceError>(()) });
    pulled?;
    let mut walk = Walk { names: names??, hands, last: None, leaving };
    let found = timeout_at(end, seek(&mut walk, |n| looked.as_ref().map_or_else(|| is_it(n), |l| n.split(',').next() == Some(l)))).await;
    walk.lift().await?;
    let Some(at) = found?? else { return Ok(false) };
    mark!("STEP found");
    // Held, the button only opens: a tap could change the mode.
    hands.finger.lock().await.send_touchscreen(TOUCHSCREEN_STATE_CONTACT, part(at.0), part(at.1), None).await?;
    sleep(ms(700)).await;
    hands.finger.lock().await.send_touchscreen(TOUCHSCREEN_STATE_RELEASE, part(at.0), part(at.1), None).await?;
    mark!("STEP held");
    Ok(true)
}

/// For the trials, in the iPhone's own Tips and nowhere else: what is in front
/// there, by its names, or a tap on what is called OMAPHONE_TIP.
#[cfg(feature = "trial")]
pub async fn tips(way: &mut Way, hands: &Hands, leaving: &AtomicBool, tap: bool) -> Res<()> {
    let mut a: idevice::core_device::AppServiceClient<Box<dyn ReadWrite>> = way.to().await?;
    let its: Vec<u32> = a.list_processes().await?.iter().filter(|p| p.executable_url.as_ref().is_some_and(|u| u.relative.ends_with("/Tips.app/Tips"))).map(|p| p.pid).collect();
    let mut names = Names::new(way).await?;
    let of_tips = |id: &[u8]| id.get(..4).and_then(|b| b.try_into().ok()).is_some_and(|b| its.contains(&u32::from_le_bytes(b)));
    // An app that has just opened may need a while before it names anything, and
    // the first thing is only told by coming from another.
    let mut all = Vec::new();
    for _ in 0..6 {
        names.step(false, Instant::now() + ms(400)).await?;
        for i in 0..if tap { 1 } else { 18 } {
            let Some((id, name)) = names.step(i == 0, Instant::now() + ms(700)).await? else { break };
            if !of_tips(&id) { return Err(format!("something else than Tips is in front, after {}", all.len()).into()) }
            all.push(name);
        }
        if !all.is_empty() { break }
        sleep(ms(300)).await;
    }
    if all.is_empty() { return Err("nothing has a name".into()) }
    if !tap { mark!("TIPS {}", all.join(" | ").replace('\n', " ")); return Ok(()) }
    let wanted = std::env::var("OMAPHONE_TIP")?;
    let mut walk = Walk { names, hands, last: None, leaving };
    // Down the page, slower than over the control centre: it takes its time.
    let look = async {
        for i in 0..36 {
            let at = (0.3, 0.14 + 0.022 * i as f32);
            let said = stand(&mut walk, at, if i == 0 { 1200 } else { 260 }).await?;
            if let Some(n) = &said { mark!("TOLD {:.2} {}", at.1, n.chars().take(50).collect::<String>()); if n.starts_with(&wanted) { return Ok(Some((at.0, at.1 + 0.012))) } }
        }
        Res::Ok(None)
    };
    let found = timeout_at(Instant::now() + ms(12000), look).await;
    walk.lift().await?;
    let at = found??.ok_or("it isn't there")?;
    sleep(ms(150)).await;
    hands.finger.lock().await.send_touchscreen(TOUCHSCREEN_STATE_CONTACT, part(at.0), part(at.1), None).await?;
    sleep(ms(60)).await;
    hands.finger.lock().await.send_touchscreen(TOUCHSCREEN_STATE_RELEASE, part(at.0), part(at.1), None).await?;
    mark!("TIPS tapped at {at:?}");
    Ok(())
}

/// Where a finger goes, so far across, from so far down to so far down, as the app
/// in front is held.
fn line(turn: u8, across: f32, (from, to): (f32, f32), steps: usize) -> (Side, Vec<Spot>) {
    let (side, on): (Side, fn(f32, f32) -> Spot) = match turn { 1 => (Side::Left, |x, y| (y, 1.0 - x)), 3 => (Side::Right, |x, y| (1.0 - y, x)), _ => (Side::Top, |x, y| (x, y)) };
    (side, (0..=steps).map(|i| on(across, from + (to - from) * i as f32 / steps as f32)).collect())
}
async fn stroke(hands: &Hands, (side, way): (Side, Vec<Spot>), pause: u64) -> Result<(), IdeviceError> {
    for (i, (x, y)) in way.iter().enumerate() {
        if i > 0 { sleep(ms(pause)).await }
        hands.edge(side, *x, *y, if i == 0 { DigitizerEventType::Start } else { DigitizerEventType::Position }).await?;
    }
    let (x, y) = way[way.len() - 1];
    hands.edge(side, x, y, DigitizerEventType::End).await
}
/// The control centre comes from the corner on the right, and the notifications
/// from anywhere else.
async fn pull(hands: &Hands, turn: u8, across: f32, far: f32) -> Result<(), IdeviceError> { stroke(hands, line(turn, across, (0.0, far), 14), 12).await }

/// Pulls down the iPhone's own list of its notifications.
pub async fn list(hands: &Hands, turn: u8) -> Result<(), IdeviceError> { pull(hands, turn, 0.3, 0.75).await }

/// Pulls down the control centre.
pub async fn control(hands: &Hands, turn: u8) -> Result<(), IdeviceError> { pull(hands, turn, 0.9, 0.4).await }

/// Brings up the apps that are open. The finger rests on its way up: one that leaves at speed
/// goes home.
pub async fn apps(hands: &Hands, turn: u8) -> Result<(), IdeviceError> { stroke(hands, rise(turn), 14).await }
fn rise(turn: u8) -> (Side, Vec<Spot>) {
    let (top, mut way) = line(turn, 0.5, (1.0, 0.58), 12);
    way.extend([way[12]; 24]);
    (match top { Side::Left => Side::Right, Side::Right => Side::Left, _ => Side::Bottom }, way)
}

/// In the trials, another button of another app.
fn looked_for() -> Option<String> {
    #[cfg(feature = "trial")]
    { static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0); if let Ok(l) = std::env::var("OMAPHONE_FIND") { return l.split(',').nth(N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)).map(str::to_owned) } }
    None
}

/// The button's own name in the iPhone's languages, or that of the mode that is
/// on: either may come first.
fn is_it(name: &str) -> bool {
    const OWN: [&str; 20] = ["focus", "fokus", "fókusz", "concentra", "full immersion", "keskitty", "skupieni", "soustřed", "sústred", "odak", "συγκέντρωση", "фокус", "зосеред", "集中", "집중", "专注", "專注", "تركيز", "โฟกัส", "tập trung"];
    const MODES: [&str; 14] = ["foco", "do not disturb", "sleep", "work", "personal", "driving", "reduce interruptions", "ne pas déranger", "repos", "sommeil", "travail", "personnel", "conduite", "réduire les interruptions"];
    let first = name.split(',').next().unwrap_or_default().trim().to_lowercase();
    // "Mode Concentration", "Modo de concentração"…
    let bare = if first.starts_with("mod") { first.splitn(3, ' ').find(|w| OWN.iter().any(|o| w.starts_with(o))).unwrap_or(&first) } else { &first };
    OWN.iter().any(|o| bare.starts_with(o)) || MODES.contains(&first.as_str())
}

/// Where the buttons of the control centre can be: in four columns, and in rows
/// closer to each other than a button is high. The likeliest come first.
fn places() -> Vec<Spot> {
    let mut rows: Vec<f32> = (0..14).map(|i| 0.12 + 0.06 * i as f32).collect();
    rows.sort_by(|a, b| (a - 0.42).abs().total_cmp(&(b - 0.42).abs()));
    std::iter::once((0.19, 0.2)).chain(rows.into_iter().flat_map(|y| [0.19, 0.395, 0.605, 0.81].map(|x| (x, y)))).collect()
}

/// A finger that is told what it is on. It hears of it a little late, and only
/// when it isn't on the same any more: between two buttons, nothing is said.
trait Finger {
    async fn put(&mut self, at: Spot) -> Res<()>;
    async fn told(&mut self, until: Instant) -> Option<String>;
}

/// The name of what is there, when it isn't what it was on already.
async fn stand(f: &mut impl Finger, at: Spot, wait: u64) -> Res<Option<String>> { f.put(at).await?; Ok(f.told(Instant::now() + ms(wait)).await) }

/// Goes over the places in one stroke, and stops on the one with that name.
async fn seek(f: &mut impl Finger, is_it: impl Fn(&str) -> bool) -> Res<Option<Spot>> {
    let way = places();
    // One with a name to start from. The very first takes longer to come. When
    // nothing says a name, the finger goes no further.
    let mut start = None;
    for (i, at) in way.iter().take(12).enumerate() { if let Some(n) = stand(f, *at, if i == 0 { 700 } else { 80 }).await? { if is_it(&n) { return Ok(Some(*at)) } start = Some((i, *at)); break } }
    let Some((from, start)) = start else { return Ok(None) };
    for i in from + 1..way.len() + 5 {
        f.put(way[i.min(way.len() - 1)]).await?;
        let (until, mut passed) = (Instant::now() + ms(16), false);
        while let Some(n) = f.told(until).await { passed |= is_it(&n) }
        if !passed { continue }
        // It has gone on since. From where it started, so that its name is told
        // again, it goes back over the last places one by one.
        f.put(start).await?;
        while f.told(Instant::now() + ms(80)).await.is_some() {}
        for at in way[..way.len().min(i + 1)].iter().rev().take(9) { if stand(f, *at, 80).await?.is_some_and(|n| is_it(&n)) { return Ok(Some(*at)) } }
        return Ok(None);
    }
    Ok(None)
}

struct Walk<'a> { names: Names, hands: &'a Hands, last: Option<Spot>, leaving: &'a AtomicBool }
impl Finger for Walk<'_> {
    async fn put(&mut self, at: Spot) -> Res<()> {
        if self.leaving.load(Relaxed) { return Err("leaving".into()) }
        if self.last.is_none() && !self.names.instead(true).await? { return Err("it would press".into()) }
        self.last = Some(at);
        Ok(self.hands.finger.lock().await.send_touchscreen(TOUCHSCREEN_STATE_CONTACT, part(at.0), part(at.1), None).await?)
    }
    async fn told(&mut self, until: Instant) -> Option<String> { loop { let (what, about) = self.names.hear(until).await?; if what == "hostInspectorCurrentElementChanged:" { return Some(caption(&about).to_owned()) } } }
}
impl Walk<'_> {
    /// The next finger presses again.
    async fn lift(&mut self) -> Res<()> {
        if let Some((x, y)) = self.last.take() { self.hands.finger.lock().await.send_touchscreen(TOUCHSCREEN_STATE_RELEASE, part(x), part(y), None).await?; }
        self.names.instead(false).await.map(|_| ())
    }
}

/// The accessibility service.
pub struct Names(RemoteServerClient<Box<dyn ReadWrite>>);
impl Names {
    pub async fn new(way: &mut Way) -> Res<Self> {
        let port = way.rsd.services.get("com.apple.accessibility.axAuditDaemon.remoteserver.shim.remote").ok_or("no accessibility service")?.port;
        let mut device = Idevice::new(Box::new(way.net.connect(port).await?), "omaphone");
        device.rsd_checkin().await?;
        let mut n = Self(RemoteServerClient::new(device.get_socket().ok_or("no connection")?));
        // Nothing is drawn around what it names.
        n.ask("deviceInspectorShowVisuals:", 0).await?;
        Ok(n)
    }
    async fn ask(&mut self, what: &str, with: i64) -> Result<(), IdeviceError> { self.0.root_channel().call_method(Some(what), Some(vec![AuxValue::archived_value(with)]), false).await }
    /// The next finger is told names instead of pressing, or no more. True once
    /// the iPhone says so.
    async fn instead(&mut self, on: bool) -> Res<bool> {
        let mode = if on { 2 } else { 0 };
        self.ask("deviceInspectorSetMonitoredEventType:", mode).await?;
        let until = Instant::now() + ms(1000);
        while let Some((what, about)) = self.hear(until).await { if what == "hostInspectorMonitoredEventTypeChanged:" && about.as_signed_integer() == Some(mode) { return Ok(true) } }
        Ok(false)
    }
    /// The first thing in front, or the one after the last: how iOS calls it, and
    /// its name. No finger is needed, and nothing is pressed.
    pub async fn step(&mut self, first: bool, until: Instant) -> Res<Option<(Vec<u8>, String)>> {
        let pass = |v: Value| Value::Dictionary([("ObjectType".to_owned(), Value::from("passthrough")), ("Value".to_owned(), v)].into_iter().collect());
        let how = [("allowNonAX", 0), ("direction", if first { 5 } else { 4 }), ("includeContainers", 0)].into_iter().map(|(k, v)| (k.to_owned(), pass(Value::from(v)))).collect();
        self.0.root_channel().call_method(Some("deviceInspectorMoveWithOptions:"), Some(vec![AuxValue::archived_value(pass(Value::Dictionary(how)))]), false).await?;
        while let Some((what, about)) = self.hear(until).await {
            if what != "hostInspectorCurrentElementChanged:" { continue }
            let own = |v: &Value, k: &str| v.as_dictionary().and_then(|d| d.get(k)).cloned();
            return Ok(own(&about, "ElementValue_v1").and_then(|e| own(&e, "PlatformElementValue_v1")).and_then(|p| p.as_data().map(|d| (d.to_vec(), caption(&about).to_owned()))));
        }
        Ok(None)
    }
    /// The next thing it says, and what about.
    async fn hear(&mut self, until: Instant) -> Option<(String, Value)> {
        let m = timeout_at(until, self.0.root_channel().read_message()).await.ok()?;
        let m = m.ok()?;
        let about = m.aux.as_ref().and_then(|a| match a.values.first() { Some(AuxValue::Array(r)) => ns_keyed_archive::decode::from_bytes(r).ok(), _ => None });
        Some((m.data.as_ref().and_then(|d| d.as_string()).unwrap_or_default().to_owned(), about.as_ref().map_or(Value::Boolean(false), bare)))
    }
}

/// Takes the wrappers of its archives away.
fn bare(v: &Value) -> Value {
    match v {
        Value::Dictionary(d) if d.contains_key("ObjectType") => d.get("Value").map_or(Value::Boolean(false), bare),
        Value::Dictionary(d) => Value::Dictionary(d.iter().map(|(k, v)| (k.clone(), bare(v))).collect()),
        Value::Array(a) => Value::Array(a.iter().map(bare).collect()),
        v => v.clone(),
    }
}
/// What the iPhone would say aloud.
fn caption(v: &Value) -> &str { v.as_array().and_then(|a| a.first()).unwrap_or(v).as_dictionary().and_then(|d| d.get("CaptionTextValue_v1")).and_then(|c| c.as_string()).unwrap_or_default() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_name_is_known() {
        for n in ["Concentration", "Concentration, Repos, activé", "Repos, activé", "Focus, off", "Fokus", "Mode Concentration", "Modo de concentração", "集中モード", "Ne pas déranger"] { assert!(is_it(n), "{n}") }
        for n in ["", "Lecture", "Bluetooth, Ford Focus", "Point d’accès personnel", "Réseau", "Minuteur", "Mode Avion", "Mode sombre", "Focale", "Lampe torche"] { assert!(!is_it(n), "{n}") }
    }

    #[test]
    fn from_the_top_however_it_lies() {
        let ends = |turn| { let (side, way) = line(turn, 0.3, (0.0, 0.75), 14); (side, way[0], way[14]) };
        assert_eq!(ends(0), (Side::Top, (0.3, 0.0), (0.3, 0.75)));
        // Its top is then on the left of the upright screen, or on the right.
        assert_eq!(ends(1), (Side::Left, (0.0, 0.7), (0.75, 0.7)));
        assert_eq!(ends(3), (Side::Right, (1.0, 0.3), (0.25, 0.3)));
    }

    /// It comes from the bottom of what is in front, and rests for a third of a second.
    #[test]
    fn up_to_the_open_apps_however_it_lies() {
        let near = |s: Spot| ((s.0 * 100.0).round() / 100.0, (s.1 * 100.0).round() / 100.0);
        let ends = |turn| { let (side, way) = rise(turn); assert!(way.len() == 37 && way[12..].iter().all(|s| *s == way[12])); (side, near(way[0]), near(way[36])) };
        assert_eq!(ends(0), (Side::Bottom, (0.5, 1.0), (0.5, 0.58)));
        assert_eq!(ends(1), (Side::Right, (1.0, 0.5), (0.58, 0.5)));
        assert_eq!((ends(3).0, ends(3).1), (Side::Left, (0.0, 0.5)));
    }

    /// A control centre of buttons by their middle, with names told as late as
    /// the iPhone's.
    struct Board { buttons: Vec<(Spot, &'static str)>, on: &'static str, late: std::collections::VecDeque<(Instant, &'static str)>, at: Spot, tried: usize }
    impl Board { fn under(&self, at: Spot) -> Option<&'static str> { self.buttons.iter().find(|((x, y), _)| (at.0 - x).abs() < 0.085 && (at.1 - y).abs() < 0.04).map(|b| b.1) } }
    impl Finger for Board {
        async fn put(&mut self, at: Spot) -> Res<()> { (self.at, self.tried) = (at, self.tried + 1); if let Some(n) = self.under(at) && n != self.on { self.on = n; self.late.push_back((Instant::now() + ms(38), n)) } Ok(()) }
        async fn told(&mut self, until: Instant) -> Option<String> { let Some((when, n)) = self.late.front().copied().filter(|l| l.0 <= until) else { tokio::time::sleep_until(until).await; return None }; tokio::time::sleep_until(when).await; self.late.pop_front(); Some(n.into()) }
    }
    fn board(names: &[&'static str]) -> Board { let columns = [0.19, 0.395, 0.605, 0.81]; Board { buttons: names.iter().enumerate().filter(|(_, n)| !n.is_empty()).map(|(i, n)| ((columns[i % 4], 0.136 + 0.095 * (i / 4) as f32), *n)).collect(), on: "", late: Default::default(), at: (0.0, 0.0), tried: 0 } }

    #[tokio::test(start_paused = true)]
    async fn the_button_is_found_wherever_it_is() {
        let mut most = Duration::ZERO;
        for place in [0, 5, 8, 12, 13, 15, 18, 31] {
            let mut names = ["Wi-Fi", "Bluetooth", "Titre", "Lecture", "AirDrop", "Données", "Avancer", "AirPlay", "Rotation", "Silence", "Luminosité", "Volume", "Miroir", "Lampe", "Minuteur", "Calculette", "Appareil", "", "Maison", "", "Dictaphone", "", "", "", "Notes", "Loupe", "", "", "", "", "", "Batterie"];
            names[place] = "Concentration, Repos, activé";
            let mut b = board(&names);
            let began = Instant::now();
            let at = seek(&mut b, is_it).await.unwrap().expect("found");
            assert_eq!(b.under(at), Some(names[place]), "{place}: {at:?}");
            assert_eq!(b.at, at, "it stands there");
            most = most.max(began.elapsed());
        }
        assert!(most < ms(2500), "{most:?}");
        assert!(seek(&mut board(&["Wi-Fi", "Bluetooth", "", "Lecture"]), is_it).await.unwrap().is_none());
        // Nobody answers: the finger doesn't go far.
        let mut deaf = board(&[]);
        assert!(seek(&mut deaf, is_it).await.unwrap().is_none() && deaf.tried == 12);
    }
}
