//! What goes through the desktop's buses and Hyprland's own socket. All of it
//! lives on the iPhone's thread: the window never waits for it.
use std::{collections::HashMap, process::Stdio, sync::{Arc, Mutex}, time::{Duration, Instant}};

use futures_util::StreamExt;
use tokio::{io::{AsyncReadExt, AsyncWriteExt}, process::Command, sync::{mpsc::UnboundedReceiver, oneshot, watch}, time::{sleep, sleep_until, timeout}};
use zbus::{Connection, MatchRule, MessageStream, Proxy, object_server::SignalEmitter, zvariant::{OwnedFd, OwnedValue, Value}};

use crate::{phone::{Call, Cards, News, Order, Orders, Tell}, photo::Sent, ui::HEIGHTS, whose::{Iphone, Player}};

const MIRROR: &str = "org.omaphone.Mirror";
const PATH: &str = "/org/omaphone/Mirror";
pub const CARDS: &str = "org.omaphone.Notifications";
const THEIRS: &str = "/org/omaphone/Notifications";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// What the rest of the desktop can ask of the mirror.
#[derive(Debug, PartialEq, Clone)]
pub enum Ask { Show, Close, Toggle, Open(String), Volume(f32), Mute(bool), Light(u8), Clipboard(bool), Size(f32) }

/// What it can know of it.
#[derive(Clone, PartialEq, Debug)]
pub struct State { pub status: &'static str, pub error: &'static str, pub open: bool, pub locked: bool, pub playing: bool, pub volume: f64, pub muted: bool, pub light: i32, pub clipboard: bool }
impl Default for State { fn default() -> Self { Self { status: "stopped", error: "", open: false, locked: false, playing: false, volume: 1.0, muted: false, light: 0, clipboard: true } } }
impl State {
    fn map(&self) -> HashMap<&'static str, Value<'static>> { HashMap::from([("status", self.status.into()), ("error", self.error.into()), ("open", self.open.into()), ("locked", self.locked.into()), ("playing", self.playing.into()), ("volume", self.volume.into()), ("muted", self.muted.into()), ("light", self.light.into()), ("clipboard", self.clipboard.into())]) }
}

/// Whether the program is leaving, and takes nothing more.
pub type Leaving = Arc<Mutex<bool>>;

struct Mirror { tell: Tell, orders: Orders, state: watch::Receiver<State>, leaving: Leaving }
impl Mirror {
    fn ask(&self, a: Ask) -> zbus::fdo::Result<()> {
        let leaving = self.leaving.lock().unwrap();
        if *leaving { return Err(zbus::fdo::Error::Failed("leaving".into())) }
        self.tell.say(News::Asked(a));
        Ok(())
    }
}

#[zbus::interface(name = "org.omaphone.Mirror")]
impl Mirror {
    fn show(&self) -> zbus::fdo::Result<()> { self.ask(Ask::Show) }
    fn close(&self) -> zbus::fdo::Result<()> { self.ask(Ask::Close) }
    fn toggle(&self) -> zbus::fdo::Result<()> { self.ask(Ask::Toggle) }
    fn open(&self, app: String) -> zbus::fdo::Result<()> { if crate::phone::is_app(&app) { self.ask(Ask::Open(app)) } else { Ok(()) } }
    fn set_volume(&self, volume: f64) -> zbus::fdo::Result<()> { if volume.is_finite() { self.ask(Ask::Volume(volume.clamp(0.0, 1.0) as f32)) } else { Ok(()) } }
    fn set_muted(&self, muted: bool) -> zbus::fdo::Result<()> { self.ask(Ask::Mute(muted)) }
    fn set_light(&self, light: i32) -> zbus::fdo::Result<()> { self.ask(Ask::Light(light.clamp(0, 16) as u8)) }
    fn set_clipboard(&self, shared: bool) -> zbus::fdo::Result<()> { self.ask(Ask::Clipboard(shared)) }
    fn set_size(&self, size: String) -> zbus::fdo::Result<()> { if let Some(i) = ["small", "medium", "large"].iter().position(|s| *s == size) { self.ask(Ask::Size(HEIGHTS[i])) } else { Ok(()) } }
    /// Pictures of this computer, by their paths, for the iPhone's photos. Answers with
    /// what became of them, once it is known.
    async fn photos(&self, files: Vec<String>) -> String {
        let (to, said) = oneshot::channel();
        // Read apart: the picture and the sound go on meanwhile.
        if let Ok(Ok(photos)) = tokio::task::spawn_blocking(move || crate::photo::read(&files)).await { let _ = self.orders.send(Order::Photos(photos, to)); }
        said.await.unwrap_or(Sent::Later).word().into()
    }
    fn state(&self) -> HashMap<&'static str, Value<'static>> { self.state.borrow().map() }
    #[zbus(signal)]
    async fn state_changed(to: &SignalEmitter<'_>, state: HashMap<&'static str, Value<'static>>) -> zbus::Result<()>;
}

/// Takes the mirror's name on the bus, and says whether nobody had it. When
/// somebody does, `ask` is passed on to them instead.
pub async fn serve(tell: Tell, orders: Orders, mut state: watch::Receiver<State>, leaving: Leaving, ask: Option<Ask>, first: std::sync::mpsc::Sender<Result<(), bool>>) {
    let Ok(bus) = Connection::session().await else { let _ = first.send(Ok(())); return };
    let _ = bus.object_server().at(PATH, Mirror { tell: tell.clone(), orders: orders.clone(), state: state.clone(), leaving }).await;
    use zbus::fdo::{RequestNameFlags, RequestNameReply};
    let pass_on = async || match &ask {
        Some(Ask::Close) => bus.call_method(Some(MIRROR), PATH, Some(MIRROR), "Close", &()).await,
        Some(Ask::Toggle) => bus.call_method(Some(MIRROR), PATH, Some(MIRROR), "Toggle", &()).await,
        Some(Ask::Open(app)) => bus.call_method(Some(MIRROR), PATH, Some(MIRROR), "Open", &(app,)).await,
        _ => bus.call_method(Some(MIRROR), PATH, Some(MIRROR), "Show", &()).await,
    }.is_ok();
    let end = Instant::now() + Duration::from_secs(3);
    while !matches!(bus.request_name_with_flags(MIRROR, RequestNameFlags::DoNotQueue.into()).await, Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner)) {
        let done = timeout(Duration::from_secs(2), pass_on()).await.unwrap_or(false);
        if done || Instant::now() > end { let _ = first.send(Err(done)); return }
        // One that is leaving takes nothing more: its place is free in a moment.
        sleep(Duration::from_millis(15)).await;
    }
    let _ = first.send(Ok(()));
    tokio::task::spawn_local(cards(bus.clone(), tell, orders));
    let Ok(to) = SignalEmitter::new(&bus, PATH) else { return };
    while state.changed().await.is_ok() { let now = state.borrow_and_update().map(); let _ = Mirror::state_changed(&to, now).await; }
}

/// Asks an open mirror for the same. `None` when there isn't any.
pub async fn photos(bus: &Connection, files: &[String]) -> Option<Sent> {
    if !zbus::fdo::DBusProxy::new(bus).await.ok()?.name_has_owner(MIRROR.try_into().unwrap()).await.ok()? { return None }
    let said = timeout(Duration::from_secs(240), bus.call_method(Some(MIRROR), PATH, Some(MIRROR), "Photos", &(files,))).await;
    // It was being closed.
    Some(said.ok().and_then(|r| r.ok()).and_then(|r| r.body().deserialize::<String>().ok()).map_or(Sent::Later, |w| Sent::of(&w)))
}

/// Whether the iPhone's notifications come here, and whether it rings, as their
/// service tells while it runs.
async fn cards(bus: Connection, tell: Tell, orders: Orders) {
    let Ok(all) = zbus::fdo::DBusProxy::new(&bus).await else { return };
    let Ok(mut owners) = all.receive_name_owner_changed_with_args(&[(0, CARDS)]).await else { return };
    let Ok(rule) = MatchRule::builder().msg_type(zbus::message::Type::Signal).sender(CARDS).and_then(|r| r.interface(PROPERTIES)) else { return };
    let Ok(mut changes) = MessageStream::for_match_rule(rule.build(), &bus, None).await else { return };
    let mut late = None::<tokio::time::Instant>;
    loop {
        let there = all.name_has_owner(CARDS.try_into().unwrap()).await.unwrap_or(false);
        let (cards, call, player) = if there { told(&bus).await } else { (Cards::Off, Call::None, Player::Unknown) };
        // It finds its way back in a few seconds: they aren't worth a word.
        late = (cards == Cards::Waiting).then(|| late.unwrap_or_else(|| tokio::time::Instant::now() + Duration::from_secs(6)));
        let soon = late.filter(|l| *l > tokio::time::Instant::now());
        tell.say(News::Cards(if soon.is_some() { Cards::On } else { cards }));
        let _ = orders.send(Order::Call(call));
        let _ = orders.send(Order::Player(player));
        tokio::select! {
            o = owners.next() => if o.is_none() { return },
            c = changes.next() => if c.is_none() { return },
            _ = sleep_until(soon.unwrap_or_else(tokio::time::Instant::now)), if soon.is_some() => {}
        }
    }
}
async fn told(bus: &Connection) -> (Cards, Call, Player) {
    let all = timeout(Duration::from_secs(2), bus.call_method(Some(CARDS), THEIRS, Some(PROPERTIES), "GetAll", &(CARDS,))).await;
    let all = all.ok().and_then(|r| r.ok()).and_then(|r| r.body().deserialize::<HashMap<String, OwnedValue>>().ok()).unwrap_or_default();
    let said = |what: &str| all.get(what).and_then(|v| <&str>::try_from(v).ok()).unwrap_or_default();
    (match said("Link") { "waiting" => Cards::Waiting, "refused" => Cards::Refused, _ => Cards::On }, match said("Call") { "ringing" => Call::Rings, "taken" => Call::Taken, _ => Call::None }, match said("Player") { "paused" => Player::Paused, "playing" => Player::Plays, "louder" => Player::Louder, _ => Player::Unknown })
}
/// The notification service can have the iPhone keep quiet, and gives it back how loud it
/// was, even when the mirror breaks off. Without it, both play.
pub async fn keep_quiet(mut wanted: tokio::sync::mpsc::UnboundedReceiver<Iphone>) {
    let mut bus = None;
    while let Some(w) = wanted.recv().await {
        if bus.is_none() { bus = Connection::session().await.ok() }
        let Some(bus) = &bus else { continue };
        let _ = timeout(Duration::from_secs(2), bus.call_method(Some(CARDS), THEIRS, Some(CARDS), "Quiet", &(w != Iphone::Plays, w == Iphone::Surely))).await;
    }
}
/// Nobody is on the phone any more: only the mirror can see that.
pub async fn call_over() { if let Ok(bus) = Connection::session().await { let _ = timeout(Duration::from_secs(2), bus.call_method(Some(CARDS), THEIRS, Some(CARDS), "CallOver", &())).await; } }

/// The mirror is closed before the computer sleeps, so the iPhone isn't left
/// open, and holds the sleep back for that long.
pub async fn before_sleep(orders: Orders) {
    let work = async {
        let bus = Connection::system().await?;
        let login = Proxy::new(&bus, "org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager").await?;
        let mut said = login.receive_signal("PrepareForSleep").await?;
        let hold = async || login.call::<_, _, OwnedFd>("Inhibit", &("sleep", "Omaphone", "Closing the mirror", "delay")).await.ok();
        let mut held = hold().await;
        while let Some(m) = said.next().await {
            if m.body().deserialize::<bool>()? {
                let (to, done) = oneshot::channel();
                if orders.send(Order::Sleep(to)).is_ok() { let _ = timeout(Duration::from_millis(4500), done).await; }
                drop(held.take()); // closed, it lets the computer sleep
            } else { held = hold().await }
        }
        zbus::Result::Ok(())
    };
    let _ = work.await;
}

/// The session ends: the iPhone gets its light and its lock back.
pub async fn farewell(tell: Tell) {
    use tokio::signal::unix::{SignalKind, signal};
    let (Ok(mut a), Ok(mut b), Ok(mut c)) = (signal(SignalKind::terminate()), signal(SignalKind::interrupt()), signal(SignalKind::hangup())) else { return };
    tokio::select! { _ = a.recv() => {} _ = b.recv() => {} _ = c.recv() => {} }
    tell.say(News::Asked(Ask::Close));
}

/// What the window asks of the desktop.
#[derive(Debug)]
pub enum Wish { Cards(bool), Rounding, GoToMirror, KeepOnScreen, Reachable }

async fn hyprland(what: &str) -> Option<String> {
    let place = format!("{}/hypr/{}/.socket.sock", std::env::var("XDG_RUNTIME_DIR").ok()?, std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?);
    let ask = async { let mut s = tokio::net::UnixStream::connect(place).await.ok()?; s.write_all(what.as_bytes()).await.ok()?; let mut said = String::new(); s.read_to_string(&mut said).await.ok()?; Some(said) };
    timeout(Duration::from_secs(1), ask).await.ok()?
}

/// Brings the window back: all of it within its screen, once it `grew` near an edge, and
/// otherwise only from under the desktop's bar, which would hide what the window is held by.
fn keep(grew: bool) -> String {
    format!("/dispatch (function() local grew = {grew}{}", r#"
  local gap = 8
  for _, w in ipairs(hl.get_windows({ class = "omaphone" })) do
    local m = w.monitor
    if w.floating and m then
      local across, down = m.width / m.scale, m.height / m.scale
      if m.transform % 2 == 1 then across, down = down, across end
      local x, y = w.at.x, w.at.y
      if grew then
        x = math.max(m.x + gap, math.min(x, m.x + across - w.size.x - gap))
        y = math.min(y, m.y + down - w.size.y - gap)
      end
      y = math.max(y, m.y + (m.reserved and m.reserved.top or 0))
      if x ~= w.at.x or y ~= w.at.y then
        return hl.dsp.window.move({ x = math.floor(x), y = math.floor(y), window = "address:" .. w.address })
      end
    end
  end
  return hl.dsp.no_op()
end)()"#)
}

pub async fn desktop(mut wishes: UnboundedReceiver<Wish>, tell: Tell) {
    while let Some(w) = wishes.recv().await {
        match w {
            Wish::Rounding => if let Some(r) = hyprland("j/getoption decoration:rounding").await.and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).and_then(|v| v.get("int")?.as_u64()) { tell.say(News::Rounding(r as f32)) },
            // Hyprland leaves it to the user to go to a window that asks for it.
            Wish::GoToMirror => { hyprland("/dispatch hl.dsp.focus({ window = \"class:^omaphone$\" })").await; }
            Wish::KeepOnScreen => { hyprland(&keep(true)).await; }
            Wish::Reachable => { hyprland(&keep(false)).await; }
            Wish::Cards(on) => {
                let tool = std::env::var_os("OMAPHONE_SYSTEMCTL").unwrap_or_else(|| "systemctl".into());
                let done = Command::new(tool).args(["--user", if on { "enable" } else { "disable" }, "--now", "omaphone-notify.service"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().await;
                // If nothing came of it, the button shows what is.
                if !done.is_ok_and(|s| s.success()) { tell.say(News::Cards(if on { Cards::Off } else { Cards::On })) }
            }
        }
    }
}
