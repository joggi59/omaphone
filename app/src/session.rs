//! One session with the iPhone: its picture and its sound here, touches and
//! keys there. Nothing typed is ever logged.
use std::{cell::Cell, collections::VecDeque, rc::Rc, sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU32, AtomicU8, AtomicUsize, Ordering::Relaxed}}, time::{Duration, Instant}};

use futures_util::StreamExt;
use idevice::{
    IdeviceError, ReadWrite, RsdService,
    core_device::{
        AppServiceClient, ButtonState, CallInfoBlob, CoreDeviceServiceClient, DigitizerEdge, DigitizerEventType, DigitizerTarget, DisplayServiceClient, HevcDepacketizer, IndigoHidClient, NEGOTIATOR_MODE_COREDEVICE_AUDIO, NEGOTIATOR_MODE_REMOTE_DESKTOP_SCREEN, OrientationServiceClient,
        ReportBlock, RotationDirection, RtpPacket, ScreenVideoOptions, TouchscreenContact, UniversalHidServiceClient,
        build_keyframe_request, build_receiver_report, build_screen_audio_offer_with, build_screen_video_offer_with, build_sdes, build_start_audio_parameters, build_start_video_parameters,
    },
    diagnostics_relay::DiagnosticsRelayClient,
    lockdown::LockdownClient,
    provider::RsdProvider,
    rsd::RsdHandshake,
    springboardservices::{InterfaceOrientation, SpringBoardServicesClient},
    tcp::handle::{AdapterHandle, UdpSocketHandle},
};
use tokio::{sync::{Notify, mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel}, oneshot, watch}, time::{sleep, sleep_until, timeout}};

use crate::{clip, coded::Pictures, files, focus, lamp::{self, Lamp}, link::{self, Line, MODEL, Res}, mark, photo::{self, Sent}, prompt, phone::{Button, Call, News, Order, Side, Status, Why}, typist::{self, Hole, Place, Typist, Went}, ui::T};

pub type Wire = Box<dyn ReadWrite>;
type Shared<T> = Arc<tokio::sync::Mutex<T>>;
type When = tokio::time::Instant;
type Done = Result<(), IdeviceError>;
const INFO: &str = "com.apple.coredevice.deviceinfo";

/// `opened` tells that the iPhone was found locked before, and opened from here:
/// it has to be locked again at the end, whatever happened in between.
pub async fn run(mut orders: UnboundedReceiver<Order>, news: UnboundedSender<News>, pictures: Pictures, opened: bool, hole: Rc<Cell<Hole>>, fits: Rc<Cell<(i32, i32)>>) -> Result<(), Why> {
    let end = session(&mut orders, &news, &pictures, opened, hole.clone(), &fits).await.map_err(|e| match e.to_string().as_str() {
        "unpaired" => Why::Unpaired, "notfound" => Why::NotFound, "stranger" => Why::Stranger, "closed" => Why::Closed, "lost" => Why::Lost, "noddi" => Why::NoImage,
        "image" => { eprintln!("omaphone: the iPhone got the developer image, but never said that it took it"); Why::Image }
        other => { eprintln!("omaphone: {}", brief(other)); Why::Other }
    });
    // What was typed since then went nowhere.
    while let Ok(o) = orders.try_recv() { if typed(&o) { hole.set(Hole::open()) } }
    end
}

/// An error as one line of the journal.
fn brief(e: impl std::fmt::Display) -> String { e.to_string().replace('\n', " ").chars().take(400).collect() }

/// Where the iPhone's services are. Each task has its own.
#[derive(Clone)]
pub struct Way { pub net: AdapterHandle, pub rsd: RsdHandshake }
impl Way {
    pub async fn to<T: RsdService>(&mut self) -> Result<T, IdeviceError> { T::connect_rsd(&mut self.net, &mut self.rsd).await }
    async fn info(&mut self) -> Res<CoreDeviceServiceClient<Wire>> { let port = self.rsd.services.get(INFO).ok_or("noimage")?.port; Ok(CoreDeviceServiceClient::new(self.net.connect_to_service_port(port).await?).await?) }
}

/// Ends the session when what it can't do without ends, whatever the reason.
struct Needed(Arc<Notify>);
impl Drop for Needed { fn drop(&mut self) { self.0.notify_one() } }

/// Stops what runs beside the session when it ends.
struct Beside(Vec<tokio::task::JoinHandle<()>>);
impl Drop for Beside { fn drop(&mut self) { for t in &self.0 { t.abort() } } }

/// Which iPhone it is, and which iOS runs on it.
fn makes(rsd: &RsdHandshake) -> String { ["ProductType", "BuildVersion"].map(|k| rsd.properties.get(k).and_then(|v| v.as_string()).unwrap_or("?")).join(" ") }
/// The same one, when it gave nothing to a way to ask for its picture less than a week
/// ago: to the finest, or to any that isn't as large as its screen. Nobody waits for that
/// at each start.
fn refuses(what: &str, who: &str) -> bool {
    let path = link::data_dir().join(what);
    std::fs::read_to_string(&path).is_ok_and(|t| t.trim() == who) && path.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|t| t < Duration::from_secs(7 * 86400)))
}

/// The picture is asked for in this way; or that one gave nothing, and another comes.
enum Ask<O> { For(O), Another { stops: bool } }
/// Asks in one way after the other, until something comes that can be shown. The touch
/// services refuse to open before that. Tells whether the first ways are of no use with
/// this iPhone.
async fn ask<O>(mut asks: VecDeque<O>, want: &Want, mut does: impl AsyncFnMut(Ask<&O>) -> Result<(), IdeviceError>) -> Result<bool, IdeviceError> {
    let (mut hung_up, mut less) = (false, false);
    while let Some(o) = asks.pop_front() {
        // What came of the one before doesn't count.
        want.fits.store(false, Relaxed);
        let _ = timeout(Duration::ZERO, want.first.notified()).await;
        let (asked, last) = (When::now(), asks.is_empty());
        let comes = async { does(Ask::For(&o)).await?; want.first.notified().await; Ok(want.fits.load(Relaxed)) };
        let mut stops = false;
        match timeout(Duration::from_secs(if last { 8 } else { 4 }), comes).await {
            // That is only sure when the other one was there at once: else it may have
            // been the network.
            Ok(Ok(true)) => return Ok(less && asked.elapsed() < Duration::from_secs(1)),
            Ok(Err(e)) if last => return Err(e),
            _ if last => break,
            // It was asleep, and hung up: that says nothing of what was asked.
            Ok(Err(IdeviceError::Socket(_))) => { mark!("STEP hung up"); if !std::mem::replace(&mut hung_up, true) { asks.push_front(o) } }
            Ok(Err(e)) => { mark!("STEP refused: {e:?}"); less = true }
            _ => { mark!("STEP nothing that can be shown came"); (less, stops) = (true, true) }
        }
        does(Ask::Another { stops }).await?;
    }
    Ok(false)
}

/// When the network last got too slow for the finest picture, and how long the usual one
/// stays from then on. Should the mirror have to begin again soon after, it asks for that
/// one: it would only get there again.
static SLOWED: Mutex<Option<(When, Duration)>> = Mutex::new(None);

/// The size the picture is asked for in, when it is shown over so many pixels; none when
/// it had better come as large as the iPhone's screen. What the window would throw away
/// again needn't come here, be read nor be drawn: it is shown sooner, and costs less. In
/// whole pairs, as its colours may be.
fn small(fits: (i32, i32)) -> Option<(u32, u32)> {
    #[cfg(feature = "trial")]
    if let Some(s) = crate::trial::size() { return s }
    let even = |v: i32| (v as u32).next_multiple_of(2);
    (fits.0 > 0 && fits.1 > 0).then(|| (even(fits.0), even(fits.1)))
}
/// Whether it had better come in another size than it does: it stands still for a moment
/// then, which a few pixels aren't worth.
fn differs(comes: Option<(u32, u32)>, wanted: Option<(u32, u32)>) -> bool {
    match (comes, wanted) { (Some(a), Some(b)) => a.0.abs_diff(b.0) * 50 > a.0.max(100), (a, b) => a != b }
}
/// How large the iPhone says the picture will be, before it is padded.
fn sized(answer: &plist::Value) -> Option<(i32, i32)> {
    match answer {
        plist::Value::Dictionary(d) => {
            let side = |k: &str| d.get(k)?.as_signed_integer().and_then(|v| i32::try_from(v).ok()).filter(|v| *v > 0);
            side("CustomWidth").zip(side("CustomHeight")).or_else(|| d.values().find_map(sized))
        }
        plist::Value::Array(a) => a.iter().find_map(sized),
        _ => None,
    }
}

pub fn part(v: f32) -> u16 { (v.clamp(0.0, 1.0) * 65535.0) as u16 }

async fn session(orders: &mut UnboundedReceiver<Order>, news: &UnboundedSender<News>, pictures: &Pictures, opened: bool, hole: Rc<Cell<Hole>>, fits: &Cell<(i32, i32)>) -> Res<()> {
    let _ = news.send(News::Status(Status::Searching));
    let mut l = link::connect(Duration::from_secs(14)).await?;
    if !l.rsd.services.contains_key(link::SCREEN) { let _ = news.send(News::Status(Status::Preparing)); }
    if link::ensure_image(&mut l, Duration::from_secs(600), || { let _ = news.send(News::Status(Status::Held)); }).await? { drop(l); l = link::connect(Duration::from_secs(30)).await?; }
    let _ = news.send(News::Status(Status::Connecting));
    let mut way = Way { net: l.net.clone(), rsd: l.rsd.clone() };
    if let Some(c) = l.rsd.properties.get("DeviceEnclosureColor").and_then(|c| c.as_string()).and_then(|c| c.parse().ok()) { let _ = news.send(News::Colour(c)); }
    let mut beside = Beside(Vec::new());
    let dead = Arc::new(Notify::new());
    let want = Arc::new(Want::new());
    let _ = want.tells.set(news.clone());

    // The real size of the screen: the picture has black padding around it.
    let (mut w, say) = (way.clone(), news.clone());
    beside.0.push(tokio::task::spawn_local(async move {
        let Ok(mut info) = w.info().await else { return };
        let Ok(shown) = info.invoke_with_plist("com.apple.coredevice.feature.getdisplayinfo", plist::Dictionary::new()).await else { return };
        let size = shown.as_dictionary().and_then(|d| d.get("displays")).and_then(|d| d.as_array()).into_iter().flatten().filter_map(|d| d.as_dictionary())
            .find(|d| d.get("primary").and_then(|p| p.as_boolean()) == Some(true)).and_then(|d| d.get("currentMode")).and_then(|m| m.as_dictionary())
            .and_then(|m| m.get("size")).and_then(|s| s.as_array()).map(|s| s.iter().filter_map(|v| v.as_real()).collect::<Vec<_>>());
        if let Some([w, h]) = size.as_deref() { let _ = say.send(News::Screen(*w as i32, *h as i32)); }
    }));
    #[cfg(feature = "trial")]
    if let Ok(words) = std::env::var("OMAPHONE_JOURNAL") {
        let mut w = way.clone();
        beside.0.push(tokio::task::spawn_local(async move { if let Err(e) = journal(&mut w, "SpringBoard", &words).await { mark!("IOS says no more: {e}") } }));
    }
    // Whether it is locked, now and each time it changes.
    let (mut w, mut old, keep) = (way.clone(), way.clone(), want.clone());
    let (lock_to, mut lock) = unbounded_channel::<bool>();
    beside.0.push(tokio::task::spawn_local(async move {
        let Ok(mut info) = w.info().await else { return };
        let mut s = Box::pin(info.invoke_streaming_with_plist("com.apple.coredevice.feature.streamstandbystate", plist::Dictionary::new()));
        let shows = async || loop {
            let v = s.next().await?.ok()?;
            if let Some(b) = v.as_dictionary().and_then(|d| d.get("lockScreenVisible")).and_then(|b| b.as_boolean()) { return Some(b) }
        };
        let asked = async || {
            let ask = async { old.to::<LockdownClient>().await.ok()?.get_value(Some("PasswordProtected"), None).await.ok()?.as_boolean() };
            timeout(Duration::from_millis(1500), ask).await.ok()?
        };
        locks(shows, asked, &keep.doubt, |locked, list| {
            mark!("LOCKED {locked}, its list {list}");
            keep.locked.store(locked, Relaxed);
            keep.list.store(list, Relaxed);
            lock_to.send(locked).is_ok()
        }).await;
    }));

    // What the encoder itself says it does, and nothing else of the iPhone's journal.
    #[cfg(feature = "trial")]
    if std::env::var_os("OMAPHONE_ENCODER").is_some() {
        for program in ["avconferenced", "dtremotedisplayd"] {
            let mut w = way.clone();
            beside.0.push(tokio::task::spawn_local(async move { if let Err(e) = journal(&mut w, program, "vcpenc,bitrate").await { mark!("IOS {program}: {e}") } }));
        }
        sleep(Duration::from_millis(900)).await;
    }
    // What those who share its radio say of it: why it leaves the network at times.
    #[cfg(feature = "trial")]
    if std::env::var_os("OMAPHONE_RADIO").is_some() {
        const RADIO: &str = "awdl,scan,p2p,nan,peer,coex,realtime,real-time,latency,thermal,throttl,duty,budget,roam,channel,suspend";
        for (program, words) in [("wifid", RADIO), ("wifip2pd", RADIO), ("WirelessRadioManagerd", RADIO), ("sharingd", "awdl,p2p"), ("rapportd", "awdl,p2p")] {
            let mut w = way.clone();
            beside.0.push(tokio::task::spawn_local(async move { if let Err(e) = journal(&mut w, program, words).await { mark!("IOS {program}: {e}") } }));
        }
        sleep(Duration::from_millis(900)).await;
    }
    // The picture first, and the sound once it is there. A service that was
    // asleep may hang up on the first call.
    let mut w = way.clone();
    let mut display = patient(async || w.to::<DisplayServiceClient<Wire>>().await).await?;
    // Each time it is asked for, the picture comes to another port.
    let (video, comes_to) = watch::channel(Arc::new(way.net.bind_udp(0).await?));
    let audio = Arc::new(way.net.bind_udp(0).await?);
    let (us, them) = (way.net.host_ip().to_string(), way.net.peer_ip().to_string());
    let call = CallInfoBlob { call_id: 0, client_version: 1, device_type: MODEL.into(), framework_version: "2205.3.1".into(), os_version: "25F71".into(), device_name: None, audio_device_uid: None };
    let (group, ssrc) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4().as_u128() as u32);
    let id = || uuid::Uuid::new_v4().to_string().to_uppercase();
    // The size it was asked for in, when that isn't the one of its screen; and whether any
    // other came to nothing.
    let who = makes(&l.rsd);
    let (size, whole) = (Cell::new(None), Cell::new(refuses("whole", &who)));
    let wanted = || if whole.get() { None } else { small(fits.get()) };
    let asks_for = |o: &ScreenVideoOptions| {
        size.set(o.size);
        want.small.store(o.size.is_some(), Relaxed);
        if let Some((w, h)) = o.size { mark!("STEP in {w}x{h}") }
        Ok::<_, IdeviceError>(build_start_video_parameters(&us, video.borrow().local_port(), &them, 50001, build_screen_video_offer_with(&id(), &call, ssrc, o)?, 140, 1, group, o.size))
    };
    let said = |a: &plist::Value| {
        #[cfg(feature = "trial")]
        crate::trial::answered(a);
        if let Some((w, h)) = sized(a).or(size.get().map(|(w, h)| (w as i32, h as i32))) { let _ = news.send(News::Sized(w, h)); }
    };
    let line = l.line.clone();
    let sent_by = line.clone();
    beside.0.push(tokio::task::spawn_local(receive(comes_to, audio.clone(), ssrc, pictures.clone(), want.clone(), news.clone(), move |since| line.stuck(since), Needed(dead.clone()))));
    // As a screen shared from afar, it gives all of its colours, and up to ten times
    // the data when things move. As one that is developed for, what all of them give.
    let mut asks = VecDeque::from([ScreenVideoOptions::default()]);
    let slowed = SLOWED.lock().unwrap().filter(|s| s.0.elapsed() < Duration::from_secs(300)).map(|s| s.1);
    let (finest, plain) = (ScreenVideoOptions { mode: NEGOTIATOR_MODE_REMOTE_DESKTOP_SCREEN, ..Default::default() }, refuses("plain", &who));
    if slowed.is_none() && !plain { asks.push_front(finest.clone()) }
    #[cfg(feature = "trial")]
    if let Some(o) = crate::trial::asked() { asks = [o, ScreenVideoOptions::default()].into() }
    let first = wanted();
    let finer = asks[0].mode == NEGOTIATOR_MODE_REMOTE_DESKTOP_SCREEN;
    if first.is_some() { asks.push_front(ScreenVideoOptions { size: first, ..asks[0].clone() }) }
    let useless = ask(asks, &want, async |what: Ask<&ScreenVideoOptions>| {
        match what {
            Ask::For(o) => {
                mark!("STEP asked, mode {}", o.mode);
                want.silent.store(o.mode == NEGOTIATOR_MODE_REMOTE_DESKTOP_SCREEN, Relaxed);
                let answer = display.start_media_stream(asks_for(o)?).await.inspect_err(|e| eprintln!("omaphone: no picture, asked in mode {}{}: {}", o.mode, if o.size.is_some() { ", in the window's size" } else { "" }, brief(e)))?;
                mark!("STEP answered");
                said(&answer);
            }
            Ask::Another { stops } => {
                if stops { let _ = timeout(Duration::from_secs(1), display.stop_media_stream()).await; }
                display = patient(async || way.clone().to::<DisplayServiceClient<Wire>>().await).await?;
                video.send_replace(Arc::new(way.net.bind_udp(0).await?));
            }
        }
        Ok(())
    }).await?;
    // The same way but for its size: that was what it didn't give.
    whole.set(whole.get() || size.get() != first);
    if useless { let _ = link::keep(if want.silent.load(Relaxed) == finer { "whole" } else { "plain" }, who.as_bytes()); }
    mark!("STEP picture");

    // Asked for, a copy of the sound comes here: the iPhone plays it too, unless its
    // notification service has it keep quiet (whose.rs). A test must not
    // take it away from whoever is listening.
    if std::env::var_os("OMAPHONE_SILENT").is_none() {
        let (mut w, sock, say, keep) = (way.clone(), audio.clone(), news.clone(), want.clone());
        let (us, them, call) = (us.clone(), them.clone(), call.clone());
        beside.0.push(tokio::task::spawn_local(async move {
            let mut tries = 0;
            let mut mode = NEGOTIATOR_MODE_COREDEVICE_AUDIO;
            #[cfg(feature = "trial")]
            if let Some(m) = crate::trial::sound() { mode = m }
            loop {
                let asked = async {
                    let mut display = w.to::<DisplayServiceClient<Wire>>().await?;
                    display.start_media_stream(build_start_audio_parameters(&us, sock.local_port(), &them, 50000, build_screen_audio_offer_with(&id(), &call, mode)?, 140, group)).await?;
                    Ok::<_, IdeviceError>(display)
                }.await;
                match asked {
                    Ok(_display) => {
                        mark!("STEP sound, mode {mode}");
                        if !hears(&sock, &say, &keep).await { return }
                        eprintln!("omaphone: the sound stopped with the picture before, and is asked for again");
                        tries = 0;
                    }
                    Err(e) => {
                        eprintln!("omaphone: no sound, asked in mode {mode}: {}", brief(e));
                        mode = NEGOTIATOR_MODE_COREDEVICE_AUDIO;
                        tries += 1;
                        if tries > 3 { return }
                        sleep(Duration::from_secs(1)).await;
                    }
                }
            }
        }));
    }

    let (mut a, mut b) = (way.clone(), way.clone());
    let (finger, keys) = tokio::try_join!(patient(async || a.to::<UniversalHidServiceClient<Wire>>().await), patient(async || b.to::<IndigoHidClient<Wire>>().await))?;
    let hands = Hands { finger: Arc::new(tokio::sync::Mutex::new(finger)), keys: Arc::new(tokio::sync::Mutex::new(keys)), down: Default::default() };
    mark!("STEP touch");

    // Fingers never wait for what takes time: typing, the buttons, and all the
    // rest have a queue each.
    let (typing, theirs) = unbounded_channel();
    let (clip, copied) = unbounded_channel();
    let pastes = clip.clone();
    beside.0.push(tokio::task::spawn_local(clip::run(copied, way.clone(), news.clone())));
    let typist = Typist::new(Desk { hands: hands.clone(), line: sent_by, want: want.clone() }, hole.clone());
    let (h, w, say, needed) = (hands.clone(), want.clone(), news.clone(), Needed(dead.clone()));
    beside.0.push(tokio::task::spawn_local(async move {
        let _needed = needed;
        write(theirs, typist, pastes, say, async |s: crate::phone::Secret| opens(&w, async || h.passcode(s.digits(), &w).await, async || h.clear(s.digits().len(), &w).await, async || h.wake(&w, || {}).await).await).await;
    }));
    let (deeds, done) = unbounded_channel();
    beside.0.push(tokio::task::spawn_local(act(done, way.clone(), hands.clone(), want.clone(), clip.clone(), news.clone(), Needed(dead.clone()))));
    let (calls, called) = unbounded_channel();
    beside.0.push(tokio::task::spawn_local(act(called, way.clone(), hands.clone(), want.clone(), clip, news.clone(), Needed(dead.clone()))));

    // Files go beside all that, one drop after the other.
    let (parcels, mut dropped) = unbounded_channel();
    let (mut end, say) = (Shelf { way: way.clone(), calls: calls.clone(), want: want.clone(), folder: files::Folder::default() }, news.clone());
    beside.0.push(tokio::task::spawn_local(async move {
        while let Some(all) = dropped.recv().await { end.want.enough.store(false, Relaxed); files::send(all, &mut end, |p| { let _ = say.send(News::Parcel(p)); }).await }
    }));

    // A locked iPhone is woken and brought to its passcode, and locked again
    // when the mirror closes.
    let mut locked = timeout(Duration::from_secs(2), lock.recv()).await.ok().flatten().unwrap_or(false);
    let mut was_locked = locked || opened;

    // What was wished before it was there. Its light goes down as soon as it
    // is on: it may lie beside somebody who sleeps.
    let mut early = Vec::new();
    while let Ok(o) = orders.try_recv() { match o { Order::Watched(w) => want.watched.store(w, Relaxed), Order::Call(c) => want.calls(c), o => early.push(o) } }
    // Closed before it was there: an iPhone that has nothing to get back isn't
    // touched.
    if early.iter().any(|o| matches!(o, Order::Quit)) && (locked || !opened && !dimmed()) { let _ = display.stop_media_stream().await; return Ok(()) }
    let (lights, mut early): (Vec<_>, Vec<_>) = early.into_iter().partition(|o| matches!(o, Order::Light(_)));
    let dim = lights.into_iter().next_back();
    early.reverse();
    #[cfg(feature = "trial")]
    if let Ok(script) = std::env::var("WAKE") {
        // Ways to the passcode, tried without ever typing it.
        let mut dim = dim;
        for word in script.split(',') {
            mark!("STEP {word}");
            match word {
                "home" => hands.press(0x40).await?,
                "lock" => hands.press(0x30).await?,
                "swipe" => hands.finger.lock().await.drag(32768, 64500, 32768, 22000, 20, 9).await?,
                "flick" => hands.finger.lock().await.drag(32768, 64500, 32768, 22000, 10, 8).await?,
                "space" => { hands.key(0x2C, true).await?; sleep(Duration::from_millis(30)).await; hands.key(0x2C, false).await? }
                "light" => mark!("LIGHT {:?}", light(&mut way).await),
                ms => sleep(Duration::from_millis(ms.parse().unwrap_or(500))).await,
            }
            if let Some(o) = dim.take() { let _ = deeds.send(Deed::Do(o)); }
        }
        let (over, wait) = oneshot::channel();
        let _ = deeds.send(Deed::GiveBack(ready(Some(false)), over));
        let _ = wait.await;
        // Told once it is so, and it wouldn't be the first press that gets lost.
        for _ in 0..3 {
            while let Ok(Some(l)) = timeout(Duration::from_millis(1200), lock.recv()).await { locked = l; if l { break } }
            mark!("STEP over, locked {locked}");
            if locked { break }
            hands.press(0x30).await?;
        }
        let _ = display.stop_media_stream().await;
        std::process::exit(!locked as i32);
    }
    // Somebody calls, or talks there: it is shown as it is, and left alone.
    let busy = locked && on_the_phone(want.call(), locked, false, async || prompt::calling(&mut way, &hands).await).await;
    if locked && !busy && want.call() != Call::None { want.calls(Call::None); let _ = news.send(News::Call(Call::None)); }
    if locked && !busy {
        let _ = news.send(News::Status(Status::Waking));
        let mut woken = std::pin::pin!(hands.wake(&want, || if let Some(o) = dim { let _ = deeds.send(Deed::Do(o)); }));
        loop {
            tokio::select! {
                r = &mut woken => break r?,
                // A call that comes, or the end, cuts it short.
                Some(o) = orders.recv() => match o {
                    Order::Call(c) => want.calls(c),
                    o => { if matches!(o, Order::Quit) { want.leaving.store(true, Relaxed) } early.insert(0, o) }
                },
            }
        }
        while let Ok(l) = lock.try_recv() { locked = l }
    // Its slider is there in a moment: the window waits for that from the start.
    } else if let Some(o) = dim { if !locked { want.lights(17) } let _ = deeds.send(Deed::Do(o)); }
    let _ = news.send(News::Locked(locked));
    let _ = news.send(News::Status(Status::Ready));
    mark!("STEP ready");

    // An app held sideways is drawn lying down in the same upright picture. The
    // iPhone only tells which way when asked, so it is asked after the picture
    // moved, and never while it is still.
    let (mut w, say, keep) = (way.clone(), news.clone(), want.clone());
    beside.0.push(tokio::task::spawn_local(async move {
        let Ok(mut board) = w.to::<SpringBoardServicesClient>().await else { return };
        let mut last = 0;
        loop {
            sleep(Duration::from_millis(400)).await;
            if !keep.moved.swap(false, Relaxed) { continue }
            let Ok(o) = board.get_interface_orientation().await else { return };
            let o = match o { InterfaceOrientation::Portrait => 0, InterfaceOrientation::PortraitUpsideDown => 2, InterfaceOrientation::LandscapeRight => 3, InterfaceOrientation::LandscapeLeft => 1, _ => continue };
            if o != last { last = o; keep.lies.store(o, Relaxed); let _ = say.send(News::Turned(o)); }
        }
    }));

    // Where iOS asks for the passcode in an app, it can be typed from here too.
    let (answers, answered) = unbounded_channel();
    let (comes, came) = unbounded_channel();
    let w = way.clone();
    beside.0.push(tokio::task::spawn_local(async move { if let Err(e) = prompt::listen(w, comes).await { eprintln!("omaphone: iOS doesn't tell when it asks for the passcode: {e}") } }));
    let (mut w, h, say, keep) = (way.clone(), hands.clone(), news.clone(), want.clone());
    beside.0.push(tokio::task::spawn_local(async move { prompt::watch(async || prompt::Phone::new(&mut w, &h, prompt::is_its).await, say, answered, came, |on| keep.taken.store(on, Relaxed), || keep.used.swap(false, Relaxed)).await }));

    let mut next = None::<Order>;
    // Nothing tells the end of a call that was answered. Over the lock screen,
    // it can be seen.
    let mut look = tokio::time::Instant::now() + CALLS;
    let (mut finger, mut pair, mut edge, mut gate) = (Finger::default(), None::<[f32; 4]>, None::<(Side, f32, f32)>, Gate::default());
    // When the last order came, which picture is asked for from now on, and what waits for
    // something that was typed before.
    let (mut busy, mut turns, mut behind) = (When::now(), Turns::new(slowed.filter(|_| !plain)), Behind::default());
    let result: Res<()> = loop {
        let until = behind.0.filter(|_| want.typing.load(Relaxed) && !want.still.load(Relaxed));
        let order = tokio::select! {
            biased;
            _ = want.written.notified(), if until.is_some() => continue,
            o = async { match next.take().or_else(|| early.pop()) { Some(o) => Some(o), None => orders.recv().await } }, if until.is_none_or(|u| u <= When::now()) => o,
            _ = sleep_until(until.unwrap_or(busy)), if until.is_some() => continue,
            l = lock.recv() => match l {
                // iOS brings its light back with what covers the screen.
                Some(l) => { was_locked |= l; let _ = deeds.send(Deed::Look); if l != locked { locked = l; let _ = news.send(News::Locked(l)); } continue }
                None => break Err("closed".into()),
            },
            _ = dead.notified() => break Err(if want.lost.load(Relaxed) { "lost" } else { "closed" }.into()),
            _ = want.slow.notified(), if !turns.slow => { mark!("STEP too slow"); turns.slow = true; continue }
            // It is asked for in another way when nobody does anything, but looks: it stands
            // still for a quarter of a second.
            _ = sleep_until(turns.next(busy, differs(size.get(), wanted())).unwrap_or(busy)), if turns.next(busy, differs(size.get(), wanted())).is_some() && !locked && want.watched.load(Relaxed) && behind.0.is_none() && finger.at.is_none() && pair.is_none() && edge.is_none() => {
                let (was, slows) = (want.silent.load(Relaxed), turns.slow);
                let Some(fine) = turns.due(&want, differs(size.get(), wanted())) else { continue };
                // The touch services belong to a picture. All wait for the new ones, and
                // what is held down on the old ones is let go there first.
                let (mut touch, mut keys) = (hands.finger.lock().await, hands.keys.lock().await);
                if want.taken.load(Relaxed) || want.leaving.load(Relaxed) || hands.down.load(Relaxed) > 0 { busy = When::now(); continue }
                let hold = async || { let (mut a, mut b) = (way.clone(), way.clone()); tokio::try_join!(patient(async || a.to::<UniversalHidServiceClient<Wire>>().await), patient(async || b.to::<IndigoHidClient<Wire>>().await)) };
                let mut anew = async |finest: Option<&ScreenVideoOptions>| {
                    want.silent.store(finest.is_some(), Relaxed);
                    let mut why = String::from("none in time");
                    // All of it takes less than four seconds: left without reports for longer,
                    // it would be deaf.
                    let came = timeout(Duration::from_secs(if fine { 2 } else { 4 }), async {
                        loop {
                            want.fits.store(false, Relaxed);
                            for told in [&want.first, &want.slow] { let _ = timeout(Duration::ZERO, told.notified()).await; }
                            let one = async {
                                display = patient(async || way.clone().to::<DisplayServiceClient<Wire>>().await).await?;
                                video.send_replace(Arc::new(way.net.bind_udp(0).await?));
                                said(&display.start_media_stream(asks_for(&ScreenVideoOptions { size: wanted(), ..finest.cloned().unwrap_or_default() })?).await?);
                                while !want.fits.load(Relaxed) { want.first.notified().await }
                                (*touch, *keys) = hold().await?;
                                Ok::<_, IdeviceError>(())
                            }.await;
                            let Err(e) = one else { return true };
                            why = brief(e);
                            whole.set(size.get().is_some());
                            // Without the usual one, all would have to begin again.
                            if finest.is_some() { return false }
                            sleep(Duration::from_millis(500)).await;
                        }
                    }).await.unwrap_or_else(|_| { whole.set(size.get().is_some()); false });
                    mark!("STEP {} {came}", if finest.is_some() { "finer" } else { "lighter" });
                    if !came { eprintln!("omaphone: no other picture: {why}") }
                    came
                };
                let came = if fine && anew(Some(&finest)).await { Some(true) } else if anew(None).await { Some(false) } else { None };
                // The same one in another size changes nothing of when the finest comes back.
                if slows || came != Some(was) {
                    if let Some(finest) = came { turns.came(finest) }
                    *SLOWED.lock().unwrap() = (came != Some(true)).then(|| (When::now(), turns.wait));
                }
                if let Some(finest) = came {
                    want.another.notify_one();
                    // What a hand did meanwhile was meant for a picture that stood still, and
                    // would come late.
                    let mut waits = Vec::new();
                    while let Ok(o) = orders.try_recv() { if gate.lets(&o, true, true, true) { waits.push(o) } }
                    waits.reverse();
                    waits.append(&mut early);
                    early = waits;
                    eprintln!("omaphone: {}", if finest && !was { "the finest picture again" } else if fine && !finest { "it stays with the usual picture" } else if slows { "the usual picture for now: the network is too slow for the finest" } else { "the same picture, in the window's new size" });
                    continue;
                }
                // All of it begins again then. Unless it is being closed: the iPhone gets
                // its light and its lock back.
                let mut closes = false;
                while let Ok(o) = orders.try_recv() { closes |= matches!(o, Order::Quit); if typed(&o) { hole.set(Hole::open()) } }
                if !closes { want.lost.store(true, Relaxed); break Err("lost".into()) }
                if let Ok(Ok(h)) = timeout(Duration::from_secs(1), hold()).await { (*touch, *keys) = h }
                break Ok(());
            }
            _ = sleep_until(look), if locked && want.call() == Call::Taken => {
                look = tokio::time::Instant::now() + CALLS;
                let (mut w, h, say) = (way.clone(), hands.clone(), news.clone());
                tokio::task::spawn_local(async move {
                    for pause in [0, 1] { sleep(Duration::from_secs(pause)).await; if prompt::calling(&mut w, &h).await != Some(false) { return } }
                    let _ = say.send(News::Call(Call::None));
                });
                continue;
            }
        };
        let Some(mut order) = order else { break Ok(()) };
        // None of this touches its screen.
        if let Order::Send(all) = order { let _ = parcels.send(all); continue }
        if matches!(order, Order::Enough) { want.enough.store(true, Relaxed); continue }
        // Somebody pulls at the window: its last size counts.
        if matches!(order, Order::Fits(..)) { busy = When::now(); continue }
        let free = finger.at.is_none() && pair.is_none() && edge.is_none();
        let turn = behind.turn(leads(&order, free && !gate.missed), want.typing.load(Relaxed) && !want.still.load(Relaxed));
        if turn == Turn::Waits { next = Some(order); continue }
        // What is done on a picture that stands still isn't done at all, and doesn't put off
        // that another one is asked for.
        if !want.still.load(Relaxed) { (busy, turns.looked) = (When::now(), false) }
        // Only the latest position of a moving finger matters, so a slow network
        // never makes the picture trail behind the pointer. Where it lands is
        // always told: the iPhone knows its edge gestures by it.
        while matches!((&order, finger.at, &pair, &edge), (Order::Touch(..), Some(_), ..) | (Order::Two(_), _, Some(_), _) | (Order::Edge(..), _, _, Some(_))) {
            match orders.try_recv() { Ok(o) if std::mem::discriminant(&o) == std::mem::discriminant(&order) => order = o, Ok(o) => { next = Some(o); break } Err(_) => break }
        }
        // On iOS's own keyboard, where a finger was tells what it typed.
        if crate::trace::on() && !matches!(order, Order::Key(..) | Order::Chord(..) | Order::Passcode(_) | Order::Answer(_) | Order::Paste(_) | Order::Copied(_)) { if touches(&order) && !cfg!(feature = "trial") { mark!("ORDER on the glass") } else { mark!("ORDER {order:?}") } }
        if !gate.lets(&order, free, want.taken.load(Relaxed) || turn == Turn::Never, want.still.load(Relaxed)) {
            mark!("STEP held back");
            if turn == Turn::Never { let _ = news.send(News::Say(T("What you typed is still on its way. Try again in a moment."))); }
            continue;
        }
        // What is still to be typed was meant for where it is until now.
        if leads(&order, false) { want.visit.fetch_add(1, Relaxed); *want.tapped.lock().unwrap() = Some(When::now()); }
        let place = Place { locked, visit: want.visit.load(Relaxed) };
        if typed(&order) { want.typing.store(true, Relaxed) }
        if matches!(order, Order::Touch(..) | Order::Key(..) | Order::Chord(..) | Order::Paste(_)) { want.used.store(true, Relaxed) }
        if let Order::Lift(x, y) = order && finger.taps((x, y)) { *want.tapped.lock().unwrap() = Some(When::now()) }
        let sent: Done = match order {
            Order::Touch(x, y) => hands.touch(&finger.touch((x, y))).await,
            Order::Lift(x, y) => hands.touch(&finger.lift((x, y))).await,
            Order::Relay([a, b, c, d]) => hands.touch(&finger.relay((a, b), (c, d))).await,
            Order::Two(p) => { pair = Some(p); hands.finger.lock().await.send_multitouch(&two(true, p), None).await }
            Order::TwoLift(p) => { pair = None; hands.finger.lock().await.send_multitouch(&two(false, p), None).await }
            Order::Edge(s, x, y) => { let first = edge.replace((s, x, y)).is_none(); hands.edge(s, x, y, if first { DigitizerEventType::Start } else { DigitizerEventType::Position }).await }
            Order::EdgeLift(s, x, y) => { edge = None; hands.edge(s, x, y, DigitizerEventType::End).await }
            Order::Call(c) => { want.calls(c); Ok(()) }
            Order::Watched(w) => {
                if want.watched.swap(w, Relaxed) != w { if w { want.whole.store(true, Relaxed) } else { want.stood.store(want.still.load(Relaxed), Relaxed) } }
                want.stirred.notify_one();
                Ok(())
            }
            // The passcode is only for a lock screen, and the rest never is.
            Order::Key(..) | Order::Chord(..) | Order::Paste(_) | Order::Follow(_) => { let _ = typing.send((order, place)); Ok(()) }
            Order::Passcode(_) => { if locked { let _ = typing.send((order, place)); } Ok(()) }
            #[cfg(feature = "trial")]
            Order::Answer(_) if std::env::var_os("OMAPHONE_ASKS").is_some() => { let _ = answers.send(crate::phone::Secret::new(b"123456".to_vec()).unwrap()); Ok(()) }
            Order::Answer(s) => { if !locked { let _ = answers.send(s); } Ok(()) }
            Order::Pull | Order::Copied(_) => { if !locked { let _ = typing.send((order, place)); } Ok(()) }
            Order::Wake => { if locked { let _ = deeds.send(Deed::Do(order)); } Ok(()) }
            Order::Turn(_) | Order::Open(_) => { if !locked { let _ = calls.send(Deed::Do(order)); } Ok(()) }
            Order::Photos(_, said) if locked => { let _ = said.send(Sent::Locked); Ok(()) }
            Order::Photos(..) => { let _ = calls.send(Deed::Do(order)); Ok(()) }
            Order::Press(_) | Order::Light(_) => { let _ = deeds.send(Deed::Do(order)); Ok(()) }
            Order::Quit => break Ok(()),
            _ => Ok(()),
        };
        if sent.is_err() { break Err("closed".into()) }
        // The rest of it has come meanwhile, and a tap that is over at once is none.
        if turn == Turn::Late { sleep(Duration::from_millis(40)).await }
    };

    // Either the iPhone ended the mirror, or it is out of reach: only then is it
    // worth looking for it again.
    if want.lost.load(Relaxed) || result.is_err() && light(&mut way).await.is_none() { return Err("lost".into()) }
    // Never leave a finger on the glass, nor an unlocked iPhone that was found
    // locked.
    let _ = timeout(Duration::from_secs(6), async {
        if let Some(p) = finger.at { let _ = hands.touch(&finger.lift(p)).await; }
        if let Some((s, x, y)) = edge { let _ = hands.edge(s, x, y, DigitizerEventType::End).await; }
        if let Some(p) = pair { let _ = hands.finger.lock().await.send_multitouch(&two(false, p), None).await; }
        want.leaving.store(true, Relaxed);
        // Its light at once, and its lock when all the rest is known and done.
        let ((shut, decided), (over, gives)) = (oneshot::channel(), oneshot::channel());
        let _ = deeds.send(Deed::GiveBack(decided, over));
        // Its side button would hang up. It locks itself some time after a call.
        let busy = was_locked && on_the_phone(want.call(), locked, true, async || prompt::calling(&mut way, &hands).await).await;
        let shuts = was_locked && !busy;
        #[cfg(feature = "trial")]
        let shuts = shuts && std::env::var_os("OMAPHONE_LEAVES_OPEN").is_none();
        // An app that is slow to open doesn't keep it from that.
        let (over, wait) = oneshot::channel();
        let _ = calls.send(Deed::GiveBack(ready(None), over));
        let _ = timeout(Duration::from_secs(2), wait).await;
        let _ = shut.send(shuts.then_some(!locked));
        let _ = timeout(Duration::from_secs(5), gives).await;
        // Buttons get no answer, but the lock screen tells. An iPhone that was
        // found locked isn't left open: another hand presses again.
        if shuts && !locked {
            let shut = async { while lock.recv().await.is_some_and(|l| !l) {} };
            let done = timeout(Duration::from_millis(1500), shut).await.is_ok();
            mark!("STEP locked {done}");
            if !done && let Ok(keys) = way.to::<IndigoHidClient<Wire>>().await { let _ = Hands { keys: Arc::new(tokio::sync::Mutex::new(keys)), ..hands.clone() }.press(0x30).await; }
        }
        let _ = display.stop_media_stream().await;
    }).await;
    result
}

/// Whether it is locked, and whether its list of notifications shows. For iOS that
/// one is its lock screen, which is all it tells: once it was open, what tells them
/// apart has to be asked, and again as long as the list is there, since it can be
/// locked like that.
async fn locks(mut shows: impl AsyncFnMut() -> Option<bool>, mut asked: impl AsyncFnMut() -> Option<bool>, doubt: &Notify, mut say: impl FnMut(bool, bool) -> bool) {
    let (mut shown, mut was, mut pause) = (false, None, 200);
    loop {
        let mut sure = !matches!(was, Some((false, _)));
        tokio::select! {
            s = shows() => { let Some(s) = s else { return }; (shown, pause) = (s, 200) }
            _ = sleep(Duration::from_millis(pause)), if was == Some((false, true)) => pause = (pause * 2).min(1600),
            _ = doubt.notified() => sure = false,
        }
        let locked = shown && (sure || asked().await != Some(false));
        let now = (locked, shown && !locked);
        if was != Some(now) { was = Some(now); if !say(now.0, now.1) { return } }
    }
}

/// How long iOS's own slider of the light is at the top of the screen after a step.
const SLIDER: Duration = Duration::from_millis(1600);
/// Shows the iPhone's list of its notifications, which tells that it is there a
/// fifth of a second later. When it doesn't, there may be a banner in its way.
async fn list(hands: &Hands, want: &Want) -> Done {
    want.top_is_free().await;
    for again in 0..3 {
        want.taken.store(true, Relaxed);
        let pulled = focus::list(hands, want.lies.load(Relaxed)).await;
        want.taken.store(false, Relaxed);
        pulled?;
        for _ in 0..20 { if want.list.load(Relaxed) { return Ok(()) } sleep(Duration::from_millis(20)).await }
        if again == 0 { sleep(Duration::from_secs(1)).await }
    }
    mark!("STEP no list");
    Ok(())
}

/// How often it is looked whether a call is over.
const CALLS: Duration = Duration::from_secs(4);
/// Whether somebody is on the phone, or may well be. The passcode would go astray
/// then, and the side button, which locks the iPhone at the end, would hang up.
async fn on_the_phone(call: Call, locked: bool, leaving: bool, seen: impl AsyncFnOnce() -> Option<bool>) -> bool {
    match call {
        Call::Rings => true,
        // Behind another app, a call can't be seen.
        Call::Taken if leaving => !locked || seen().await != Some(false),
        Call::Taken => seen().await == Some(true),
        // Nobody tells of a call that is made there.
        Call::None => leaving && seen().await == Some(true),
    }
}

/// The iPhone's services take a moment to be ready.
async fn patient<T>(mut open: impl AsyncFnMut() -> Result<T, IdeviceError>) -> Result<T, IdeviceError> {
    let end = Instant::now() + Duration::from_secs(3);
    loop { match open().await { Err(_) if Instant::now() < end => sleep(Duration::from_millis(60)).await, r => return r } }
}

/// What the stream and the rest tell each other. While the glass is `taken`,
/// nobody else puts a finger on it; `used` tells that somebody did, or typed. Until
/// `slider`, something of iOS's own is at the top of the screen. Once
/// it is `leaving`, nothing new is begun. The `first` picture tells whether what
/// comes `fits`: whether it can be shown. A `silent` one sends nothing when nothing
/// moves, and may get too much for the network: too `slow`. A `small` one comes in the
/// window's size. It is `calm` while nothing
/// moves, and the last large or whole picture came at that `speed`, in kbit/s. When `another`
/// takes its place, the sound may have gone with it. While the one on show stands `still`,
/// nothing may touch what lies behind it; `stood` tells whether it did when it was last
/// `watched`. Once there is `enough`, no more of the files is sent. In `doubt`, the iPhone is asked whether it is still locked. There is `typing`
/// until all that was typed is `written`, and each `visit` leads what comes next elsewhere.
struct Want { tells: std::sync::OnceLock<UnboundedSender<News>>, enough: AtomicBool, fits: AtomicBool, still: AtomicBool, stood: AtomicBool, typing: AtomicBool, visit: AtomicU32, written: Notify, silent: AtomicBool, small: AtomicBool, calm: AtomicBool, speed: AtomicU32, lost: AtomicBool, watched: AtomicBool, whole: AtomicBool, moved: AtomicBool, taken: AtomicBool, used: AtomicBool, locked: AtomicBool, list: AtomicBool, leaving: AtomicBool, lies: AtomicU8, weighs: Mutex<Weights>, call: Mutex<Call>, heard: Mutex<(u32, u32, u16)>, stirred: Notify, first: Notify, slow: Notify, another: Notify, doubt: Notify, slider: Mutex<When>, tapped: Mutex<Option<When>> }
impl Want {
    fn new() -> Self { Want { tells: Default::default(), enough: false.into(), fits: false.into(), still: false.into(), stood: false.into(), typing: false.into(), visit: 0.into(), written: Notify::new(), silent: false.into(), small: false.into(), calm: false.into(), speed: 0.into(), lost: false.into(), watched: true.into(), whole: false.into(), moved: false.into(), taken: false.into(), used: false.into(), locked: false.into(), list: false.into(), leaving: false.into(), lies: 0.into(), weighs: Default::default(), call: Mutex::new(Call::None), heard: Mutex::new((0, 0, 0)), stirred: Notify::new(), first: Notify::new(), slow: Notify::new(), another: Notify::new(), doubt: Notify::new(), slider: When::now().into(), tapped: None.into() } }
    fn call(&self) -> Call { *self.call.lock().unwrap() }
    /// It waits for its passcode, and nobody is on the phone nor closes the mirror.
    fn waits(&self) -> bool { self.locked.load(Relaxed) && !self.leaving.load(Relaxed) && self.call() == Call::None }
    /// From how many bytes on all of its screen moves. In all of its colours a picture weighs
    /// three times as much; in the window's size, about half as much.
    fn large(&self) -> usize { if self.silent.load(Relaxed) { self.heavy() } else { self.heavy() / 3 } }
    /// From how many on it tells how fast the network is.
    fn heavy(&self) -> usize { if self.small.load(Relaxed) { LARGE / 2 } else { LARGE } }
    /// What its pictures tell, as soon as they do, and as long as it waits.
    async fn sees<T>(&self, long: Duration, mut what: impl FnMut(&Weights, usize) -> Option<T>) -> Option<T> {
        let end = When::now() + long;
        while self.waits() && When::now() < end {
            if let Some(t) = what(&self.weighs.lock().unwrap(), self.large()) { return Some(t) }
            sleep(Duration::from_millis(8)).await;
        }
        None
    }
    fn calls(&self, c: Call) { *self.call.lock().unwrap() = c }
    fn slider(&self) -> When { *self.slider.lock().unwrap() }
    /// So many steps of the light begin.
    fn lights(&self, steps: u64) { let until = When::now() + Duration::from_millis(24 * steps) + SLIDER; *self.slider.lock().unwrap() = until; self.covers(until) }
    /// The window keeps its slider out of sight until then.
    fn covers(&self, until: When) { if let Some(t) = self.tells.get() { let _ = t.send(News::Top(until.into_std())); } }
    /// iOS lets nothing be pulled down from there before.
    async fn top_is_free(&self) { loop { let until = self.slider(); if until <= When::now() { return } sleep_until(until).await } }
}

fn app_packet(ssrc: u32, body: &[u32]) -> Vec<u8> {
    let mut o = vec![0x80, 204];
    o.extend(((body.len() + 1) as u16).to_be_bytes());
    o.extend(ssrc.to_be_bytes());
    body.iter().for_each(|w| o.extend(w.to_be_bytes()));
    o
}

/// Of so many packets the iPhone is told at the most, and then of so few again. Once it is
/// told of some 21 000, it takes the network for choked, and makes its picture as poor as
/// it can until the count is back to nothing, at 65 536: minutes later, when all is well.
/// Never of hardly any, once there were more: that would look as if the rest were lost.
const MANY: u32 = 16_000;
const FEW: u32 = 2_000;
/// What is told of the pictures that came: the last whole one, how many packets it
/// had, and how many came until then.
#[derive(Default)]
struct Count { inside: u32, number: Option<u16>, rounds: u32, sum: u32, whole: Option<(u32, u32, u32)> }
impl Count {
    /// One more packet.
    fn add(&mut self, number: u16, stamp: u32, last: bool) {
        let was = self.number.replace(number);
        if was.is_some_and(|w| number < w && w - number > 0x8000) { self.rounds += 1 }
        self.inside += 1;
        if last {
            let size = std::mem::take(&mut self.inside);
            self.sum = self.sum.wrapping_add(size);
            self.whole = Some((stamp, size, self.sum));
        }
    }
    /// The frequent one, with how much may be sent, in kbit/s.
    fn report(&self, room: u32) -> Option<[u32; 6]> {
        let (stamp, size, sum) = self.whole?;
        let told = if sum < MANY { sum } else { FEW + (sum - FEW) % (MANY - FEW) };
        #[cfg(feature = "trial")]
        let told = crate::trial::counted(sum, self.number.unwrap_or(0).wrapping_sub(self.inside as u16)).unwrap_or(told);
        #[cfg(feature = "trial")]
        mark!("TOLD {sum} {told}");
        Some([u32::from_be_bytes(*b"RCTL"), 0x85000004, ((stamp >> 8) & 0xffff) << 16, size, ((stamp / 24) & 0xffff) << 16, told << 16 | room.min(0xffff)])
    }
    /// The highest number so far, for the one of every second.
    fn highest(&self) -> u32 { self.rounds << 16 | self.number.unwrap_or(0) as u32 }
}

/// How much later than the best ones a picture comes too late, in microseconds.
const LATE: i64 = 120_000;
/// From how many bytes on a whole picture tells how fast the network is, and how many
/// kbit/s that should be: the finest ones take up to half as many.
const LARGE: usize = 30_000;
const FAST: u32 = 45_000;
fn speed(size: usize, through: Duration) -> u32 { (size as u128 * 8000 / through.as_micros().max(1)).min(u32::MAX as u128) as u32 }
/// Tells when the network got too slow for what comes: a dozen large pictures within
/// two seconds crawled, and waited for each other. Or, however fast it seems, a whole
/// second of them came too late within twenty. A single hold-up doesn't count, however
/// long, nor does a page now and then: it is worth the wait.
/// As it was measured, the iPhone's own link gets there after about a minute of
/// moving pictures: from then on what is finer only stutters.
#[derive(Default)]
struct Late { last: Option<(u32, When)>, lag: i64, best: i64, those: VecDeque<When>, large: VecDeque<(i64, i64, When)>, trails: Option<When> }
/// This much later than the best ones, in microseconds, what is on show isn't what is there.
const TRAILS: i64 = 1_000_000;
impl Late {
    /// Whether they trail that far behind now. Never for long: a clock that jumped would
    /// look the same.
    fn trails(&mut self) -> bool {
        if self.lag - self.best <= TRAILS || self.last.is_none_or(|l| l.1.elapsed() > Duration::from_millis(500)) { self.trails = None; return false }
        if self.trails.get_or_insert_with(When::now).elapsed() > Duration::from_secs(10) { self.best = self.lag }
        true
    }
    /// One more picture: its stamp, when all of it was there, its size, and how long it
    /// took from its first packet on.
    fn add(&mut self, stamp: u32, now: When, size: usize, through: Duration, heavy: usize) -> bool {
        let (was, then) = self.last.replace((stamp, now)).unwrap_or((stamp, now));
        // Its clock goes round in a day.
        if now - then > Duration::from_secs(3600) { *self = Late { last: self.last, ..Default::default() }; return false }
        let gone = (now - then).as_micros() as i64;
        self.lag += gone - stamp.wrapping_sub(was) as i32 as i64 * 125 / 3;
        // The two clocks drift apart.
        self.best = self.lag.min(self.best + gone / 2000);
        let late = self.lag - self.best;
        if size >= heavy {
            self.large.push_back((speed(size, through) as i64, late, now));
            if self.large.len() > 12 { self.large.pop_front(); }
            let middle = |of: fn(&(i64, i64, When)) -> i64| { let mut all: Vec<i64> = self.large.iter().map(of).collect(); all.sort_unstable(); all[6] };
            if self.large.len() == 12 && now - self.large[0].2 < Duration::from_secs(2) && middle(|l| l.0) < FAST as i64 && middle(|l| l.1) > LATE / 3 { return true }
        }
        if late <= LATE { return false }
        self.those.push_back(now);
        while now - self.those[0] > Duration::from_secs(20) { self.those.pop_front(); }
        self.those.len() >= 60 && now - self.those[0] > Duration::from_secs(3)
    }
}

/// What each picture weighed, and when it was there: all that a locked iPhone tells of
/// what happens on its screen. Not the whole ones, which weigh what they show.
#[derive(Default)]
struct Weights(VecDeque<(When, usize)>);
impl Weights {
    fn add(&mut self, now: When, size: usize) { self.0.push_back((now, size)); if self.0.len() > 256 { self.0.pop_front(); } }
    /// When all of its screen last began to move at once, after that moment: a picture is
    /// suddenly much larger than those before it. The lock screen leaves, or it opens.
    fn leapt(&self, since: When, large: usize) -> Option<When> {
        (3..self.0.len()).rev().take_while(|i| self.0[*i].0 > since).find(|i| {
            let (size, before) = (self.0[*i].1, (i - 3..*i).map(|b| self.0[b].1).min().unwrap());
            size >= large && size * 10 >= before * 17
        }).map(|i| self.0[i].0)
    }
    /// Whether something small shows since then, where nothing moved: a digit is a dot,
    /// a sixth of a second later. A single picture tells nothing.
    fn dots(&self, since: When, large: usize) -> bool {
        let from = since + Duration::from_millis(60);
        let mut still: Vec<usize> = self.0.iter().filter(|p| p.0 < from && p.0 + Duration::from_millis(250) > from).map(|p| p.1).collect();
        still.sort_unstable();
        let still = still.get(still.len() / 2).map_or(0, |s| *s);
        self.0.iter().filter(|p| p.0 >= from && p.1 > still + still / 4 + 300 && p.1 < large).nth(1).is_some()
    }
}

/// Nobody did anything for that long: what is held up then for half a second is hardly
/// missed. And that long: whoever is there only looks.
const PAUSE: Duration = Duration::from_millis(300);
const REST: Duration = Duration::from_secs(2);
/// How long the usual picture stays at first.
const BACK: Duration = Duration::from_secs(60);
/// Which picture is asked for as the session goes on: the usual one once the network got
/// too slow for the finest, and the finest again later, while nothing moves. The iPhone
/// had better not be asked too often: each time it is twice as long until then, unless
/// all went well for ten minutes.
struct Turns { slow: bool, back: Option<When>, wait: Duration, since: When, looked: bool }
impl Turns {
    fn new(slowed: Option<Duration>) -> Self { let now = When::now(); Turns { slow: false, back: slowed.map(|w| now + w), wait: slowed.map_or(BACK, |w| 2 * w), since: now, looked: false } }
    /// When it is time to see to it, if nobody does anything until then.
    /// `other` tells that it is shown in another size than it was asked for.
    fn next(&self, busy: When, other: bool) -> Option<When> { if self.slow { Some(busy + PAUSE) } else if other { Some(busy + REST / 2) } else { self.back.map(|b| b.max(busy + REST)) } }
    /// It is time. Tells which one to ask for now, if any: the finest?
    fn due(&mut self, want: &Want, other: bool) -> Option<bool> {
        if self.slow { return Some(false) }
        if other { return Some(want.silent.load(Relaxed)) }
        let now = When::now();
        if !want.calm.load(Relaxed) || want.call() == Call::Rings { self.back = Some(now + REST); return None }
        // A whole picture is asked for first: it tells how fast the network is by now.
        if !std::mem::replace(&mut self.looked, true) {
            want.speed.store(0, Relaxed);
            want.whole.store(true, Relaxed);
            want.stirred.notify_one();
            self.back = Some(now + Duration::from_millis(500));
            return None;
        }
        self.looked = false;
        if want.speed.load(Relaxed) < FAST / 3 * 4 { self.back = Some(now + BACK / 2); return None }
        Some(true)
    }
    /// It is there: the finest one, or the usual one.
    fn came(&mut self, finest: bool) {
        let now = When::now();
        self.slow = false;
        self.looked = false;
        if finest { (self.back, self.since) = (None, now); return }
        if now - self.since > BACK * 10 { self.wait = BACK }
        self.back = Some(now + self.wait);
        #[cfg(feature = "trial")]
        if let Some(sooner) = crate::trial::back() { self.back = Some(now + sooner) }
        self.wait *= 2;
    }
}

/// Whether what is on show is the iPhone's own picture. Each builds on the one before:
/// once something of it got lost, or was let go because nobody looked, only a whole one
/// mends it. On a full network those are the first to lose a part, and fill it further:
/// each one is asked for later than the one before, and lighter.
struct Sight {
    /// Whether there ever was one; since when something is missing, and since when somebody
    /// looks at it all the same.
    ever: bool, blind: Option<When>, looks: Option<When>,
    /// When a whole one was asked for, how many times lately, and from when on it takes
    /// another way.
    asked: When, tries: u32, gives_up: When, patience: Duration,
    /// How many parts got lost since, and how many whole ones were asked for: for the journal.
    parts: u32, wholes: u32,
}
/// What a hand did until then was meant for what it saw.
const GRACE: Duration = Duration::from_millis(150);
/// How much the iPhone may send, in kbit/s. With more, a picture where all moves is no
/// finer to the eye, and comes later as soon as the network slows down.
const ROOM: u32 = 24_000;
/// How long the usual picture is waited for before it is asked for from the start.
const PATIENCE: Duration = Duration::from_secs(10);
impl Sight {
    fn new() -> Self { let now = When::now(); Sight { ever: false, blind: Some(now), looks: None, asked: now, tries: 1, gives_up: now, patience: PATIENCE, parts: 0, wholes: 0 } }
    /// What is on show is right for now, though nothing can be built on it.
    fn holds(&mut self) { if let Some(b) = &mut self.blind { (*b, self.looks) = (When::now(), None) } }
    /// Another picture comes, which begins with a whole one.
    fn begins(&mut self) { self.misses(0); (self.asked, self.tries) = (When::now(), 1) }
    fn misses(&mut self, parts: u32) { self.blind.get_or_insert_with(When::now); self.parts += parts }
    fn mended(&mut self) {
        if let Some(l) = self.looks && l.elapsed() > Duration::from_secs(1) { eprintln!("omaphone: the picture stood still for {:.1} s: {} parts of it were lost, a whole one was asked for {} times", l.elapsed().as_secs_f32(), self.parts, self.wholes) }
        if self.blind.is_some() { self.tries /= 2 }
        (self.ever, self.blind, self.looks, self.parts, self.wholes) = (true, None, None, 0, 0);
    }
    fn look(&mut self, watched: bool) {
        let now = When::now();
        if self.blind.is_some() && watched { self.looks.get_or_insert(now); return }
        self.looks = None;
        // All is well for a while: as if nothing had been.
        if self.tries > 0 && now > self.asked + Duration::from_secs(3) { (self.asked, self.tries) = (now, self.tries - 1); if self.tries == 0 { self.patience = PATIENCE } }
    }
    fn still(&self) -> bool { !self.ever || self.blind.is_some_and(|b| b.elapsed() >= GRACE) }
    /// It is time to ask for a whole one.
    fn due(&self) -> bool { self.looks.is_some() && When::now() >= self.asked + if self.tries == 0 { Duration::ZERO } else { Duration::from_millis(400 << (self.tries - 1).min(3)).min(Duration::from_secs(2)) } }
    fn asks(&mut self) { self.asked = When::now(); if self.looks.is_some() { (self.tries, self.wholes) = (self.tries + 1, self.wholes + 1) } else { self.tries = self.tries.max(1) } }
    fn room(&self) -> u32 { ROOM >> self.tries.saturating_sub(1).min(3) }
    /// None gets here whole: a lighter picture is needed, or the same one from the start.
    fn hopeless(&mut self, finest: bool) -> bool {
        let long = if finest { Duration::from_millis(1200) } else { self.patience };
        let now = When::now();
        if self.looks.is_none_or(|l| now < l + long || now < self.gives_up) { return false }
        self.gives_up = now + long;
        if !finest { self.patience = (self.patience * 2).min(Duration::from_secs(60)) }
        true
    }
}

/// Whether a picture begins with this packet: its headers do, or the first part of what
/// is drawn. The headers alone are known from the last whole one.
fn begins(packet: &[u8]) -> bool {
    let first = |n: &[u8]| n.len() > 2 && (n[0] >> 1 & 63 > 31 || n[2] & 0x80 != 0);
    match packet { [a, _, rest @ ..] => match a >> 1 & 63 { 48 => rest.len() > 2 && first(&rest[2..]), 49 => rest.len() > 1 && rest[0] & 0x80 != 0 && rest[1] & 0x80 != 0, _ => first(packet) }, _ => false }
}

/// Holds back what would touch the iPhone where nobody sees it, or while the glass is
/// taken. What began before goes on to its end; what began meanwhile doesn't arrive at
/// all: the rest of a move would be a touch of its own.
#[derive(Default)]
struct Gate { missed: bool }
impl Gate {
    fn lets(&mut self, o: &Order, free: bool, taken: bool, still: bool) -> bool {
        if !touches(o) || !free || !(self.missed || taken || still) { return true }
        self.missed = !matches!(o, Order::Lift(..) | Order::TwoLift(_) | Order::EdgeLift(..));
        false
    }
}
fn touches(o: &Order) -> bool { matches!(o, Order::Touch(..) | Order::Relay(_) | Order::Two(_) | Order::Edge(..) | Order::Lift(..) | Order::TwoLift(_) | Order::EdgeLift(..)) }
/// Whether what is typed goes elsewhere from then on. A finger may do that when it `comes`.
fn leads(o: &Order, comes: bool) -> bool { comes && touches(o) || matches!(o, Order::Press(Button::Home | Button::Lock) | Order::Open(_) | Order::Photos(..)) }

/// What is typed takes its time, since each key waits for the one before. Nothing may
/// overtake it that leads elsewhere: on the arrow that sends, half a message would go. That
/// waits until all is there, but not for ever.
#[derive(Default)]
struct Behind(Option<When>);
const BEHIND: Duration = Duration::from_millis(1500);
#[derive(PartialEq, Debug)]
enum Turn { Now, Late, Waits, Never }
impl Behind {
    fn turn(&mut self, leads: bool, typing: bool) -> Turn {
        if !leads || !typing { return if self.0.take().is_some() { Turn::Late } else { Turn::Now } }
        if When::now() < *self.0.get_or_insert_with(|| When::now() + BEHIND) { return Turn::Waits }
        self.0 = None;
        Turn::Never
    }
}

/// Takes the pictures, and answers for them. Left without reports for more than
/// four seconds, the iPhone stops listening to touches and keys, for good and
/// without a word, though its picture comes back: a new session is needed then.
/// `stuck` tells whether something is held up on the way, when nothing came since then.
async fn receive(mut comes_to: watch::Receiver<Arc<UdpSocketHandle>>, audio: Arc<UdpSocketHandle>, ssrc: u32, mut pictures: Pictures, want: Arc<Want>, say: UnboundedSender<News>, stuck: impl Fn(When) -> bool, _needed: Needed) {
    let mut depack = HevcDepacketizer::new();
    let (mut count, mut packets, mut them, mut port) = (Count::default(), 0u32, 0u32, 50001u16);
    let (mut sock, mut late, mut sight) = (comes_to.borrow_and_update().clone(), Late::default(), Sight::new());
    let now = tokio::time::Instant::now();
    let (mut told, mut counted, mut moved, mut alive, mut since, mut asked, mut began, mut fits, mut begged) = (now, now, now, now, 0, 0u8, now, None, now);
    // When the last packet came, and of which picture; how many came out of turn; whether
    // something of the one that is coming is missing; when the last whole one came, and how
    // many were sent before; and what the window knows.
    let (mut heard, mut stamped, mut strays, mut torn, mut shown, mut chain, mut live) = (now, 0u32, 0u32, false, None::<When>, 0u64, None::<bool>);
    // The finest one falls silent some six seconds after the last change. What the last whole
    // one showed is still there, when it came after that.
    let rests = |heard: When, shown: Option<When>| want.silent.load(Relaxed) && heard.elapsed() > Duration::from_millis(400) && shown.is_some_and(|s| heard.saturating_duration_since(s) < Duration::from_secs(4));
    'all: loop {
        let watched = want.watched.load(Relaxed);
        if pictures.failed(chain) { sight.misses(0); (shown, chain) = (None, pictures.sent()) }
        if rests(heard, shown) { sight.holds() } else { sight.look(watched) }
        if sight.hopeless(want.silent.load(Relaxed)) { mark!("STEP it stands still"); want.slow.notify_one() }
        let sees = !(sight.still() || late.trails() || packets > 0 && heard.elapsed() > Duration::from_millis(300) && stuck(heard));
        if live.replace(sees) != Some(sees) { mark!("LIVE {sees}"); want.still.store(!sees, Relaxed); if say.send(News::Live(sees)).is_err() { return } }
        // While nothing moves it hears of us less, which leaves both radios in
        // peace. Not at all won't do: it keeps the last picture we answered for,
        // and once that is far behind, each one names it at another distance.
        let calm = moved.elapsed() > Duration::from_secs(1) && sight.looks.is_none();
        want.calm.store(calm, Relaxed);
        let every = Duration::from_millis(if calm { 500 } else { 48 });
        if alive.elapsed() > Duration::from_secs(4) { want.lost.store(true, Relaxed); return }
        alive = tokio::time::Instant::now();
        tokio::select! {
            biased;
            dg = sock.recv() => 'one: {
                let Ok(dg) = dg else { return };
                if dg.data.len() < 2 || (200..=206).contains(&dg.data[1]) { continue 'all }
                let Some(p) = RtpPacket::parse(&dg.data) else { continue 'all };
                let here = When::now();
                // Another one only takes its place once nothing comes of it any more.
                if packets == 0 || p.ssrc != them && heard.elapsed() > Duration::from_millis(250) {
                    (them, packets, count, late, fits, depack, torn, shown) = (p.ssrc, 0, Count::default(), Late::default(), None, HevcDepacketizer::new(), false, None);
                    sight.begins();
                    mark!("RTP kind {} begins with {} {:02x?}", dg.data[1] & 127, p.sequence_number, &p.payload[..p.payload.len().min(6)]);
                } else if p.ssrc != them { continue 'all }
                let (stamp, end) = (p.timestamp, p.marker);
                // The same one again, or it counts from somewhere else now.
                let ahead = count.number.map_or(1, |n| p.sequence_number.wrapping_sub(n) as i16);
                if ahead < 1 { strays += 1; if strays < 8 { continue 'all } }
                if rests(heard, shown) { sight.holds() }
                (heard, strays) = (here, 0);
                if ahead != 1 {
                    // The tunnel keeps the order: what is missing never comes.
                    mark!("GAP {ahead} before {}", p.sequence_number);
                    let anew = stamp != stamped && begins(p.payload);
                    depack.skip_to(p.sequence_number);
                    sight.misses(ahead.max(1) as u32 - 1);
                    torn = !anew;
                    if anew { began = here }
                }
                if count.inside == 0 { began = here }
                (packets, port, stamped) = (packets.wrapping_add(1), dg.source_port, stamp);
                count.add(p.sequence_number, stamp, end);
                depack.push(p.sequence_number, stamp, p.payload);
                if !end { continue 'all }
                // Whole pictures only, so the window never waits for the next
                // one to show this one.
                let picture = depack.take_output();
                mark!("PIC {stamp} {} {}", picture.len(), began.elapsed().as_micros());
                if std::mem::take(&mut torn) || picture.is_empty() { sight.misses(0); break 'one }
                if fits.is_none() && let Some(yes) = crate::hevc::readable(&picture) { fits = Some(yes); want.fits.store(yes, Relaxed); want.first.notify_one() }
                if fits != Some(true) { break 'one }
                let through = here - began;
                let whole = crate::hevc::whole(&picture);
                if whole || picture.len() >= want.heavy() { want.speed.store(speed(picture.len(), through), Relaxed) }
                if watched && late.add(stamp, here, picture.len(), through, want.heavy()) && want.silent.load(Relaxed) { want.slow.notify_one() }
                #[cfg(feature = "trial")]
                if want.silent.load(Relaxed) && crate::trial::slow() { want.slow.notify_one() }
                if picture.len() > 2000 { want.moved.store(true, Relaxed); moved = here }
                if !whole { want.weighs.lock().unwrap().add(here, picture.len()) }
                #[cfg(feature = "trial")]
                crate::trial::dump(&picture);
                if whole { sight.mended(); (shown, chain) = (Some(here), pictures.sent()) }
                // Nobody looks: none is decoded. But one that falls silent once nothing
                // moves sends no whole picture then, however it is asked. It goes on for
                // some six seconds after the last change: it is asked meanwhile, and what
                // was last on its screen is here when the window is back.
                else if !watched { sight.misses(0); if want.silent.load(Relaxed) && begged.elapsed() > Duration::from_secs(2) { begged = here; want.whole.store(true, Relaxed) } }
                // Built on what isn't there, it would show what never was. Nor is it
                // answered for: the iPhone builds on those that are.
                if sight.blind.is_some() || pictures.failed(chain) { break 'one }
                if !pictures.send(picture, stamp) { return }
                since += 1;
                if watched && (!calm || since >= 5) { since = 0; let _ = sock.send_to(port, app_packet(ssrc, &[5, stamp])).await; }
            },
            _ = want.stirred.notified() => {}
            // It is asked for again, in another way.
            still = comes_to.changed() => {
                if still.is_err() { return }
                let _was = std::mem::replace(&mut sock, comes_to.borrow_and_update().clone());
                want.fits.store(false, Relaxed);
                #[cfg(feature = "trial")]
                tokio::task::spawn_local(crate::trial::left(_was));
                packets = 0;
                sight.begins();
                continue;
            }
            _ = sleep_until(told + every + Duration::from_millis(52)), if watched => {}
            _ = sleep_until(counted + Duration::from_secs(1)), if !watched => {}
        }
        // Seen at once, not only when the next one comes.
        if !rests(heard, shown) { sight.look(watched) }
        if (want.whole.swap(false, Relaxed) || sight.due()) && packets > 0 { mark!("KEY asked"); sight.asks(); asked = asked.wrapping_add(1); let _ = sock.send_to(port, build_keyframe_request(ssrc, "omaphone", them, &[], asked)).await; }
        let now = tokio::time::Instant::now();
        if watched && packets > 0 && now - told >= every {
            told = now;
            let room = sight.room();
            #[cfg(feature = "trial")]
            let room = crate::trial::room().unwrap_or(room);
            if let Some(report) = count.report(room) { let _ = sock.send_to(port, app_packet(ssrc, &report)).await; }
        } else if packets == 0 { told = now }
        if now - counted >= Duration::from_secs(1) {
            counted = now;
            if watched {
                let mut b = build_receiver_report(ssrc, &[ReportBlock { source_ssrc: them, highest_seq: count.highest(), ..Default::default() }]);
                b.extend(build_sdes(ssrc, "omaphone"));
                let _ = sock.send_to(port, b).await;
            }
            // The sound goes on behind a window nobody sees.
            let h = *want.heard.lock().unwrap();
            let mut b = build_receiver_report(ssrc ^ 1, &[ReportBlock { source_ssrc: h.0, highest_seq: (h.1 << 16) | h.2 as u32, ..Default::default() }]);
            b.extend(build_sdes(ssrc ^ 1, "omaphone"));
            let _ = audio.send_to(50000, b).await;
        }
    }
}

/// The finger on the glass. When another takes its place, the iPhone sees both for
/// a moment, as with two thumbs, and the first leaves with the next step.
#[derive(Default)]
struct Finger { at: Option<(f32, f32)>, second: bool, leaving: Option<(f32, f32)>, came: Option<(When, (f32, f32))> }
impl Finger {
    /// One of the two, by the number it keeps as long as it is there.
    fn as_told(second: bool, touching: bool, p: (f32, f32)) -> TouchscreenContact { TouchscreenContact { identity: 2 + second as u8, touching, x: part(p.0), y: part(p.1) } }
    fn left(&mut self) -> Option<TouchscreenContact> { self.leaving.take().map(|p| Self::as_told(!self.second, false, p)) }
    /// It leaves soon after it came, and in the same place.
    fn taps(&self, p: (f32, f32)) -> bool { self.came.is_some_and(|(t, q)| t.elapsed() < Duration::from_millis(500) && (p.0 - q.0).abs().max((p.1 - q.1).abs()) < 0.02) }
    fn touch(&mut self, p: (f32, f32)) -> Vec<TouchscreenContact> { if self.at.replace(p).is_none() { self.came = Some((When::now(), p)) } std::iter::once(Self::as_told(self.second, true, p)).chain(self.left()).collect() }
    fn lift(&mut self, p: (f32, f32)) -> Vec<TouchscreenContact> { self.at = None; std::iter::once(Self::as_told(self.second, false, p)).chain(self.left()).collect() }
    fn relay(&mut self, from: (f32, f32), to: (f32, f32)) -> Vec<TouchscreenContact> {
        // The one before the last has to be gone: there are only two.
        if self.leaving.is_some() || self.at.is_none() { return self.touch(to) }
        self.second = !self.second;
        (self.at, self.leaving) = (Some(to), Some(from));
        vec![Self::as_told(!self.second, true, from), Self::as_told(self.second, true, to)]
    }
}

fn two(touching: bool, p: [f32; 4]) -> [TouchscreenContact; 2] { [0, 1].map(|i| TouchscreenContact { identity: i as u8, touching, x: part(p[2 * i]), y: part(p[2 * i + 1]) }) }

/// Takes the sound. The iPhone sends silence too, so it never ceases: should it do so
/// when another picture took the place of the one it came with, this ends, and tells it.
async fn hears(sock: &UdpSocketHandle, say: &UnboundedSender<News>, want: &Want) -> bool {
    let (mut last, mut heard, mut look) = (None::<u16>, None::<When>, None::<When>);
    loop {
        let dg = tokio::select! {
            dg = sock.recv() => match dg { Ok(dg) => dg, Err(_) => return false },
            _ = want.another.notified() => { look = heard.map(|_| When::now() + Duration::from_secs(1)); continue }
            _ = sleep_until(look.unwrap_or_else(When::now)), if look.is_some() => {
                look = None;
                if heard.is_some_and(|h| h.elapsed() > Duration::from_millis(500)) { return true }
                continue;
            }
        };
        if dg.data.len() < 2 || (200..=206).contains(&dg.data[1]) { continue }
        let Some(p) = RtpPacket::parse(&dg.data) else { continue };
        {
            let mut h = want.heard.lock().unwrap();
            if h.0 != p.ssrc { (*h, last) = ((p.ssrc, 0, 0), None) }
            if last.is_some_and(|s| p.sequence_number < s && s - p.sequence_number > 0x8000) { h.1 += 1 }
            h.2 = p.sequence_number;
        }
        (last, heard) = (Some(p.sequence_number), Some(When::now()));
        mark!("SND {} {}", p.timestamp, p.payload.len());
        if say.send(News::Sound(p.payload.to_vec())).is_err() { return false }
    }
}

/// So many keys and buttons are held `down` with them.
#[derive(Clone)]
pub struct Hands { pub finger: Shared<UniversalHidServiceClient<Wire>>, pub keys: Shared<IndigoHidClient<Wire>>, down: Arc<AtomicUsize> }

impl Hands {
    async fn touch(&self, fingers: &[TouchscreenContact]) -> Done { self.finger.lock().await.send_multitouch(fingers, None).await }
    pub async fn edge(&self, side: Side, x: f32, y: f32, what: DigitizerEventType) -> Done {
        // The way home has to be told from which edge it comes.
        let from = if side == Side::Bottom { DigitizerEdge::Bottom } else { DigitizerEdge::None };
        self.keys.lock().await.send_digitizer(((x as f64).clamp(0.001, 0.999), (y as f64).clamp(0.001, 0.999)), None, what, from, DigitizerTarget::MainScreen).await
    }
    async fn button(&self, code: u64, held: u64, after: u64) -> Done {
        self.down.fetch_add(1, Relaxed);
        self.keys.lock().await.send_button(0x0C, code, ButtonState::Down).await?;
        sleep(Duration::from_millis(held)).await;
        self.keys.lock().await.send_button(0x0C, code, ButtonState::Up).await?;
        self.down.fetch_sub(1, Relaxed);
        sleep(Duration::from_millis(after)).await;
        Ok(())
    }
    async fn press(&self, code: u64) -> Done { self.button(code, 50, 40).await }
    async fn steps(&self, code: u64, count: u64) -> Done { for _ in 0..count { self.button(code, 12, 12).await? } Ok(()) }
    async fn key(&self, code: u64, down: bool) -> Done {
        if down { self.down.fetch_add(1, Relaxed); }
        let sent = self.keys.lock().await.send_keyboard(code, if down { ButtonState::Down } else { ButtonState::Up }).await;
        if !down && self.down.load(Relaxed) > 0 { self.down.fetch_sub(1, Relaxed); }
        sent
    }
    /// Lights the screen and brings it to its passcode. When it was lit already, the
    /// button is enough, and the lock screen leaves half a second after it. Otherwise
    /// it has to be slid up, and doesn't always notice while it still comes up.
    async fn wake(&self, want: &Want, lit: impl FnOnce()) -> Done {
        let mut lit = Some(lit);
        #[cfg(feature = "trial")]
        if crate::trial::lost("all") { return Ok(()) }
        brought(want, async || {
            #[cfg(feature = "trial")]
            if crate::trial::lost("once") { sleep(Duration::from_millis(740)).await; return Ok(()) }
            self.press(0x40).await?;
            mark!("STEP lit");
            if let Some(lit) = lit.take() { lit() }
            sleep(Duration::from_millis(450)).await;
            #[cfg(feature = "trial")]
            if crate::trial::lost("slide") { sleep(Duration::from_millis(200)).await; return Ok(()) }
            // A face may have opened it meanwhile.
            if want.waits() { self.finger.lock().await.drag(32768, 64500, 32768, 22000, 20, 9).await } else { Ok(()) }
        }).await
    }
    /// Types the passcode, and only on a lock screen: a face may open the iPhone first,
    /// and the digits would go to whatever is there. Keypad keys don't depend on the
    /// keyboard layout.
    async fn passcode(&self, digits: &[u8], want: &Want) -> Done {
        for d in digits {
            if !want.waits() { return Ok(()) }
            let u = if *d == b'0' { 0x62 } else { 0x59 + (d - b'1') as u64 };
            self.key(u, true).await?; sleep(Duration::from_millis(15)).await;
            self.key(u, false).await?; sleep(Duration::from_millis(20)).await;
        }
        if !matches!(digits.len(), 4 | 6) && want.waits() { self.key(0x28, true).await?; self.key(0x28, false).await?; }
        mark!("STEP typed");
        Ok(())
    }
    /// Takes away what may have been heard of it before.
    async fn clear(&self, digits: usize, want: &Want) -> Done {
        for _ in 0..digits {
            if !want.waits() { break }
            for down in [true, false] { self.key(0x2A, down).await?; sleep(Duration::from_millis(10)).await }
        }
        Ok(())
    }
}

/// Brings an iPhone to its passcode with what it `tries`, and waits for that screen. The
/// iPhone tells nothing of it: that its lock screen leaves is seen in its pictures. When
/// it doesn't, it is all done once more, which the passcode's own screen doesn't mind: it
/// noticed nothing, or is late by a second or two, as with all that it hears then.
async fn brought(want: &Want, mut tries: impl AsyncFnMut() -> Done) -> Done {
    // Until then its screen only comes up.
    let from = When::now() + Duration::from_millis(400);
    let mut end = from;
    for long in [250, 1200] {
        tries().await?;
        end = When::now();
        let left = want.sees(Duration::from_millis(long), |w, large| w.leapt(from, large)).await.is_some();
        mark!("STEP slid {left}");
        if left || !want.waits() { break }
    }
    settles(want, from, end).await;
    Ok(())
}
/// Waits until its passcode's screen has settled: no key is heard there before. A face may
/// have opened it meanwhile, which it is slow to tell: so it is asked.
async fn settles(want: &Want, from: When, end: When) {
    let ms = Duration::from_millis;
    let until = || want.weighs.lock().unwrap().leapt(from, want.large()).map_or(end, |t| t.max(end)) + ms(600);
    while want.waits() && When::now() + ms(100) < until() { sleep(ms(8)).await }
    want.doubt.notify_one();
    let answered = When::now() + ms(100);
    while want.waits() && When::now() < until().max(answered) { sleep(ms(8)).await }
}
/// Tells the iPhone its passcode with what `types` it, and tells whether it was heard.
/// When it wasn't, the iPhone didn't count it either, and its screen may only come now:
/// what may be there of it is cleared, and it is told once more. Never a third time.
async fn opens(want: &Want, mut types: impl AsyncFnMut() -> Done, mut clears: impl AsyncFnMut() -> Done, mut again: impl AsyncFnMut() -> Done) -> Result<bool, IdeviceError> {
    for last in [false, true] {
        let from = When::now();
        types().await?;
        let heard = want.sees(Duration::from_millis(1500), |w, large| if w.dots(from, large) { Some(true) } else { w.leapt(from, large).map(|_| false) }).await;
        mark!("HEARD {heard:?}");
        if heard == Some(true) { return Ok(true) }
        if heard.is_some() { settles(want, from, from).await } else if !last && want.waits() { again().await? }
        if last || !want.waits() { break }
        eprintln!("omaphone: the iPhone didn't hear its passcode, which is typed again");
        clears().await?;
    }
    Ok(!want.waits())
}

/// Where files go.
struct Shelf { way: Way, calls: UnboundedSender<Deed>, want: Arc<Want>, folder: files::Folder }
impl files::There for Shelf {
    async fn folder(&mut self) -> Res<Option<(idevice::afc::AfcClient, String)>> { self.folder.open(&mut self.way).await }
    /// They lead to another app: what was typed before gets where it was meant for first.
    async fn photos(&mut self, photos: Vec<photo::Photo>) -> Sent {
        for _ in 0..50 { if !self.want.typing.load(Relaxed) { break } sleep(Duration::from_millis(100)).await }
        self.want.visit.fetch_add(1, Relaxed);
        *self.want.tapped.lock().unwrap() = Some(When::now());
        let (to, said) = oneshot::channel();
        let _ = self.calls.send(Deed::Do(Order::Photos(photos, to)));
        said.await.unwrap_or(Sent::Lost)
    }
    fn locked(&self) -> bool { self.want.locked.load(Relaxed) }
    fn enough(&self) -> bool { self.want.enough.load(Relaxed) }
}

/// The iPhone, for what is typed.
struct Desk { hands: Hands, line: Line, want: Arc<Want> }
impl typist::Iphone for Desk {
    async fn key(&self, key: u16, down: bool) -> Done { self.hands.key(key as u64, down).await }
    fn sent(&self) -> u64 { self.line.given() }
    fn has(&self, all: u64) -> bool { self.line.has(all) }
    /// Nobody keeps the picture up to date where nobody looks: how it was then counts.
    fn still(&self) -> bool { if self.want.watched.load(Relaxed) { &self.want.still } else { &self.want.stood }.load(Relaxed) }
    fn place(&self) -> Place { Place { locked: self.want.locked.load(Relaxed), visit: self.want.visit.load(Relaxed) } }
    fn rests(&self) { self.want.typing.store(false, Relaxed); self.want.written.notify_one() }
    fn tapped(&self) -> Option<When> { *self.want.tapped.lock().unwrap() }
}

/// What was typed. Letting a key go isn't.
/// What may have an app play something.
pub fn acts(o: &Order) -> bool { typed(o) || matches!(o, Order::Touch(..) | Order::Lift(..) | Order::Edge(..) | Order::EdgeLift(..) | Order::Two(_) | Order::TwoLift(_) | Order::Key(_, true) | Order::Press(Button::Home) | Order::Open(_)) }
pub fn typed(o: &Order) -> bool { matches!(o, Order::Key(k, true) if typist::writes(*k)) || matches!(o, Order::Chord(..) | Order::Paste(_)) }

/// What is typed and where it was meant to go, and what has to stay in order with it. What
/// isn't there yet at the end is missing there.
struct Typing<I: typist::Iphone> { orders: UnboundedReceiver<(Order, Place)>, kept: VecDeque<(Order, Place)>, typist: Typist<I>, busy: bool }
impl<I: typist::Iphone> Typing<I> {
    /// What was typed until now isn't any more. Tells whether anything was.
    fn forget(&mut self) -> bool {
        let all: Vec<_> = std::iter::from_fn(|| self.kept.pop_front().or_else(|| self.orders.try_recv().ok())).collect();
        let (gone, kept): (Vec<_>, Vec<_>) = all.into_iter().partition(|o| typed(&o.0));
        self.kept = kept.into();
        !gone.is_empty()
    }
}
impl<I: typist::Iphone> Drop for Typing<I> { fn drop(&mut self) { if self.forget() | self.busy || !self.typist.arrived() { self.typist.nowhere(); } } }

/// So long after it was told to copy, an app there has surely done it. And so long at the
/// most what follows waits for what is to be pasted.
const COPIES: Duration = Duration::from_millis(400);
const PASTES: Duration = Duration::from_secs(8);

async fn write<I: typist::Iphone>(orders: UnboundedReceiver<(Order, Place)>, typist: Typist<I>, clip: UnboundedSender<clip::Ask>, news: UnboundedSender<News>, mut code: impl AsyncFnMut(crate::phone::Secret) -> Result<bool, IdeviceError>) {
    let mut t = Typing { orders, kept: VecDeque::new(), typist, busy: false };
    let mut copied = None::<When>;
    loop {
        t.busy = false;
        if t.kept.is_empty() && t.orders.is_empty() { t.typist.to.rests() }
        let (o, place) = match t.kept.pop_front() {
            Some(o) => o,
            None => tokio::select! {
                biased;
                o = t.orders.recv() => match o { Some(o) => o, None => return },
                due = t.typist.due() => { if t.typist.again(due).await.is_err() { return } continue }
            },
        };
        t.busy = typed(&o);
        let went = match o {
            Order::Key(k, down) => t.typist.key(k, down, place).await,
            // It was meant for an app, and found the lock screen.
            Order::Chord(..) | Order::Paste(_) if place.locked => Ok(t.typist.nowhere()),
            Order::Chord(with, k) => {
                let went = t.typist.chord(with, k, place).await;
                if with == typist::COMMAND && matches!(k, 0x06 | 0x1B) { copied = Some(When::now()) }
                went
            }
            // First the iPhone has to hold what was copied last, then it pastes that itself.
            Order::Paste(held) => {
                if let Some(c) = copied { sleep_until(c + COPIES).await }
                let (done, there) = oneshot::channel();
                let _ = clip.send(clip::Ask::Paste(held, done));
                if timeout(PASTES, there).await == Ok(Ok(true)) { t.typist.chord(typist::COMMAND, 0x19, place).await } else { eprintln!("omaphone: what was to be pasted didn't get to the iPhone"); Ok(t.typist.nowhere()) }
            }
            Order::Passcode(s) => {
                mark!("STEP code");
                let heard = code(s).await;
                // What was typed by hand meanwhile was meant for it, not for what is there now.
                if !t.typist.to.place().locked && t.forget() { t.typist.nowhere(); let _ = news.send(News::Missing(false)); }
                heard.map(|h| { let _ = news.send(News::Typed(h)); Went::There })
            }
            Order::Follow(on) => { let _ = clip.send(clip::Ask::Follow(on)); Ok(Went::There) }
            Order::Pull => { let _ = clip.send(clip::Ask::Pull); Ok(Went::There) }
            Order::Copied(c) => { let _ = clip.send(clip::Ask::Copied(c)); Ok(Went::There) }
            _ => Ok(Went::There),
        };
        match went {
            Ok(Went::There) => {}
            // What was typed after it is forgotten with it.
            Ok(w) => { t.forget(); let _ = news.send(News::Missing(w == Went::Asks)); }
            Err(_) => return,
        }
    }
}

/// At the end: whether an iPhone that was found locked is open now. `None` when
/// it wasn't, or for whom it doesn't concern.
/// Given back at the end: whether it gets locked may only be known later.
enum Deed { Do(Order), Look, GiveBack(oneshot::Receiver<Option<bool>>, oneshot::Sender<()>) }
/// What is known already.
fn ready<T>(what: T) -> oneshot::Receiver<T> { let (to, from) = oneshot::channel(); let _ = to.send(what); from }

/// What takes time, one after the other.
async fn act(mut deeds: UnboundedReceiver<Deed>, mut way: Way, hands: Hands, want: Arc<Want>, clip: UnboundedSender<clip::Ask>, news: UnboundedSender<News>, _needed: Needed) {
    let mut level = None::<u64>;
    let mut quarters = 0i32; // to the left, given back at the end
    let mut turner = None::<OrientationServiceClient<Wire>>;
    let mut apps = None::<AppServiceClient<Wire>>;
    // When its lowest light is looked at again: it once came back up by itself
    // soon after it was opened. Then never more.
    let mut looks = VecDeque::new();
    let look_again = || [2u64, 5, 10].map(|s| tokio::time::Instant::now() + Duration::from_secs(s)).into();
    let mut kept = None;
    loop {
        let d = match kept.take() {
            Some(d) => d,
            None => tokio::select! {
                biased;
                d = deeds.recv() => match d { Some(d) => d, None => return },
                _ = async { sleep_until(*looks.front().unwrap()).await }, if !looks.is_empty() => {
                    looks.pop_front();
                    if level == Some(0) {
                        match lamp::hold(&mut Light { way: &mut way, hands: &hands, want: &want }).await { Ok(Some(was)) => eprintln!("omaphone: the iPhone's light had come back up to {was}"), Ok(None) => {} Err(_) => return }
                    }
                    continue;
                }
            },
        };
        // Of a light that follows the hand, only where it is now counts.
        let d = if matches!(d, Deed::Do(Order::Light(_))) {
            let mut last = d;
            while let Ok(next) = deeds.try_recv() { if matches!(next, Deed::Do(Order::Light(_))) { last = next } else { kept = Some(next); break } }
            last
        } else { d };
        let sent = match d {
            Deed::Do(Order::Open(_) | Order::Turn(_) | Order::Wake) if want.leaving.load(Relaxed) => Ok(()),
            Deed::Do(Order::Press(b)) => hands.press(match b { Button::Home => 0x40, Button::Lock => 0x30, Button::VolumeUp => 0xE9, Button::VolumeDown => 0xEA }).await,
            Deed::Look => { if level.is_some() { looks = [100u64, 500, 1500, 4000].map(|m| tokio::time::Instant::now() + Duration::from_millis(m)).into() } Ok(()) }
            Deed::Do(Order::Wake) => { let r = hands.wake(&want, || {}).await; if level.is_some() { looks = look_again() } let _ = news.send(News::Awake); r }
            // The iPhone can't mirror with its screen off, but it can at its
            // lowest light. From 0 to 16.
            Deed::Do(Order::Light(to)) => async {
                let mut l = Light { way: &mut way, hands: &hands, want: &want };
                let from = match level {
                    Some(l) => l,
                    None => {
                        let was = note_light(&mut l).await;
                        if !lamp::lowest(&mut l, was).await? { eprintln!("omaphone: the iPhone doesn't lower its light, {was:?} before and {:?} now", l.read().await) }
                        looks = look_again();
                        0
                    }
                };
                let to = to.min(16) as u64;
                level = Some(to);
                // At both ends, some more: nothing that got lost before stays.
                let done = l.steps(to > from, match to { 0 if from > 0 => 17, 16 => 17, _ => to.abs_diff(from) }).await;
                #[cfg(feature = "trial")]
                if std::env::var_os("OMAPHONE_LIGHTS").is_some() { sleep(Duration::from_millis(700)).await; mark!("LIGHT at {to} is {:?}", l.read().await) }
                done
            }.await,
            Deed::Do(Order::Turn(left)) => {
                if turner.is_none() { turner = way.to().await.ok() }
                if let Some(t) = &mut turner { if t.rotate(if left { RotationDirection::Left } else { RotationDirection::Right }).await.is_ok() { quarters += if left { 1 } else { -1 } } else { turner = None } }
                Ok(())
            }
            #[cfg(feature = "trial")]
            Deed::Do(Order::Open(what)) if what.starts_with("trial.") => {
                want.taken.store(true, Relaxed);
                if let Err(e) = focus::tips(&mut way, &hands, &want.leaving, what == "trial.tap").await { mark!("TIPS failed: {e}") }
                want.taken.store(false, Relaxed);
                Ok(())
            }
            Deed::Do(Order::Open(what)) if what == focus::NAME => {
                want.top_is_free().await;
                want.taken.store(true, Relaxed);
                let shown = focus::show(&mut way, &hands, want.lies.load(Relaxed), &want.leaving).await;
                want.taken.store(false, Relaxed);
                if !matches!(shown, Ok(true)) { let _ = news.send(News::Say(T("Hold Focus to choose a mode."))); }
                Ok(())
            }
            Deed::Do(Order::Open(what)) if what == focus::APPS || what == focus::CONTROL => {
                let down = what == focus::CONTROL;
                if down { want.top_is_free().await }
                want.taken.store(true, Relaxed);
                let turn = want.lies.load(Relaxed);
                let done = if down { focus::control(&hands, turn).await } else { focus::apps(&hands, turn).await };
                want.taken.store(false, Relaxed);
                done
            }
            // Already there, it leaves.
            Deed::Do(Order::Open(what)) if what == focus::LIST && want.list.load(Relaxed) => hands.press(0x40).await,
            Deed::Do(Order::Open(what)) if what == focus::LIST => list(&hands, &want).await,
            // An app that can't be opened is no reason to stop.
            Deed::Do(Order::Open(app)) => {
                if apps.is_none() { apps = way.to().await.ok() }
                if let Some(a) = &mut apps && a.launch_application(app, &[], false, false, None, None, None).await.is_err() { apps = None }
                Ok(())
            }
            // Its clipboard is one for all: what goes there passes through the same hands.
            Deed::Do(Order::Photos(photos, said)) => {
                let (to, there) = oneshot::channel();
                let _ = clip.send(clip::Ask::Photos(photos, to));
                let kept = there.await.unwrap_or(false) && timeout(Duration::from_secs(5), async {
                    if apps.is_none() { apps = way.to().await.ok() }
                    match &mut apps { Some(a) => photo::keep(a).await.is_ok(), None => false }
                }).await == Ok(true);
                if !kept { apps = None }
                let _ = said.send(if kept { Sent::There } else { Sent::Lost });
                Ok(())
            }
            Deed::Do(_) => Ok(()),
            Deed::GiveBack(lock, over) => {
                if let Some(t) = &mut turner { for _ in 0..quarters.rem_euclid(4) { if t.rotate(RotationDirection::Right).await.is_err() { break } } }
                if level.is_some() { let _ = brighten(&mut Light { way: &mut way, hands: &hands, want: &want }).await; }
                let lock = lock.await.ok().flatten();
                // Still locked, but lit by us: its button would only wake one
                // that went to sleep by itself.
                if lock == Some(true) || lock == Some(false) && light(&mut way).await.is_some_and(|l| l > 0) { let _ = hands.press(0x30).await; }
                let _ = over.send(());
                return;
            }
        };
        if sent.is_err() { return }
    }
}

/// The light of the iPhone's own screen, when it tells.
async fn light(way: &mut Way) -> Option<i64> {
    let read = async {
        let mut d: DiagnosticsRelayClient = way.to().await.ok()?;
        let tree = d.ioregistry(None, Some("AppleARMBacklight"), None).await.ok()??;
        tree.get("IODisplayParameters")?.as_dictionary()?.get("brightness")?.as_dictionary()?.get("value")?.as_signed_integer()
    };
    timeout(Duration::from_millis(1500), read).await.ok().flatten()
}

/// For the trials: what iOS itself notes about gestures and what it shows. Its
/// home screen's own notes only, and only those with one of the words asked for.
#[cfg(feature = "trial")]
async fn journal(way: &mut Way, program: &str, words: &str) -> Res<()> {
    let mut a: AppServiceClient<Wire> = way.to().await?;
    let words: Vec<String> = words.split(',').map(str::to_lowercase).collect();
    let pid = a.list_processes().await?.iter().find(|p| p.executable_url.as_ref().is_some_and(|u| u.relative.rsplit('/').next() == Some(program))).ok_or("not there")?.pid;
    let port = way.rsd.services.get("com.apple.os_trace_relay.shim.remote").ok_or("no journal")?.port;
    let mut d = idevice::Idevice::new(Box::new(way.net.connect_to_service_port(port).await?), "");
    d.rsd_checkin().await?;
    let mut ask = plist::Dictionary::new();
    for (k, v) in [("Request", plist::Value::from("StartActivity")), ("Pid", (pid as i64).into()), ("MessageFilter", 65535i64.into()), ("StreamFlags", 60i64.into())] { ask.insert(k.into(), v); }
    let mut body = Vec::new();
    plist::Value::Dictionary(ask).to_writer_binary(&mut body)?;
    d.send_raw(&[&(body.len() as u32).to_be_bytes()[..], &body].concat()).await?;
    d.read_raw(1).await?;
    let long = u32::from_be_bytes(d.read_raw(4).await?.try_into().map_err(|_| "short")?);
    d.read_raw(long as usize).await?;
    mark!("IOS listens to {program}");
    let mut all = 0usize;
    loop {
        if d.read_raw(1).await? != [2] { return Err("not a note".into()) }
        let long = u32::from_le_bytes(d.read_raw(4).await?.try_into().map_err(|_| "short")?);
        let p = d.read_raw(long as usize).await?;
        if p.len() < 129 { continue }
        all += 1;
        let two = |i: usize| u16::from_le_bytes([p[i], p[i + 1]]) as usize;
        let four = |i: usize| u32::from_le_bytes([p[i], p[i + 1], p[i + 2], p[i + 3]]) as usize;
        let text = |from: usize, long: usize| String::from_utf8_lossy(p.get(from..from + long.saturating_sub(1)).unwrap_or_default()).into_owned();
        let image = 129 + p[129..].iter().position(|b| *b == 0).unwrap_or(0) + 1;
        let said = image + two(107);
        let (message, part) = (text(said, two(109)), text(said + two(109) + four(117), four(121)));
        let low = format!("{part} {message}").to_lowercase();
        if words.iter().any(|w| low.contains(w)) { mark!("IOS {}.{:06} #{all} {program} [{part}] {}", four(55), four(63), message.replace('\n', " ").chars().take(420).collect::<String>()) }
    }
}

/// For the trials: whether the lock screen shows, how bright it is.
#[cfg(feature = "trial")]
pub async fn question(what: String) -> Res<()> {
    let l = link::connect(Duration::from_secs(if what == "locked" { 2 } else { 6 })).await?;
    let mut way = Way { net: l.net.clone(), rsd: l.rsd.clone() };
    if what == "light" { println!("{:?}", light(&mut way).await); return Ok(()) }
    if what == "backlight" { let mut d: DiagnosticsRelayClient = way.to().await?; println!("{:#?}", d.ioregistry(None, Some("AppleARMBacklight"), None).await?); return Ok(()) }
    // What comes to the screen and leaves it, told by iOS. Only its own programs
    // are named, and the Calculator.
    if let Some(long) = what.strip_prefix("states ") {
        let mut dvt: idevice::dvt::remote_server::RemoteServerClient<Wire> = way.to().await?;
        let mut told = idevice::dvt::notifications::NotificationsClient::new(&mut dvt).await?;
        told.start_notifications().await?;
        let mut a: AppServiceClient<Wire> = way.to().await?;
        let all = a.list_processes().await?;
        println!("listening; {:?}", all.iter().filter(|p| p.executable_url.as_ref().is_some_and(|u| u.relative.contains("LocalAuthenticationUI"))).map(|p| p.pid).collect::<Vec<_>>());
        let end = tokio::time::Instant::now() + Duration::from_secs(long.parse()?);
        while let Ok(n) = tokio::time::timeout_at(end, told.get_notification()).await {
            let n = n?;
            let known = ["LocalAuthenticationUIService", "SpringBoard", "Calculator", "AKSecondFactorAlert", "AKLocationSignInAlert", "coreauthd", "Passcode"].iter().any(|k| n.exec_name.contains(k));
            let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() % 86_400_000;
            let path = all.iter().find(|p| p.pid == n.pid).and_then(|p| p.executable_url.as_ref()).map_or("unknown", |u| u.relative.trim_start_matches("file://"));
            println!("{at} {} {} {} «{}» pid {}", n.notification_type, if path.contains("/Containers/") || path.contains("/containers/") { "an app" } else { path }, if known { n.exec_name.rsplit('/').next().unwrap_or_default() } else if n.exec_name.is_empty() { "-" } else { "another" }, n.state_description, n.pid);
        }
        return Ok(());
    }
    if what == "walk" { return prompt::walk(&mut way).await }
    if what == "lock" {
        let began = tokio::time::Instant::now();
        let mut old: LockdownClient = way.to().await?;
        println!("reached in {:?}", began.elapsed());
        for _ in 0..3 { let began = tokio::time::Instant::now(); println!("{:?} in {:?}", old.get_value(Some("PasswordProtected"), None).await, began.elapsed()); }
        return Ok(());
    }
    if what == "features" {
        for (name, s) in &l.rsd.services { if let Some(f) = &s.features { println!("{name}: {f:?}") } }
        return Ok(());
    }
    // Only iOS's own programs, and those about asking who is there.
    if what == "programs" {
        let mut a: AppServiceClient<Box<dyn ReadWrite>> = way.to().await?;
        for _ in 0..3 {
            let began = tokio::time::Instant::now();
            let all = a.list_processes().await?;
            let named: std::collections::BTreeSet<_> = all.iter().filter_map(|p| p.executable_url.as_ref()).map(|u| u.relative.trim_start_matches("file://").to_owned())
                .filter(|p| !p.contains("/Containers/") && ["auth", "protect", "passcode", "biometric", "pearl", "springboard", "secure"].iter().any(|w| p.to_lowercase().contains(w))).collect();
            println!("{} programs in {:?}: {named:#?}", all.len(), began.elapsed());
        }
        return Ok(());
    }
    let mut info = way.info().await?;
    let mut s = Box::pin(info.invoke_streaming_with_plist("com.apple.coredevice.feature.streamstandbystate", plist::Dictionary::new()));
    let first = timeout(Duration::from_secs(3), s.next()).await?.ok_or("nothing")??;
    println!("{:?}", first.as_dictionary().and_then(|d| d.get("lockScreenVisible")).and_then(|b| b.as_boolean()));
    Ok(())
}

fn light_file() -> std::path::PathBuf { link::data_dir().join("light") }
/// Whether an iPhone still waits for its light.
pub fn dimmed() -> bool { light_file().exists() }

/// Notes the light first, on disk, so it can be given back even after a cut.
/// How bright it was, when it can tell.
async fn note_light(l: &mut Light<'_>) -> Option<i64> {
    if dimmed() { return l.read().await }
    let was = lamp::settled(l, 40).await.filter(|l| *l > 0);
    if let Some(l) = was { let _ = link::keep("light", l.to_string().as_bytes()); }
    was
}

/// An iPhone whose screen is off can't tell, nor change: its light stays noted
/// for the next time.
async fn brighten(l: &mut Light<'_>) -> Done {
    let Some(before) = std::fs::read_to_string(light_file()).ok().and_then(|l| l.trim().parse::<i64>().ok()) else { return l.steps(true, 8).await };
    let last = std::fs::read_to_string(link::data_dir().join("step")).ok().and_then(|s| { let (at, light) = s.trim().split_once(' ')?; Some((at.parse().ok()?, light.parse().ok()?)) });
    let Some((at, now)) = lamp::back(l, before, last).await? else { return Ok(()) };
    mark!("LIGHT back {now} for {before}, step {at}");
    let _ = std::fs::remove_file(light_file());
    if last != Some((at, now)) { let _ = link::keep("step", format!("{at} {now}").as_bytes()); }
    Ok(())
}

struct Light<'a> { way: &'a mut Way, hands: &'a Hands, want: &'a Want }
impl Lamp for Light<'_> {
    async fn read(&mut self) -> Option<i64> { let now = light(self.way).await; mark!("LIGHT {now:?}"); now }
    async fn steps(&mut self, up: bool, count: u64) -> Done {
        self.want.lights(count);
        let done = self.hands.steps(if up { 0x6F } else { 0x70 }, count).await;
        self.want.lights(0);
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{phone::Copied, typist::{Iphone, tests::{Fake, Room}}};

    /// What is typed goes to a session as long as there is one, as `Life` has it.
    struct Typed { fake: Fake, hole: Rc<Cell<Hole>>, to: Option<UnboundedSender<(Order, Place)>>, session: Option<tokio::task::JoinHandle<()>>, news: UnboundedReceiver<News>, say: UnboundedSender<News>, arrives: Rc<Cell<Option<bool>>>, asked: Rc<Cell<Option<When>>> }
    impl Typed {
        fn new(room: impl FnOnce(When, &mut Room)) -> Self {
            let (say, news) = unbounded_channel();
            let t = Self { fake: Fake::default(), hole: Rc::default(), to: None, session: None, news, say, arrives: Rc::new(Some(true).into()), asked: Rc::default() };
            room(When::now(), &mut t.fake.0.borrow_mut());
            t
        }
        fn begins(&mut self) {
            let (to, orders) = unbounded_channel();
            let (clip, mut asks) = unbounded_channel();
            let (arrives, asked) = (self.arrives.clone(), self.asked.clone());
            tokio::task::spawn_local(async move {
                // One that never answers keeps what it was asked.
                let mut kept = Vec::new();
                while let Some(a) = asks.recv().await { if let clip::Ask::Paste(_, done) = a { asked.set(Some(When::now())); match arrives.get() { Some(a) => { let _ = done.send(a); } None => kept.push(done) } } }
            });
            self.to = Some(to);
            self.session = Some(tokio::task::spawn_local(write(orders, Typist::new(self.fake.clone(), self.hole.clone()), clip, self.say.clone(), async |_| Ok(true))));
        }
        async fn ends(&mut self) { self.session.take().unwrap().abort(); self.to = None; sleep(Duration::from_millis(1)).await }
        /// An order each 120 ms, as by a hand that doesn't look.
        async fn hand(&mut self, all: impl IntoIterator<Item = Order>) {
            for o in all {
                match &self.to { Some(to) => { let _ = to.send((o, self.fake.place())); } None => if typed(&o) { self.hole.set(Hole::open()) } }
                sleep(Duration::from_millis(120)).await;
            }
        }
        async fn types(&mut self, text: &str) { self.hand(text.bytes().flat_map(|b| { let k = if b == b'\n' { ENTER } else { (b - b'a') as u16 + 4 }; [Order::Key(k, true), Order::Key(k, false)] })).await }
        fn wrote(&self) -> String { self.fake.0.borrow().wrote().into_iter().map(|k| if k == ENTER { '\n' } else { (k as u8 - 4 + b'a') as char }).collect() }
        /// Whether something got lost, and how often an Enter had to be asked for.
        fn told(&mut self) -> (bool, usize) { let mut t = (false, 0); while let Ok(n) = self.news.try_recv() { match n { News::Missing(false) => t.0 = true, News::Missing(true) => t.1 += 1, _ => {} } } t }
    }
    const ENTER: u16 = 0x28;
    async fn local(test: impl Future<Output = ()>) { tokio::task::LocalSet::new().run_until(test).await }

    /// Wherever the picture or the network stops for long, nothing is sent with a hole in it
    /// before whoever types has seen that.
    #[tokio::test(start_paused = true)]
    async fn half_a_message_is_never_sent() {
        let ms = Duration::from_millis;
        local(async {
            for (from, long) in [(300, 9_000), (1000, 12_000), (2000, 8_900), (2000, 60_000)] {
                for network in [false, true] {
                    let mut t = Typed::new(|s, r| { let stop = (s + ms(from), s + ms(from + long)); if network { r.stops.push(stop) } else { r.blind.push(stop) } });
                    t.begins();
                    let all = "unephraseassezlonguepourdurerpluslongtempsquelarretsansregarderlecran\n";
                    t.types(all).await;
                    sleep(ms(long)).await;
                    let wrote = t.wrote();
                    assert!(all.starts_with(&wrote) && wrote.len() < 12 && wrote.len() * 240 + 480 > from as usize, "{from} {long} {network}: {wrote:?}");
                    assert_eq!(t.told(), (true, 0));
                    // They see it and go on, and Enter asks once.
                    t.types("suite\n").await;
                    assert_eq!((t.wrote(), t.told()), (wrote.clone() + "suite", (false, 1)));
                    sleep(ms(700)).await;
                    t.types("\n").await;
                    assert_eq!((t.wrote(), t.told()), (wrote + "suite\n", (false, 0)));
                    t.types("encore\n").await;
                    assert!(t.wrote().ends_with("suite\nencore\n") && t.told() == (false, 0));
                }
            }
        }).await
    }

    /// A short stop loses nothing, and asks nothing.
    #[tokio::test(start_paused = true)]
    async fn a_short_stop_is_waited_for() {
        let ms = Duration::from_millis;
        local(async {
            for network in [false, true] {
                let mut t = Typed::new(|s, r| { let stop = (s + ms(900), s + ms(5900)); if network { r.stops.push(stop) } else { r.blind.push(stop) } });
                t.begins();
                t.types("bonjourtoutlemonde\n").await;
                sleep(ms(6000)).await;
                assert_eq!((t.wrote(), t.told()), ("bonjourtoutlemonde\n".into(), (false, 0)));
            }
        }).await
    }

    /// The session ends by it, and another one begins while they still type.
    #[tokio::test(start_paused = true)]
    async fn nor_when_the_session_ends() {
        let ms = Duration::from_millis;
        local(async {
            let mut t = Typed::new(|s, r| r.stops.push((s + ms(1000), s + ms(7000))));
            t.begins();
            t.types("unephraseassezlongue").await;
            t.ends().await;
            t.types("pour").await;
            t.begins();
            t.types("etrecoupee\n").await;
            let wrote = t.wrote();
            assert!("unephraseassezlongue".starts_with(&wrote) && !wrote.is_empty() && !wrote.contains('\n'), "{wrote:?}");
            // Nothing waited any more when it ended: nothing is missing.
            let mut t = Typed::new(|_, _| ());
            t.begins();
            t.types("bonjour").await;
            t.ends().await;
            t.begins();
            t.types("\n").await;
            assert_eq!((t.wrote(), t.told()), ("bonjour\n".into(), (false, 0)));
        }).await
    }

    /// What was to be pasted isn't there: the message would go without it.
    #[tokio::test(start_paused = true)]
    async fn nor_without_what_was_pasted() {
        local(async {
            let mut t = Typed::new(|_, _| ());
            t.begins();
            t.types("voici").await;
            t.arrives.set(Some(false));
            t.hand([pasted()]).await;
            t.types("\n").await;
            assert_eq!((t.wrote(), t.told()), ("voici".into(), (true, 0)));
            // It is, the second time.
            sleep(Duration::from_secs(2)).await;
            t.arrives.set(Some(true));
            t.hand([pasted()]).await;
            t.types("\n").await;
            assert_eq!(t.told(), (false, 1));
            sleep(Duration::from_secs(1)).await;
            t.types("\n").await;
            assert_eq!((t.wrote().matches('\n').count(), t.told()), (1, (false, 0)));
            // Nobody knows whether it is there: what follows waits, and then goes nowhere.
            t.arrives.set(None);
            t.hand([pasted()]).await;
            t.types("suite\n").await;
            sleep(Duration::from_secs(9)).await;
            assert_eq!((t.wrote().matches('\n').count(), t.wrote().contains("suite"), t.told()), (1, false, (true, 0)));
        }).await
    }
    fn pasted() -> Order { let (to, held) = oneshot::channel(); let _ = to.send(Some(Copied::Text("lien".into()))); Order::Paste(held) }

    /// Copied there an instant before, it isn't on its clipboard yet when it is looked for.
    #[tokio::test(start_paused = true)]
    async fn copied_then_pasted() {
        local(async {
            for (key, waits) in [(0x06, true), (0x1B, true), (0x04, false)] {
                let mut t = Typed::new(|_, _| ());
                t.begins();
                let from = When::now();
                t.hand([Order::Chord(typist::COMMAND, key), pasted()]).await;
                sleep(Duration::from_secs(1)).await;
                assert_eq!(t.asked.get().unwrap() - from >= COPIES, waits);
                let sent: Vec<_> = t.fake.0.borrow().sent.iter().filter(|s| s.2 && s.1 != typist::COMMAND).map(|s| s.1).collect();
                assert_eq!(sent, [key, 0x19]);
            }
        }).await
    }

    /// Typed or pasted in an app, just when the iPhone gets locked: none of it is for that
    /// screen, and what is missing in the app is told.
    #[tokio::test(start_paused = true)]
    async fn nothing_for_the_lock_screen() {
        let ms = Duration::from_millis;
        local(async {
            for locks in (300..1500).step_by(90) {
                let mut t = Typed::new(|s, r| r.locks = Some(s + ms(locks)));
                t.begins();
                let start = When::now();
                t.types("code").await;
                t.hand([Order::Chord(typist::COMMAND, 0x04), pasted()]).await;
                t.types("123456").await;
                // What was let go after that was pressed before.
                assert!(t.fake.0.borrow().sent.iter().all(|s| !s.2 || s.0 < start + ms(locks)), "{locks}");
                assert!(t.told().0, "{locks}");
            }
            // Pasted there, by a hand that didn't see it yet.
            let mut t = Typed::new(|s, r| r.locks = Some(s));
            t.begins();
            t.hand([pasted(), Order::Chord(typist::COMMAND, 0x04)]).await;
            assert_eq!((t.wrote(), t.told().0), (String::new(), true));
        }).await
    }

    /// The finger that sends waits for the last words, but not for ever. It is told when
    /// nothing is left to be typed.
    #[tokio::test(start_paused = true)]
    async fn a_finger_comes_after_what_was_typed() {
        let ms = Duration::from_millis;
        let (tap, home, up) = (Order::Touch(0.9, 0.5), Order::Press(Button::Home), Order::Press(Button::VolumeUp));
        assert_eq!([(&tap, true), (&tap, false), (&home, false), (&up, true), (&Order::Lift(0.9, 0.5), false), (&Order::Key(4, true), true)].map(|(o, comes)| leads(o, comes)), [true, false, true, false, false, false]);
        let mut b = Behind::default();
        assert_eq!([b.turn(true, false), b.turn(false, true), b.turn(true, true)], [Turn::Now, Turn::Now, Turn::Waits]);
        sleep(ms(900)).await;
        assert_eq!([b.turn(true, true), b.turn(true, false), b.turn(true, false)], [Turn::Waits, Turn::Late, Turn::Now]);
        assert_eq!(b.turn(true, true), Turn::Waits);
        sleep(BEHIND).await;
        assert_eq!([b.turn(true, true), b.turn(true, true)], [Turn::Never, Turn::Waits]);
        local(async {
            let mut t = Typed::new(|s, r| r.stops.push((s + ms(230), s + ms(1300))));
            t.begins();
            t.types("abc").await;
            let rests = |t: &Typed| std::mem::take(&mut t.fake.0.borrow_mut().rests) > 0;
            assert!(rests(&t));
            sleep(ms(500)).await;
            assert_eq!((t.wrote(), rests(&t)), ("ab".into(), false));
            sleep(ms(500)).await;
            assert_eq!((t.wrote(), rests(&t)), ("abc".into(), true));
        }).await
    }

    /// The sizes of its pictures while the real iPhone was woken, recorded in thirteen
    /// openings: before its lock screen leaves, and when it does, by itself or slid up.
    /// Those pictures, one each sixtieth of a second, judged as they come. The first ones
    /// only show how it lights up.
    fn leaps(sizes: &[usize], large: usize) -> Option<usize> {
        let (mut w, start) = (Weights::default(), When::now());
        let at = |i: usize| start + Duration::from_micros(16_667 * i as u64);
        sizes.iter().enumerate().find_map(|(i, s)| { w.add(at(i), *s); w.leapt(start, large).map(|_| i) })
    }

    #[test]
    fn a_lock_screen_that_leaves() {
        // In all of its colours: in the evening, and once from the dark.
        for (sizes, leaves) in [
            (&[38909, 52343, 49346, 47608, 55275, 41958, 113080, 111242, 74896][..], 6),
            (&[59164, 58275, 55481, 41418, 50862, 78203, 61951, 48911], 5),
            (&[47402, 64761, 44747, 45228, 41124, 38546, 41506, 47390, 86826, 65446], 8),
            (&[22417, 17050, 13958, 10938, 13299, 10831, 75547, 75877, 59883], 6),
            // In the morning, two seconds late: it was taken for deaf.
            (&[11242, 12614, 12806, 12675, 62610, 452918, 291176], 4),
        ] { assert_eq!(leaps(sizes, 30_000), Some(leaves)) }
        // Then it had only lit up: that was taken for the lock screen going, and the passcode went nowhere.
        assert_eq!(leaps(&LIT, 30_000), None);
        // As all iPhones give it: by itself, and slid up.
        for (sizes, leaves) in [
            (&[10620, 9143, 9165, 9283, 8752, 6699, 20853, 49265, 41447][..], 6),
            (&[11617, 8313, 10549, 8205, 7630, 11895, 8704, 35793, 17291], 7),
            (&[1488, 1707, 2009, 2373, 2345, 5177, 35470, 18727], 6),
            (&[1110, 1056, 1015, 1041, 978, 7020, 14083, 5134, 96895], 6),
            (&[12140, 15569, 10254, 10023, 10726, 7371, 9914, 38723, 20775], 7),
            (&[2692, 2272, 2435, 3321, 2815, 2399, 7716, 38930, 25231], 7),
        ] { assert_eq!(leaps(sizes, 10_000), Some(leaves)) }
        // Both once more on the passcode's own screen: it stays there.
        assert_eq!(leaps(&[2186, 2151, 2060, 1977, 1850, 1790, 1828, 1947, 2076, 2094, 1940, 1961, 2157, 2185, 2282, 2105, 1944, 1665, 2187, 1953, 1618, 1321, 962, 826, 880, 819, 1191, 1107, 1151, 920, 828, 917, 623, 575], 10_000), None);
        // The digits: heard, not at all, and what moves by itself on the lock screen.
        let dots = |before: &[usize], after: &[usize]| {
            let (mut w, start) = (Weights::default(), When::now());
            let at = |i: usize| start + Duration::from_micros(16_667 * i as u64);
            for (i, s) in before.iter().chain(after).enumerate() { w.add(at(i), *s) }
            w.dots(at(before.len()) - Duration::from_millis(60), 30_000)
        };
        let still = [6486, 6554, 6556, 6691, 6571, 6327, 5937, 5991, 5787, 5308, 5247];
        assert!(dots(&still, &[4972, 5293, 5305, 4963, 6853, 18356, 5058, 6881, 5273, 8877]));
        assert!(!dots(&still, &[4972, 5293, 5305, 4963, 6853, 18356, 5058, 6881, 5273]));
        assert!(!dots(&[10807, 11878, 10807, 11878, 10807], &[11878, 10807, 28343, 11920, 12264, 11894, 12764, 12965]));
        assert!(!dots(&[11242, 12614, 12806, 12675], &[62610, 452918, 291176, 144441, 59026]));
    }

    /// How that iPhone's pictures weigh in all of their colours, one each sixtieth of a second: as it
    /// lights up, as its lock screen leaves in two different ways, and as it opens.
    const LIT: [usize; 70] = [7268, 5607, 6260, 8047, 9972, 10565, 13397, 17560, 18743, 22433, 24715, 24816, 31704, 37871, 40500, 51350, 45229, 45464, 41852, 40418, 40730, 38230, 36446, 36401, 41161, 31716, 29825, 30302, 27626, 28778, 28216, 25621, 24966, 25125, 22946, 22148, 20911, 20832, 22268, 20619, 18769, 20135, 19303, 18686, 17106, 17542, 16289, 16629, 16463, 16392, 16654, 15196, 15888, 15346, 14797, 14202, 13480, 14281, 13624, 12226, 20004, 17400, 15000, 12900, 12700, 11400, 12300, 11000, 12000, 10900];
    const LEFT: [&[usize]; 2] = [
        &[75547, 75877, 59883, 55229, 53660, 51171, 43670, 45937, 44987, 31839, 26155, 18269, 15993, 11523, 11210, 9224, 6899, 6528, 6472, 5922, 5878, 6039, 5684, 5251, 4783, 5644, 5736, 5981, 5907, 6164, 9392, 6590, 6297],
        &[62610, 452918, 291176, 144441, 59026, 19716, 21195, 24763, 27651, 30094, 34878, 12783, 13703, 15508, 17116, 15411, 17155, 25690, 86689, 71549, 67007, 63357, 57182, 50178, 48381, 47207, 32911, 31534, 25780, 22575, 22887, 17700, 15309, 13625, 12288, 10639, 9685, 9449],
    ];
    const DOTS: [usize; 18] = [18356, 5058, 6881, 5273, 8877, 7965, 10447, 12875, 10648, 10439, 13392, 11317, 13762, 11346, 12882, 9319, 11250, 8492];
    const OPENS: [usize; 9] = [23218, 23627, 20810, 19504, 25016, 69889, 124132, 113291, 92047];

    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Shows { Dark, Lit, Keys, Open }
    #[derive(Clone, Copy, PartialEq)]
    enum Does { Press, Slide, Digit, Back }
    /// An iPhone on paper. What is done before `hears` it only notices then, all at once, and
    /// `misses` tells how much of the first try it never does: nothing, its finger, or all.
    #[derive(Clone, Copy, Debug)]
    struct Case { colours: bool, dark: bool, way: usize, hears: u64, misses: usize, right: bool, face: Option<u64> }
    struct Paper { case: Case, start: When, shows: Shows, since: When, waits: Vec<(When, Does)>, done: usize, leaves: Option<When>, dots: usize, dot: Option<When>, ends: Option<When>, told: Option<When>, wrong: usize, elsewhere: usize }
    impl Paper {
        fn new(case: Case) -> Self { let now = When::now(); Paper { case, start: now, shows: if case.dark { Shows::Dark } else { Shows::Lit }, since: now, waits: Vec::new(), done: 0, leaves: None, dots: 0, dot: None, ends: None, told: None, wrong: 0, elsewhere: 0 } }
        fn does(&mut self, what: Does) {
            // The first try is a press and a slide.
            self.done += matches!(what, Does::Press | Does::Slide) as usize;
            if self.done <= 2 && matches!((what, self.case.misses), (Does::Slide, 1..) | (Does::Press, 2)) { return }
            self.waits.push((When::now(), what));
        }
        fn show(&mut self, what: Shows, now: When) { (self.shows, self.since) = (what, now) }
        /// One more picture: what it weighs.
        fn turns(&mut self, now: When) -> usize {
            let ms = Duration::from_millis;
            let face = self.case.face.is_some_and(|f| now >= self.start + ms(f));
            if now >= self.start + ms(self.case.hears) {
                for (_, what) in std::mem::take(&mut self.waits) {
                    match (self.shows, what) {
                        (Shows::Dark, Does::Press) => self.show(Shows::Lit, now),
                        (Shows::Lit, Does::Press) => { self.leaves.get_or_insert(now + ms(440)); }
                        (Shows::Lit, Does::Slide) => self.leaves = Some(now),
                        // It hears nothing before it has settled.
                        (Shows::Keys, Does::Digit) if now > self.since + ms(500) => { self.dots += 1; self.dot = Some(now + ms(150)); if self.dots == 6 { self.ends = Some(now + ms(350)) } }
                        (Shows::Keys, Does::Back) => { self.dots = self.dots.saturating_sub(1); }
                        (Shows::Open, Does::Digit | Does::Back) => self.elsewhere += 1,
                        _ => {}
                    }
                }
            }
            if self.leaves.is_some_and(|l| l <= now) { self.leaves = None; self.show(if face { Shows::Open } else { Shows::Keys }, now) }
            if self.shows == Shows::Keys && face { self.show(Shows::Open, now) }
            if self.ends.is_some_and(|e| e <= now) { (self.ends, self.dots) = (None, 0); if self.case.right { self.show(Shows::Open, now) } else { self.wrong += 1; self.dot = Some(now) } }
            if self.shows == Shows::Open { self.told.get_or_insert(now + ms(250)); }
            let i = (now - self.since).as_millis() as usize * 60 / 1000;
            let size = match self.shows {
                Shows::Dark => 1028 + i * 911 % 3000,
                Shows::Lit => *LIT.get(i).unwrap_or(&[10807, 11878][i % 2]),
                Shows::Keys => match self.dot {
                    Some(d) if now >= d && now < d + ms(300) => DOTS[((now - d).as_millis() as usize * 60 / 1000).min(17)],
                    _ => *LEFT[self.case.way].get(i).unwrap_or(&(5247 + i * 577 % 1444)),
                },
                Shows::Open => *OPENS.get(i).unwrap_or(&60_000),
            };
            if self.case.colours { size } else { size / 3 }
        }
    }
    /// Wakes it, and types its passcode. Whether it was heard, when that was known, how often it was typed, and how it is then.
    async fn tried(case: Case) -> (Option<bool>, u64, usize, Paper) {
        let ms = Duration::from_millis;
        let (want, paper, typed) = (Want::new(), std::rc::Rc::new(std::cell::RefCell::new(Paper::new(case))), std::cell::Cell::new(0));
        want.locked.store(true, Relaxed);
        want.silent.store(case.colours, Relaxed);
        let (start, its) = (When::now(), paper.clone());
        let wakes = async || brought(&want, async || {
            sleep(ms(90)).await; its.borrow_mut().does(Does::Press);
            sleep(ms(450)).await;
            if want.waits() { sleep(ms(200)).await; its.borrow_mut().does(Does::Slide) }
            Ok(())
        }).await;
        let keys = async |what: Does, each: u64| { for _ in 0..6 { if !want.waits() { break } its.borrow_mut().does(what); sleep(ms(each)).await } Ok(()) };
        let all = async {
            wakes().await.unwrap();
            // The keyring gives it.
            sleep(ms(10)).await;
            if !want.waits() { return None }
            Some(opens(&want, async || { typed.set(typed.get() + 1); keys(Does::Digit, 35).await }, async || keys(Does::Back, 20).await, async || wakes().await).await.unwrap())
        };
        let mut tick = tokio::time::interval(Duration::from_micros(16_667));
        let mut all = std::pin::pin!(all);
        let mut asked = None::<When>;
        let heard = loop {
            tokio::select! {
                h = &mut all => break h,
                now = tick.tick() => {
                    let size = paper.borrow_mut().turns(now);
                    want.weighs.lock().unwrap().add(now, size);
                    if paper.borrow().told.is_some_and(|t| t <= now) { want.locked.store(false, Relaxed) }
                    // Asked, it answers before it tells by itself.
                    if asked.is_some_and(|a| a <= now) { asked = None; if paper.borrow().shows == Shows::Open { want.locked.store(false, Relaxed) } }
                }
                _ = want.doubt.notified() => asked = Some(When::now() + ms(70)),
            }
        };
        let took = start.elapsed().as_millis() as u64;
        // It goes on by itself for a while.
        let until = When::now() + ms(1500);
        while When::now() < until { tick.tick().await; paper.borrow_mut().turns(When::now()); }
        let paper = paper.replace(Paper::new(case));
        (heard, took, typed.get(), paper)
    }

    /// Whatever it misses and however late it is, it opens, or is told that it didn't hear.
    #[tokio::test(start_paused = true)]
    async fn an_iphone_that_is_late_or_misses_something_opens_all_the_same() {
        let (mut n, mut twice) = (0, 0);
        for colours in [true, false] { for dark in [true, false] { for way in [0, 1] { for hears in [0, 300, 700, 1100, 1500, 2100, 2600, 3500, 5000] { for misses in 0..3 { for right in [true, false] {
            let case = Case { colours, dark, way, hears, misses, right, face: None };
            let (heard, took, typed, p) = tried(case).await;
            n += 1; twice += (typed > 1) as usize;
            // As fast as ever when all goes well.
            if hears == 0 && misses == 0 && !dark { assert!((typed, took) <= (1, 2000), "{case:?}: typed {typed} times in {took} ms") }
            assert!(typed <= 2 && p.elsewhere == 0, "{case:?}: typed {typed} times, {} keys elsewhere", p.elsewhere);
            if right { assert!(p.shows == Shows::Open && heard == Some(true) && took < 3400 + hears, "{case:?}: {:?}, heard {heard:?} after {took} ms, typed {typed} times", p.shows) }
            else { assert!(p.wrong == 1 && heard == Some(true), "{case:?}: wrong {} times, heard {heard:?}", p.wrong) }
        } } } } } }
        println!("{n} iPhones, {twice} told twice");
    }

    /// A face opens it at any moment: nothing is typed elsewhere, but for what was on its way.
    #[tokio::test(start_paused = true)]
    async fn a_face_is_faster() {
        let (mut elsewhere, mut worst) = (0, 0);
        for face in (0..3000).step_by(20) { for hears in [0, 1500] { for dark in [true, false] {
            let (_, _, typed, p) = tried(Case { colours: true, dark, way: 0, hears, misses: 0, right: true, face: Some(face) }).await;
            assert!(p.shows == Shows::Open && p.wrong == 0 && typed <= 2);
            elsewhere += (p.elsewhere > 0) as usize; worst = worst.max(p.elsewhere);
        } } }
        println!("keys elsewhere in {elsewhere} of 600, {worst} at the most");
    }

    /// Closed, or called, while it is woken or told its passcode: that ends at once.
    #[tokio::test(start_paused = true)]
    async fn nothing_goes_on_once_it_is_left() {
        let ms = Duration::from_millis;
        for after in (0..9000).step_by(130) {
            let (want, typed) = (Want::new(), std::cell::Cell::new(0));
            want.locked.store(true, Relaxed);
            let all = async {
                let wakes = async || brought(&want, async || { sleep(ms(740)).await; Ok(()) }).await;
                wakes().await.unwrap();
                opens(&want, async || { typed.set(typed.get() + want.waits() as usize); sleep(ms(210)).await; Ok(()) }, async || Ok(()), async || wakes().await).await.unwrap()
            };
            let (start, left) = (When::now(), async { sleep(ms(after)).await; if after % 260 == 0 { want.leaving.store(true, Relaxed) } else { want.calls(Call::Rings) } });
            let (heard, ()) = tokio::join!(all, left);
            assert!(typed.get() <= 2 && (heard || after > 7000) && start.elapsed() < ms(after.min(8000) + 1000), "{after}: {:?}", start.elapsed());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn its_list_isn_t_its_lock_screen() {
        let (show, mut shown) = unbounded_channel();
        let (is, doubt) = (std::cell::Cell::new(None), Notify::new());
        let (told, asked) = (std::cell::RefCell::new(Vec::new()), std::cell::Cell::new(0));
        let play = async {
            let said = async |after: u64| { sleep(Duration::from_millis(after)).await; std::mem::take(&mut *told.borrow_mut()) };
            // Locked at first: nothing needs to be asked, and it doesn't wait.
            show.send(true).unwrap();
            assert_eq!((said(1).await, asked.get()), (vec![(true, false)], 0));
            show.send(false).unwrap();
            assert_eq!((said(1).await, asked.get()), (vec![(false, false)], 0));
            // Its list, for a while. It isn't asked all the time.
            is.set(Some(false));
            show.send(true).unwrap();
            assert_eq!(said(20_000).await, [(false, true)]);
            assert!(asked.get() < 18, "{}", asked.get());
            show.send(false).unwrap();
            assert_eq!(said(5000).await, [(false, false)]);
            // Locked with its list in front, then opened.
            show.send(true).unwrap();
            assert_eq!(said(9000).await, [(false, true)]);
            is.set(Some(true));
            assert_eq!(said(1600).await, [(true, false)]);
            let n = asked.get();
            show.send(false).unwrap();
            assert_eq!((said(9000).await, asked.get()), (vec![(false, false)], n));
            // By its button: iOS may need a moment to know it. Or it doesn't tell.
            is.set(Some(false));
            show.send(true).unwrap();
            said(100).await;
            is.set(Some(true));
            assert_eq!(said(200).await, [(true, false)]);
            show.send(false).unwrap();
            said(10).await;
            is.set(None);
            show.send(true).unwrap();
            assert_eq!(said(1).await, [(true, false)]);
            drop(show);
        };
        tokio::join!(locks(async || shown.recv().await, async || { asked.set(asked.get() + 1); is.get() }, &doubt, |l, o| { told.borrow_mut().push((l, o)); true }), play);
    }
    /// What is known, whether the lock screen shows, whether it is the end, and
    /// what is in front, if that is looked at.
    #[tokio::test]
    async fn nobody_is_cut_off() {
        let (seen, not) = (Some(true), Some(false));
        for (call, locked, leaving, front, busy, looks) in [
            // As it opens: the passcode waits only for a call that is there.
            (Call::None, true, false, seen, false, false), (Call::Rings, true, false, not, true, false),
            (Call::Taken, true, false, seen, true, true), (Call::Taken, true, false, not, false, true), (Call::Taken, true, false, None, false, true),
            // As it closes: in doubt, the side button isn't pressed.
            (Call::None, false, true, not, false, true), (Call::None, false, true, None, false, true), (Call::None, false, true, seen, true, true),
            (Call::Rings, false, true, not, true, false), (Call::Taken, false, true, not, true, false),
            (Call::Taken, true, true, not, false, true), (Call::Taken, true, true, None, true, true), (Call::Taken, true, true, seen, true, true),
        ] {
            let mut looked = false;
            assert_eq!(on_the_phone(call, locked, leaving, async || { looked = true; front }).await, busy, "{call:?} {locked} {leaving} {front:?}");
            assert_eq!(looked, looks, "{call:?} {locked} {leaving} {front:?}");
        }
    }
    fn told(f: &[TouchscreenContact]) -> Vec<(u8, bool, u16)> { f.iter().map(|c| (c.identity, c.touching, c.y)).collect() }
    /// The network got too slow: a second after which that is known, of a minute at
    /// sixty pictures a second, each so many milliseconds late.
    fn known(late: impl Fn(u64) -> u64) -> Option<u64> {
        let (zero, mut before, mut l) = (When::now(), 0, Late::default());
        // None overtakes the one before.
        (0..3600u64).find(|i| { before = (i * 1000 / 60 + 9 + late(*i)).max(before); l.add(77 + 400 * *i as u32, zero + Duration::from_millis(before), 0, Duration::ZERO, LARGE) }).map(|i| i / 60)
    }

    #[test]
    fn a_slow_network_is_told_from_one_that_hiccups() {
        // Good, and as bad as it gets with what the others give: 98 ms at the most.
        assert_eq!(known(|i| i * 37 % 45), None);
        assert_eq!(known(|i| if i / 60 % 4 == 1 { 98 } else { i * 37 % 45 }), None);
        // Held up once, for three seconds.
        assert_eq!(known(|i| if i >= 1200 && i < 1380 { (1380 - i) * 1000 / 60 } else { i % 9 }), None);
        // Too late for a third of the time, from the thirtieth second on.
        assert_eq!(known(|i| if i >= 1800 && i / 20 % 3 == 0 { 300 } else { i % 9 }).map(|s| (32..36).contains(&s)), Some(true));
        // Half a second of them twice in a minute is nothing to change anything for.
        assert_eq!(known(|i| if i % 1800 >= 1770 { 400 } else { i % 9 }), None);
    }

    /// Large pictures through a network that passes so many kbit/s: each waits for the one
    /// before. After how many of them that is known to be too slow.
    #[test]
    fn large_ones_that_crawl_tell_it_at_once() {
        let known = |kbits: u64, size: u64, every: u64| {
            let (zero, mut free, mut l) = (When::now(), Duration::ZERO, Late::default());
            (0..3600u64).find(|&i| {
                let (from, takes) = (Duration::from_micros(i * 1_000_000 / 60).max(free), Duration::from_micros(size * 8000 / kbits));
                let large = i % every == 0;
                free = from + if large { takes } else { Duration::from_micros(300) };
                l.add(400 * i as u32, zero + free, if large { size as usize } else { 2000 }, if large { takes } else { Duration::from_micros(300) }, LARGE)
            })
        };
        // As it was measured, at its best and at its worst: 90 KB sixty times a second is too
        // much for the second, and one in four of them is not.
        assert_eq!(known(150_000, 90_000, 1), None);
        assert_eq!(known(150_000, 270_000, 2), None);
        assert!(known(24_000, 90_000, 1).is_some_and(|n| (11..30).contains(&n)), "{:?}", known(24_000, 90_000, 1));
        assert!(known(24_000, 150_000, 3).is_some_and(|n| (33..90).contains(&n)), "{:?}", known(24_000, 150_000, 3));
        // Three a second are only late by themselves: nothing stutters.
        assert_eq!(known(24_000, 150_000, 20), None);
        // A modest network that keeps up is left alone, and so are small ones on a slow one.
        assert_eq!(known(40_000, 40_000, 1), None);
        assert_eq!(known(24_000, 20_000, 1), None);
    }

    /// Whoever only looks, on a network that passes so many kbit/s: when the finest
    /// picture is asked for again, and how many whole ones were until then.
    async fn comes_back(t: &mut Turns, want: &Want, kbits: u32, most: u64) -> (Option<u64>, usize) {
        let (zero, mut asked) = (When::now(), 0);
        while let Some(at) = t.next(zero, false) {
            if at > zero + Duration::from_secs(most) { break }
            sleep_until(at).await;
            if let Some(finest) = t.due(want, false) { assert!(finest); return (Some(zero.elapsed().as_secs()), asked) }
            if want.whole.swap(false, Relaxed) { asked += 1; want.speed.store(kbits, Relaxed) }
        }
        (None, asked)
    }
    #[test]
    fn it_comes_in_the_size_it_is_shown_in() {
        // In whole pairs; and as large as the screen when nothing else is said.
        for (fits, size) in [((678, 1474), Some((678, 1474))), ((677, 1471), Some((678, 1472))), ((0, 0), None)] { assert_eq!(small(fits), size) }
        // It stands still for a moment when it changes: a few pixels aren't worth that.
        for (a, b, other) in [(Some((678, 1474)), Some((678, 1474)), false), (Some((678, 1474)), Some((684, 1486)), false), (Some((678, 1474)), Some((700, 1522)), true), (Some((678, 1474)), Some((640, 1390)), true), (None, None, false), (None, Some((678, 1474)), true), (Some((678, 1474)), None, true)] {
            assert_eq!((differs(a, b), differs(b, a)), (other, other), "{a:?} {b:?}");
        }
        // As it answers: somewhere inside, and not always.
        let list = |all: &[(&str, plist::Value)]| plist::Value::Dictionary(all.iter().map(|(k, v)| (k.to_string(), v.clone())).collect());
        let (w, h) = (("CustomWidth", 688.into()), ("CustomHeight", 1488.into()));
        assert_eq!(sized(&list(&[("a", 1.into()), ("b", plist::Value::Array(vec![list(&[w.clone(), h.clone()])]))])), Some((688, 1488)));
        for v in [list(&[w.clone()]), list(&[w, ("CustomHeight", 0.into())]), 3.into()] { assert_eq!(sized(&v), None) }
    }
    #[tokio::test(start_paused = true)]
    async fn the_finest_picture_comes_back() {
        let want = Want::new();
        want.calm.store(true, Relaxed);
        let mut t = Turns::new(None);
        assert!(t.next(When::now(), false).is_none(), "all is well");
        // The usual one takes its place at the first short pause. Then it is twice as long
        // each time before it comes back.
        for wait in [60, 120, 240] {
            t.slow = true;
            let busy = When::now();
            assert_eq!((t.next(busy, false), t.due(&want, false)), (Some(busy + PAUSE), Some(false)));
            t.came(false);
            assert_eq!(comes_back(&mut t, &want, 150_000, 600).await, (Some(wait), 1));
            t.came(true);
            assert!(t.next(When::now(), false).is_none());
        }
        // All went well for more than ten minutes.
        sleep(Duration::from_secs(601)).await;
        t.slow = true;
        t.came(false);
        assert_eq!(t.next(When::now(), false), Some(When::now() + BACK));
        // The network is still slow: a whole picture every half minute, and nothing else.
        assert!(matches!(comes_back(&mut t, &want, 24_000, 600).await, (None, 15..=20)));
        // Something moves, or somebody calls: it isn't disturbed.
        want.calm.store(false, Relaxed);
        assert_eq!(comes_back(&mut t, &want, 150_000, 600).await, (None, 0));
        want.calm.store(true, Relaxed);
        want.calls(Call::Rings);
        assert_eq!(comes_back(&mut t, &want, 150_000, 600).await, (None, 0));
        // Nothing tells when the call that was answered ends.
        want.calls(Call::Taken);
        assert!(comes_back(&mut t, &want, 150_000, 600).await.0.is_some_and(|s| s < 5));
        // Begun with the usual one, because it had just been too slow: it stays as long as
        // it would have, and twice as long after the next time.
        let mut t = Turns::new(Some(2 * BACK));
        assert_eq!(comes_back(&mut t, &want, 150_000, 600).await, (Some(120), 1));
        t.came(false);
        assert_eq!(comes_back(&mut t, &want, 150_000, 600).await, (Some(240), 1));
        // What was measured before somebody did something is measured again.
        t.came(false);
        sleep_until(t.next(When::now(), false).unwrap()).await;
        assert!(t.due(&want, false).is_none() && t.looked && want.whole.swap(false, Relaxed));
        t.looked = false;
        assert_eq!(comes_back(&mut t, &want, 150_000, 600).await, (Some(2), 1));
        // The window was made larger or smaller: the same one again, in that size, once nobody
        // does anything for a moment. Whether it was the finest is for what comes to tell.
        let (mut t, busy) = (Turns::new(None), When::now());
        assert!(t.next(busy, false).is_none());
        for finest in [true, false] {
            want.silent.store(finest, Relaxed);
            assert_eq!((t.next(busy, true), t.due(&want, true)), (Some(busy + REST / 2), Some(finest)));
        }
        // Not before the network, which can't wait.
        t.slow = true;
        assert_eq!((t.next(busy, true), t.due(&want, true)), (Some(busy + PAUSE), Some(false)));
        // Somebody does something all the time.
        let t = Turns { back: Some(When::now()), ..Turns::new(Some(BACK)) };
        sleep(Duration::from_secs(5)).await;
        assert_eq!(t.next(When::now(), false), Some(When::now() + REST));
    }

    /// Both ends of a tunnel.
    fn ends() -> [AdapterHandle; 2] {
        let (ours, its) = tokio::io::duplex(4 << 20);
        let ip = |n: u16| std::net::IpAddr::from([0xfd00, 0, 0, 0, 0, 0, 0, n]);
        [idevice::tcp::adapter::Adapter::new(Box::new(ours), ip(1), ip(2)), idevice::tcp::adapter::Adapter::new(Box::new(its), ip(2), ip(1))].map(|a| a.to_async_handle())
    }

    /// The iPhone's end of a tunnel, that sends one stream of pictures: to which port,
    /// under which name, and where its count of packets begins.
    struct Sends { from: UdpSocketHandle, to: u16, name: u32, number: u16 }
    impl Sends {
        /// Cut as it does: what is too long for a packet goes in several.
        async fn picture(&mut self, picture: &[u8], stamp: u32) { self.passes(picture, stamp, u32::MAX, 0..0).await }
        /// Some of its packets never come. The headers are its first three, when it has any.
        async fn damaged(&mut self, picture: &[u8], stamp: u32, lost: std::ops::Range<usize>) { self.passes(picture, stamp, u32::MAX, lost).await }
        /// On a network that passes so many kbit/s.
        async fn slowly(&mut self, picture: &[u8], stamp: u32, kbits: u32) { self.passes(picture, stamp, kbits, 0..0).await }
        async fn passes(&mut self, picture: &[u8], stamp: u32, kbits: u32, lost: std::ops::Range<usize>) {
            let (mut parts, from, mut owed) = (Vec::<Vec<u8>>::new(), When::now(), Duration::ZERO);
            for nal in picture.split(|_| false).flat_map(|p| { let at: Vec<usize> = (0..p.len() - 3).filter(|&i| p[i..i + 3] == [0, 0, 1]).collect(); at.iter().enumerate().map(|(k, &i)| p[i + 3..at.get(k + 1).map_or(p.len(), |e| e - 1)].to_vec()).collect::<Vec<_>>() }) {
                if nal.len() <= 1100 { parts.push(nal); continue }
                let (kind, all) = (nal[0] >> 1 & 63, nal[2..].chunks(1100).collect::<Vec<_>>());
                for (k, c) in all.iter().enumerate() { parts.push([&[nal[0] & 0x81 | 49 << 1, nal[1], kind | if k == 0 { 0x80 } else { 0 } | if k + 1 == all.len() { 0x40 } else { 0 }][..], c].concat()) }
            }
            for (k, p) in parts.iter().enumerate() {
                let head = [&[0x80, 100 | if k + 1 == parts.len() { 0x80 } else { 0 }][..], &self.number.to_be_bytes(), &stamp.to_be_bytes(), &self.name.to_be_bytes(), p].concat();
                self.number = self.number.wrapping_add(1);
                if kbits < u32::MAX && k > 0 { owed += Duration::from_nanos(head.len() as u64 * 8_000_000 / kbits as u64); sleep_until(from + owed).await }
                if lost.contains(&k) { continue }
                self.from.send_to(self.to, head).await.unwrap();
            }
        }
        /// What it was told since: the pictures answered for, how many reports of how
        /// they come, and how often a whole one was asked for.
        async fn told(&self) -> (Vec<u32>, usize, usize) {
            let mut t = (Vec::new(), 0, 0);
            while let Ok(Ok(d)) = timeout(Duration::from_millis(1), self.from.recv()).await {
                let word = |i: usize| u32::from_be_bytes(d.data[i..i + 4].try_into().unwrap());
                // Several may come in one: a whole picture is asked for in two ways at once.
                let (mut at, mut asks) = (0, false);
                while at + 4 <= d.data.len() {
                    match d.data[at + 1] { 204 if word(at + 8) == 5 => t.0.push(word(at + 12)), 204 => t.1 += 1, 206 => asks = true, _ => {} }
                    at += 4 + 4 * (word(at) & 0xffff) as usize;
                }
                t.2 += asks as usize;
            }
            t
        }
    }

    /// Nothing moves for a while, then a small one comes alone, as when a cursor
    /// blinks, then a page glides: on a network that is never late, all is well.
    #[tokio::test(start_paused = true)]
    async fn a_rest_is_no_slow_network() {
        let [ours, its] = ends();
        let (video, comes_to) = watch::channel(Arc::new(ours.bind_udp(0).await.unwrap()));
        let (audio, want, (to, _from)) = (Arc::new(ours.bind_udp(0).await.unwrap()), Arc::new(Want::new()), crate::coded::way());
        want.silent.store(true, Relaxed);
        let film = crate::hevc::tests::film();
        let small = film.iter().min_by_key(|p| p.len()).unwrap();
        assert!(small.len() < 1000, "one packet: {}", small.len());
        let all = async {
            let mut a = Sends { from: its.bind_udp(50001).await.unwrap(), to: video.borrow().local_port(), name: 7, number: 1 };
            let zero = When::now();
            for rest in [60u32, 100, 200, 77] {
                let from = (zero.elapsed().as_millis() as u32 * 60).div_ceil(1000);
                for n in (0..90).chain([90 + rest]).chain(91 + rest..500 + rest) {
                    sleep_until(zero + Duration::from_micros((from + n) as u64 * 1_000_000 / 60)).await;
                    a.picture(if n == 90 + rest { small } else { &film[n as usize % film.len()] }, 400 * (from + n)).await;
                    assert!(timeout(Duration::ZERO, want.slow.notified()).await.is_err(), "too slow, {n} after a rest of {rest}");
                }
            }
        };
        let (say, _said) = unbounded_channel();
        tokio::select! { _ = receive(comes_to, audio, 5, to, want.clone(), say, |_| false, Needed(Arc::new(Notify::new()))) => panic!("it ended"), _ = all => {} }
    }

    /// Large pictures on a fast network, then on one that crawls: that is known within two
    /// seconds, with how fast it is, and whether anything moves.
    #[tokio::test(start_paused = true)]
    async fn a_network_that_crawls_is_noticed() {
        let [ours, its] = ends();
        let (video, comes_to) = watch::channel(Arc::new(ours.bind_udp(0).await.unwrap()));
        let (audio, want, (to, _from)) = (Arc::new(ours.bind_udp(0).await.unwrap()), Arc::new(Want::new()), crate::coded::way());
        want.silent.store(true, Relaxed);
        let film = crate::hevc::tests::film();
        let large = [&[0, 0, 0, 1, 2, 1][..], &[0x55; 90_000]].concat();
        let all = async {
            let mut a = Sends { from: its.bind_udp(50001).await.unwrap(), to: video.borrow().local_port(), name: 7, number: 1 };
            let zero = When::now();
            for n in 0..1200u32 {
                sleep_until(zero + Duration::from_micros(n as u64 * 1_000_000 / 60)).await;
                a.slowly(if n == 0 { &film[0] } else { &large }, 400 * n, if n < 600 { 150_000 } else { 24_000 }).await;
                let slow = timeout(Duration::ZERO, want.slow.notified()).await.is_ok();
                assert!(!slow || n >= 600, "too slow at {n}");
                if n == 599 { assert!((100_000..200_000).contains(&want.speed.load(Relaxed)) && !want.calm.load(Relaxed), "{}", want.speed.load(Relaxed)) }
                if slow { assert!(n < 720 && (15_000..32_000).contains(&want.speed.load(Relaxed)), "{n} {}", want.speed.load(Relaxed)); break }
                assert!(n < 1199, "never known");
            }
            sleep(Duration::from_millis(1200)).await;
            assert!(want.calm.load(Relaxed), "nothing moves any more");
        };
        let (say, _said) = unbounded_channel();
        tokio::select! { _ = receive(comes_to, audio, 5, to, want.clone(), say, |_| false, Needed(Arc::new(Notify::new()))) => panic!("it ended"), _ = all => {} }
    }

    /// The sound goes on with another picture, or stops when it comes: only then it has to
    /// be asked for again.
    #[tokio::test(start_paused = true)]
    async fn sound_that_went_with_its_picture() {
        for (until, another, again) in [(800u64, Some(400u64), false), (410, Some(400), true), (300, Some(400), true), (300, None, false), (0, Some(400), false)] {
            let [ours, its] = ends();
            let (sock, from, want, (say, mut said)) = (ours.bind_udp(0).await.unwrap(), its.bind_udp(50000).await.unwrap(), Want::new(), unbounded_channel());
            let zero = When::now();
            let sends = async {
                // A hundred a second, and its number goes round.
                for n in 0..until {
                    from.send_to(sock.local_port(), [&[0x80, 101][..], &(65_500u16.wrapping_add(n as u16)).to_be_bytes(), &(480 * n as u32).to_be_bytes(), &9u32.to_be_bytes(), &[1, 2, 3]].concat()).await.unwrap();
                    if Some(n) == another { want.another.notify_one() }
                    sleep(Duration::from_millis(10)).await;
                }
                if another.is_some_and(|a| a >= until) { want.another.notify_one() }
                sleep(Duration::from_secs(20)).await;
            };
            let ended = tokio::select! { e = hears(&sock, &say, &want) => Some((e, zero.elapsed())), _ = sends => None };
            assert_eq!(ended.is_some_and(|(e, _)| e), again, "{until} {another:?} {ended:?}");
            if let Some((_, after)) = ended { assert!(after < Duration::from_millis(until * 10 + 1500), "{after:?}") }
            assert_eq!(std::iter::from_fn(|| said.try_recv().ok()).filter(|n| matches!(n, News::Sound(_))).count() as u64, until);
            if until > 100 { assert_eq!(*want.heard.lock().unwrap(), (9, 1, 65_500u16.wrapping_add(until as u16 - 1))) }
        }
    }

    /// From the finest picture to the usual one while it goes on, once the network got
    /// too slow: nothing of the first gets into the second.
    #[tokio::test(start_paused = true)]
    async fn it_goes_on_with_another_picture() {
        let [ours, its] = ends();
        let (video, comes_to) = watch::channel(Arc::new(ours.bind_udp(0).await.unwrap()));
        let (audio, want, (to, mut from)) = (Arc::new(ours.bind_udp(0).await.unwrap()), Arc::new(Want::new()), crate::coded::way());
        want.silent.store(true, Relaxed);
        let film = crate::hevc::tests::film();
        let mut here = || std::iter::from_fn(|| from.already()).filter(|c| matches!(c, crate::coded::Coded::Picture(..))).count();
        let all = async {
            let mut a = Sends { from: its.bind_udp(50001).await.unwrap(), to: video.borrow().local_port(), name: 7, number: 65_500 };
            let (zero, mut stamp) = (When::now(), 0);
            // Ten seconds as they should be, then every third one half a second late.
            let mut slow_at = None;
            for n in 0..3600usize {
                let late = if n > 600 && n / 20 % 3 == 0 { 500 } else { 0 };
                sleep_until(zero + Duration::from_millis(n as u64 * 1000 / 60 + late)).await;
                stamp = 400 * n as u32;
                a.picture(&film[n % film.len()], stamp).await;
                if n == 600 { let t = a.told().await; assert!(t.0.contains(&(stamp - 400)) && t.1 > 150 && t.2 == 0, "{} answers, {} reports, {} asked", t.0.len(), t.1, t.2) }
                if timeout(Duration::ZERO, want.slow.notified()).await.is_ok() { slow_at = Some(n / 60); break }
            }
            assert!(slow_at.is_some_and(|s| (13..20).contains(&s)), "{slow_at:?}");
            assert!(want.fits.load(Relaxed) && here() > 600);
            want.whole.store(true, Relaxed);
            want.stirred.notify_one();
            sleep(Duration::from_millis(5)).await;
            assert_eq!(a.told().await.2, 1, "a whole one is asked for");
            // As the session does then.
            want.silent.store(false, Relaxed);
            want.fits.store(false, Relaxed);
            for n in [&want.first, &want.slow] { let _ = timeout(Duration::ZERO, n.notified()).await; }
            // The first one of what was asked for in between comes too late: it isn't the one
            // that is waited for from then on. It only counts once the other one is over.
            sleep(Duration::from_millis(300)).await;
            let mut late = Sends { from: its.bind_udp(50003).await.unwrap(), to: video.borrow().local_port(), name: 9, number: 1 };
            late.picture(&film[0], 0).await;
            sleep(Duration::from_millis(5)).await;
            assert!(want.fits.load(Relaxed));
            video.send_replace(Arc::new(ours.bind_udp(0).await.unwrap()));
            sleep(Duration::from_millis(1)).await;
            assert!(!want.fits.load(Relaxed));
            let mut b = Sends { from: its.bind_udp(50002).await.unwrap(), to: video.borrow().local_port(), name: 8, number: 3 };
            a.told().await;
            here();
            for n in 0..300usize {
                // What the first still had to say goes nowhere.
                if n < 5 { a.picture(&film[1], stamp + 400 * n as u32).await }
                b.picture(&film[n % film.len()], 400 * n as u32).await;
                if n == 0 { timeout(Duration::from_secs(1), async { while !want.fits.load(Relaxed) { want.first.notified().await } }).await.expect("the first one") }
                sleep(Duration::from_millis(16)).await;
            }
            let (one, two) = (a.told().await, b.told().await);
            assert_eq!(one, (vec![], 0, 0), "it is no longer spoken to");
            assert!(two.0.iter().all(|s| s % 400 == 0 && *s < 400 * 300) && two.0.len() > 50 && two.1 > 20, "{two:?}");
            assert_eq!(two.2, 0, "nothing is believed lost");
            assert_eq!(here(), 300);
            assert!(!want.lost.load(Relaxed) && timeout(Duration::ZERO, want.slow.notified()).await.is_err());
        };
        let (say, _said) = unbounded_channel();
        tokio::select! { _ = receive(comes_to, audio, 5, to, want.clone(), say, |_| false, Needed(Arc::new(Notify::new()))) => panic!("it ended"), _ = all => {} }
    }

    /// What `receive` has around it: the iPhone's end, what it is told, and what gets to
    /// the decoder and to the window.
    struct Scene { a: Sends, ends: [AdapterHandle; 2], want: Arc<Want>, video: watch::Sender<Arc<UdpSocketHandle>>, from: crate::coded::Coming, said: UnboundedReceiver<News>, stuck: Arc<AtomicBool>, n: u32, at: When }
    impl Scene {
        /// Plays with it for as long as it takes. Its count goes round soon.
        async fn play(finest: bool, with: impl AsyncFnOnce(&mut Scene)) {
            let [ours, its] = ends();
            let (video, comes_to) = watch::channel(Arc::new(ours.bind_udp(0).await.unwrap()));
            let (audio, want, (to, from), (say, said), stuck) = (Arc::new(ours.bind_udp(0).await.unwrap()), Arc::new(Want::new()), crate::coded::way(), unbounded_channel(), Arc::<AtomicBool>::default());
            want.silent.store(finest, Relaxed);
            let a = Sends { from: its.bind_udp(50001).await.unwrap(), to: video.borrow().local_port(), name: 7, number: 65_500 };
            let mut s = Scene { a, ends: [ours, its], want: want.clone(), video, from, said, stuck: stuck.clone(), n: 0, at: When::now() };
            tokio::select! { _ = receive(comes_to, audio, 5, to, want, say, move |_| stuck.load(Relaxed), Needed(Arc::new(Notify::new()))) => panic!("it ended"), _ = with(&mut s) => {} }
        }
        /// Asked for from the start, it comes to another port, under another name.
        async fn another(&mut self) {
            let sock = Arc::new(self.ends[0].bind_udp(0).await.unwrap());
            self.a = Sends { from: self.ends[1].bind_udp(0).await.unwrap(), to: sock.local_port(), name: self.a.name + 1, number: 3 };
            self.video.send_replace(sock);
        }
        /// The next one, a sixtieth of a second after the one before: a whole one, or one that
        /// builds on it, without some of its packets.
        async fn next(&mut self, whole: bool, lost: std::ops::Range<usize>) {
            let film = crate::hevc::tests::film();
            self.a.damaged(&film[if whole { 0 } else { 1 + self.n as usize % (film.len() - 1) }], 400 * self.n, lost).await;
            self.n += 1;
            self.at = (self.at + Duration::from_micros(16_667)).max(When::now() + Duration::from_millis(5));
            sleep_until(self.at).await;
        }
        async fn some(&mut self, count: u32) { for _ in 0..count { self.next(false, 0..0).await } }
        /// How many got to the decoder since.
        fn here(&mut self) -> usize { std::iter::from_fn(|| self.from.already()).filter(|c| matches!(c, crate::coded::Coded::Picture(..))).count() }
        /// What the window was told since.
        fn lives(&mut self) -> Vec<bool> { std::iter::from_fn(|| self.said.try_recv().ok()).filter_map(|n| if let News::Live(l) = n { Some(l) } else { None }).collect() }
    }

    /// The network is full, and each large picture loses something on its way, while the
    /// small ones pass: that is known, nothing false is shown, and it doesn't last.
    #[tokio::test(start_paused = true)]
    async fn it_never_stays_blind() {
        for finest in [true, false] {
            Scene::play(finest, async |s| {
                s.next(true, 0..0).await;
                s.some(119).await;
                assert_eq!((s.here(), s.lives()), (120, vec![false, true]));
                assert_eq!(s.a.told().await.2, 0);
                // On another workspace, then back: what is on show is old until a whole one comes.
                s.want.watched.store(false, Relaxed);
                s.want.stirred.notify_one();
                sleep(Duration::from_millis(1)).await;
                s.some(120).await;
                assert_eq!((s.here(), s.lives()), (0, vec![false]));
                s.a.told().await;
                s.want.watched.store(true, Relaxed);
                s.want.whole.store(true, Relaxed);
                s.want.stirred.notify_one();
                // None gets here whole.
                let (zero, mut asked, mut gives_up) = (When::now(), Vec::new(), None);
                while zero.elapsed() < Duration::from_secs(20) {
                    let whole = s.a.told().await.2 > 0;
                    if whole { asked.push(zero.elapsed().as_millis() as u64) }
                    s.next(whole, if whole { 4..5 } else { 0..0 }).await;
                    if gives_up.is_none() && timeout(Duration::ZERO, s.want.slow.notified()).await.is_ok() { gives_up = Some(zero.elapsed().as_millis() as u64) }
                }
                assert_eq!((s.here(), s.lives()), (0, vec![]), "nothing false is shown");
                assert!(asked[0] < 20 && asked.len() < 15 && asked.windows(2).all(|w| w[1] - w[0] > 350) && asked.windows(2).last().is_some_and(|w| w[1] - w[0] > 1900), "{asked:?}");
                assert!(gives_up.is_some_and(|g| if finest { (1200..1300).contains(&g) } else { (10_000..10_200).contains(&g) }), "{gives_up:?}");
                // One does at last.
                s.next(true, 0..0).await;
                s.some(59).await;
                assert_eq!((s.here(), s.lives()), (60, vec![true]));
                // As the session does when it gives up: another one is asked for, and begins with
                // a whole one. That one is damaged too, and the next one isn't.
                s.a.told().await;
                s.another().await;
                s.next(true, 4..5).await;
                s.some(30).await;
                assert_eq!((s.here(), s.lives(), s.a.told().await.2), (0, vec![false], 1));
                s.next(true, 0..0).await;
                s.some(59).await;
                assert_eq!((s.here(), s.lives(), s.a.told().await.2), (60, vec![true], 0));
            }).await;
        }
    }

    /// On another workspace while something moves, and back once nothing does any more, when
    /// the iPhone fell silent: what is on show is right, and may be touched at once.
    #[tokio::test(start_paused = true)]
    async fn back_from_another_workspace() {
        let looks = async |s: &mut Scene, watched: bool| { s.want.watched.store(watched, Relaxed); if watched { s.want.whole.store(true, Relaxed) } s.want.stirred.notify_one(); sleep(Duration::from_millis(1)).await };
        for answers in [true, false] {
            Scene::play(true, async |s| {
                s.next(true, 0..0).await;
                s.some(60).await;
                looks(s, false).await;
                assert_eq!((s.here(), s.lives()), (61, vec![false, true]));
                let mut asked = 0;
                for _ in 0..540 { let whole = s.a.told().await.2 > 0; asked += whole as u32; s.next(whole && answers, 0..0).await }
                assert!((4..=5).contains(&asked), "{asked}");
                assert_eq!(s.here(), if answers { asked as usize } else { 0 });
                sleep(Duration::from_secs(5)).await;
                assert_eq!(s.lives(), if answers { vec![false, true, false, true, false, true, false, true, false, true] } else { vec![false] });
                s.a.told().await;
                looks(s, true).await;
                sleep(Duration::from_secs(3)).await;
                let (lives, slow, asked) = (s.lives(), timeout(Duration::ZERO, s.want.slow.notified()).await.is_ok(), s.a.told().await.2);
                assert_eq!((lives, slow, asked), if answers { (vec![], false, 1) } else { (vec![], true, 4) });
                // Something moves: nothing can be built on what is there, but a whole one comes
                // so soon that nobody is told. Its clock went on.
                s.n += 60 * 8;
                s.some(2).await;
                assert_eq!((s.here(), s.a.told().await.2), (0, answers as usize));
                s.next(true, 0..0).await;
                s.some(20).await;
                assert_eq!((s.here(), s.lives()), (21, if answers { vec![] } else { vec![true] }));
            }).await;
        }
    }

    /// Something gets lost, here and there: what builds on it isn't shown, nor answered for,
    /// and a whole one is asked for at once.
    #[tokio::test(start_paused = true)]
    async fn what_builds_on_a_lost_one_is_not_shown() {
        // How many get lost at once, and whether the count goes round meanwhile.
        for (lost, before) in [(1u32, 119), (1, 10), (5, 119), (40, 30)] {
            Scene::play(true, async |s| {
                s.next(true, 0..0).await;
                s.some(before).await;
                s.a.told().await;
                assert_eq!((s.here(), s.lives()), (before as usize + 1, vec![false, true]));
                for _ in 0..lost { s.next(false, 0..99).await }
                assert_eq!(s.a.told().await.2, 0, "nobody can know yet");
                let from = 400 * s.n;
                s.some(1).await;
                let told = s.a.told().await;
                assert!(told.2 == 1 && told.0.iter().all(|t| *t < from), "{told:?}");
                // It takes three of them until the whole one is there: too short for anybody to be told.
                s.some(2).await;
                assert_eq!(s.here(), 0);
                s.next(true, 0..0).await;
                s.some(20).await;
                let told = s.a.told().await;
                assert!(told.2 == 0 && told.0.contains(&(400 * (s.n - 2))) && told.0.iter().all(|t| *t >= from + 1200), "{told:?}");
                assert_eq!((s.here(), s.lives()), (21, vec![]));
            }).await;
        }
    }

    /// A whole one mends what got lost right before it, even when its own headers did.
    #[tokio::test(start_paused = true)]
    async fn a_whole_one_mends_at_once() {
        for headers in [0..0, 0..3] {
            Scene::play(false, async |s| {
                s.next(true, 0..0).await;
                s.some(30).await;
                s.here();
                s.next(false, 0..99).await;
                s.next(true, headers.clone()).await;
                s.some(10).await;
                assert_eq!((s.here(), s.a.told().await.2), (11, 0), "{headers:?}");
            }).await;
        }
        // One that only misses a part in its middle is no good.
        Scene::play(false, async |s| {
            s.next(true, 0..0).await;
            s.some(30).await;
            s.here();
            s.next(true, 5..6).await;
            s.some(10).await;
            assert_eq!((s.here(), s.a.told().await.2), (0, 1));
        }).await;
    }

    /// The decoder can do nothing with one, though all of it came.
    #[tokio::test(start_paused = true)]
    async fn what_can_t_be_read_is_asked_for_again() {
        Scene::play(true, async |s| {
            s.next(true, 0..0).await;
            s.some(30).await;
            assert_eq!(s.here(), 31);
            s.a.told().await;
            s.from.failed();
            s.some(12).await;
            assert_eq!((s.here(), s.a.told().await.2, s.lives()), (0, 1, vec![false, true, false]));
            s.next(true, 0..0).await;
            s.some(12).await;
            assert_eq!((s.here(), s.a.told().await.2, s.lives()), (13, 0, vec![true]));
        }).await;
    }

    /// Nothing gets through for a while, or all of it much too late: what is on show is old.
    #[tokio::test(start_paused = true)]
    async fn an_old_picture_is_known_for_one() {
        Scene::play(true, async |s| {
            s.next(true, 0..0).await;
            s.some(119).await;
            assert_eq!(s.lives(), [false, true]);
            // Nothing moves there: it falls silent, and all is well.
            sleep(Duration::from_secs(30)).await;
            assert_eq!(s.lives(), [true; 0]);
            // The same silence, but what is said here gets nowhere.
            s.stuck.store(true, Relaxed);
            sleep(Duration::from_millis(600)).await;
            assert_eq!(s.lives(), [false]);
            s.stuck.store(false, Relaxed);
            sleep(Duration::from_millis(600)).await;
            assert_eq!(s.lives(), [true]);
            // As it was taken a while ago, by its clock.
            s.n += 60 * 31;
            s.some(60).await;
            assert_eq!((s.lives(), s.here()), (vec![], 180));
            // They are held for a second and a half, then come one after the other, and catch up.
            sleep(Duration::from_millis(1500)).await;
            s.some(1).await;
            assert_eq!(s.lives(), [false]);
            for _ in 0..89 { s.next(false, 0..0).await; s.n += 1 }
            assert_eq!((s.lives(), s.here()), (vec![true], 90), "all of them are shown, late or not");
            // A clock that jumps looks the same, for ten seconds.
            s.n -= 60 * 2;
            s.some(60 * 9).await;
            assert_eq!(s.lives(), [false]);
            s.some(60 * 2).await;
            assert_eq!(s.lives(), [true]);
        }).await;
    }

    /// Packets of something else, on their way at the same time, or ones that come twice; and
    /// a count that goes on from elsewhere.
    #[tokio::test(start_paused = true)]
    async fn strangers_are_left_alone() {
        Scene::play(false, async |s| {
            s.next(true, 0..0).await;
            for n in 0..60 {
                s.next(false, 0..0).await;
                let (name, number) = (std::mem::replace(&mut s.a.name, 8), std::mem::replace(&mut s.a.number, 9 * n));
                s.a.picture(&[0, 0, 1, 2, 1, 0x80, 9, 9], 5 * n as u32).await;
                (s.a.name, s.a.number) = (name, number);
                // The last one again.
                s.a.number = number.wrapping_sub(1);
                s.a.picture(&[0, 0, 1, 2, 1, 0x80, 9, 9], 0).await;
                assert_eq!(s.a.number, number);
            }
            assert_eq!((s.here(), s.a.told().await.2, s.lives()), (61, 0, vec![false, true]));
            s.a.number = s.a.number.wrapping_sub(9000);
            s.some(30).await;
            assert_eq!((s.here(), s.a.told().await.2), (0, 1));
            s.next(true, 0..0).await;
            s.some(12).await;
            assert_eq!((s.here(), s.lives().last()), (13, Some(&true)));
        }).await;
    }

    /// When a whole one is asked for, and how much may be sent.
    #[tokio::test(start_paused = true)]
    async fn asked_for_less_and_less() {
        let mut s = Sight::new();
        let zero = When::now();
        let mut asked = Vec::new();
        let step = async |s: &mut Sight, asked: &mut Vec<u64>, ms: u64| for _ in 0..ms / 10 { s.look(true); if s.due() { s.asks(); asked.push(zero.elapsed().as_millis() as u64) } sleep(Duration::from_millis(10)).await };
        step(&mut s, &mut asked, 8000).await;
        assert_eq!(asked, [400, 1200, 2800, 4800, 6800]);
        assert_eq!((s.room(), s.still()), (ROOM / 8, true));
        s.mended();
        assert_eq!((s.room(), s.still(), s.due()), (ROOM / 4, false, false));
        // Another loss right after: later than the first time.
        s.misses(1);
        asked.clear();
        step(&mut s, &mut asked, 3000).await;
        assert_eq!(asked[0], 8400, "{asked:?}");
        // All is well for a while: at once, as if nothing had been.
        s.mended();
        for _ in 0..200 { s.look(true); sleep(Duration::from_millis(100)).await }
        assert_eq!((s.room(), s.tries), (ROOM, 0));
        s.misses(1);
        s.look(true);
        assert!(s.due() && !s.still());
    }

    /// What touches the iPhone while nobody sees it doesn't arrive, nor does the rest of it.
    #[test]
    fn touches_that_wait() {
        let (touch, lift) = (|| Order::Touch(0.5, 0.5), || Order::Lift(0.5, 0.5));
        let mut g = Gate::default();
        assert!([touch(), lift(), Order::Key(4, true), Order::Two([0.5; 4])].iter().all(|o| g.lets(o, true, false, false)));
        // Begun before: it goes on to its end.
        assert!(g.lets(&touch(), false, false, true) && g.lets(&lift(), false, false, true));
        // Begun meanwhile: it isn't seen again before the next one, though the picture is back.
        for (taken, still) in [(true, false), (false, true)] {
            assert!(!g.lets(&touch(), true, taken, still));
            assert!(!g.lets(&touch(), true, false, false) && !g.lets(&Order::Relay([0.5; 4]), true, false, false) && !g.lets(&lift(), true, false, false));
            assert!(g.lets(&touch(), true, false, false) && g.lets(&lift(), false, false, false));
        }
        // What is typed waits elsewhere, and its buttons are its own.
        assert!([Order::Key(4, true), Order::Key(4, false), Order::Press(Button::Lock), Order::Quit, Order::Wake].iter().all(|o| g.lets(o, true, true, true)));
    }

    /// What the iPhone refuses is told in the journal with its reason, not as raw data.
    #[test]
    fn an_error_says_why() {
        use idevice::core_device::CoreDeviceError;
        use plist::{Dictionary, Value};
        let of = |all: Vec<(&str, Value)>| Value::Dictionary(all.into_iter().map(|(k, v)| (k.to_owned(), v)).collect::<Dictionary>());
        let mut b = Vec::new();
        of(vec![("$objects", Value::Array(vec!["$null".into(), "NSLocalizedDescription".into(), "The screen\nis shared already.".into(), of(vec![("NSCode", Value::Integer((-6736).into()))])]))]).to_writer_binary(&mut b).unwrap();
        let e = CoreDeviceError::told(&of(vec![("userInfoWithNSSecureCoding", Value::Data(b)), ("domain", "com.apple.dt".into()), ("code", Value::Integer(12.into()))]));
        assert_eq!(brief(e), "device returned an error: The screen is shared already., -6736, com.apple.dt, 12");
        // Of another make: nothing is lost.
        assert!(brief(CoreDeviceError::told(&of(vec![("info", Value::Data(vec![1, 2]))]))).contains("info"));
    }

    /// What an iPhone makes of each way it is asked, and how it ends: what was asked,
    /// one after the other, and whether the finest way is given up for a week.
    #[tokio::test(start_paused = true)]
    async fn it_asks_until_something_comes() {
        use std::io::{Error, ErrorKind::BrokenPipe};
        // After so many milliseconds: a picture that can be shown, one that can't, a
        // word of refusal, or the line goes dead. Or nothing at all.
        #[derive(Clone, Copy)]
        enum Its { Shows(u64), Odd(u64), No, Dead, Nothing }
        use Its::*;
        for (answers, asked, end) in [
            (vec![Shows(300)], "7", Some(false)),
            (vec![No, Shows(300)], "7 5", Some(true)),
            (vec![Odd(200), Shows(300)], "7 stop 5", Some(true)),
            (vec![Nothing, Shows(300)], "7 stop 5", Some(true)),
            // It may have been the network.
            (vec![Nothing, Shows(1500)], "7 stop 5", Some(false)),
            (vec![Dead, Shows(300)], "7 7", Some(false)),
            (vec![Dead, Dead, Shows(300)], "7 7 5", Some(false)),
            (vec![Dead, No, Shows(300)], "7 7 5", Some(true)),
            // The first one is only late: it doesn't pass for the second.
            (vec![Shows(4001), Nothing], "7 stop 5", Some(false)),
            (vec![No, No], "7 5", None),
            (vec![Dead, Dead, Dead], "7 7 5", None),
            // As before: it goes on, and the touch services tell.
            (vec![No, Nothing], "7 5", Some(false)),
        ] {
            let (want, mut said, mut left) = (Arc::new(Want::new()), Vec::new(), answers.into_iter());
            let mut coming = None::<tokio::task::JoinHandle<()>>;
            let r = ask(VecDeque::from([7, 5]), &want, async |what: Ask<&i32>| {
                match what {
                    Ask::For(o) => {
                        said.push(o.to_string());
                        sleep(Duration::from_millis(100)).await;
                        let (after, fits) = match left.next().unwrap() { Shows(ms) => (ms, true), Odd(ms) => (ms, false), Nothing => return Ok(()), No => return Err(IdeviceError::UnexpectedResponse("no".into())), Dead => return Err(IdeviceError::Socket(Error::from(BrokenPipe))) };
                        let w = want.clone();
                        coming = Some(tokio::spawn(async move { sleep(Duration::from_millis(after - 100)).await; w.fits.store(fits, Relaxed); w.first.notify_one() }));
                    }
                    // Another port: nothing more comes of the one before.
                    Ask::Another { stops } => { if stops { said.push("stop".into()) } sleep(Duration::from_millis(50)).await; if let Some(c) = coming.take() { c.abort() } }
                }
                Ok(())
            }).await;
            assert_eq!((said.join(" ").as_str(), r.ok()), (asked, end));
        }
    }

    #[test]
    fn only_whole_pictures_are_told_of() {
        // The iPhone begins anywhere, and goes round after 65 536 packets.
        let (mut c, mut number, mut sent, mut most) = (Count::default(), 65_000u16, 65_000u32, 0);
        assert!(c.report(1).is_none());
        for (i, size) in [3u32, 1, 700, 1, 2, 90, 1].into_iter().cycle().take(900).enumerate() {
            let (stamp, before) = (400 * i as u32, c.whole);
            for k in 1..=size {
                c.add(number, stamp, k == size);
                assert_eq!(c.highest(), sent, "as many rounds as it made");
                if k < size { assert_eq!(c.whole, before, "one that is on its way isn't told of") }
                (number, sent) = (number.wrapping_add(1), sent + 1);
            }
            let r = c.report(24_000).unwrap();
            assert_eq!((r[2] >> 16, r[3], r[4] >> 16), (stamp >> 8 & 0xffff, size, stamp / 24 & 0xffff));
            // From nothing on, wherever the iPhone began, and never so many that it would
            // take the network for choked.
            let (told, sum) = (r[5] >> 16, sent - 65_000);
            assert_eq!(r[5] & 0xffff, 24_000);
            assert!(told == sum || sum >= MANY && (FEW..MANY).contains(&told) && (sum - told) % (MANY - FEW) == 0, "{told} of {sum}");
            most = most.max(told);
        }
        assert!(sent > 65_536 + 30_000 && (15_000..20_000).contains(&most), "{sent} {most}");
        assert!(c.rounds >= 1);
    }
    #[test]
    fn one_finger_leaves_as_another_comes() {
        let (mut f, y) = (Finger::default(), |v| part(v));
        assert_eq!(told(&f.touch((0.5, 0.5))), [(2, true, y(0.5))]);
        // Both are there, then only the second.
        assert_eq!(told(&f.relay((0.5, 0.1), (0.5, 0.6))), [(2, true, y(0.1)), (3, true, y(0.6))]);
        assert_eq!(told(&f.touch((0.5, 0.58))), [(3, true, y(0.58)), (2, false, y(0.1))]);
        assert_eq!(told(&f.touch((0.5, 0.56))), [(3, true, y(0.56))]);
        // The first comes back in its turn, and leaves with what is left of the other.
        assert_eq!(told(&f.relay((0.5, 0.1), (0.5, 0.6))), [(3, true, y(0.1)), (2, true, y(0.6))]);
        assert_eq!(told(&f.lift((0.5, 0.6))), [(2, false, y(0.6)), (3, false, y(0.1))]);
        assert!(f.at.is_none() && f.leaving.is_none());
        // With none to take over from, it is a finger like any other.
        assert_eq!(told(&f.relay((0.5, 0.1), (0.5, 0.6))), [(2, true, y(0.6))]);
    }
}
