//! The first meeting, over the cable: once the iPhone trusts this computer, it takes it for
//! one that may show it and drive it, without any code. All the rest goes over Wi-Fi.
use std::{process::Stdio, time::Duration};

use idevice::{
    IdeviceError, IdeviceService,
    amfi::AmfiClient,
    lockdown::LockdownClient,
    provider::{IdeviceProvider, UsbmuxdProvider},
    remote_pairing::{PairableHost, PairableHostInfo, RemotePairingLockdownService, RpPairingFile, RpPairingSocket},
    usbmuxd::{Connection, UsbmuxdAddr, UsbmuxdDevice},
};
use tokio::{net::TcpListener, process::Command, time::{Instant, sleep, timeout}};

use crate::{link::{self, MODEL, NAME, Res, data_dir, keep}, phone::Why, theme::{Places, Words}, ui::T};

/// Where the meeting stands. Most of them wait for a hand.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step { Cable, Trust, Replug, Unlock, Switch, Restarts, Confirm, Pairs, Done }

impl Step {
    pub fn words(self) -> &'static str {
        match self {
            Self::Cable => T("Plug your iPhone in with its cable.\nOnly this once."),
            Self::Trust => T("Unlock it, then tap “Trust”."),
            Self::Replug => T("Nothing shows up? Unplug it, plug it in again, then tap “Trust”."),
            Self::Unlock => T("Unlock your iPhone."),
            Self::Switch => T("On your iPhone:\nSettings › Privacy & Security › Developer Mode, at the very bottom.\nIt will restart."),
            Self::Restarts => T("Your iPhone restarts.\nLeave the cable in."),
            Self::Confirm => T("Unlock it, then tap “Turn On”."),
            Self::Pairs => T("Pairing…"),
            Self::Done => T("Done.\nYou can unplug it."),
        }
    }
    /// Which of the three things to do by hand it belongs to.
    pub fn part(self) -> Option<u8> { match self { Self::Cable => Some(1), Self::Trust | Self::Replug | Self::Unlock => Some(2), Self::Switch | Self::Restarts | Self::Confirm => Some(3), Self::Pairs | Self::Done => None } }
    /// Nothing goes on here meanwhile.
    pub fn waits(self) -> bool { !matches!(self, Self::Restarts | Self::Pairs) }
}

/// What the cable tells of whoever is at its end.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Seen {
    Nobody,
    /// It is plugged in, and no program here speaks with it.
    Mute,
    /// It doesn't trust this computer yet.
    Wary,
    /// It trusts it, but doesn't answer: it has to be unlocked.
    Shut,
    /// Its developer mode.
    Off, On,
}

/// What is kept of the meeting.
pub struct Paired { pub file: Vec<u8>, pub number: String, pub key: Vec<u8> }

#[allow(async_fn_in_trait)]
pub trait Cable {
    /// Whether there is what its screen can't be shown without: nothing is asked for in vain.
    fn has_image(&self) -> bool { link::has_image() }
    async fn look(&mut self) -> Seen;
    /// Has the switch of its developer mode show up in its settings.
    async fn reveal(&mut self) -> bool;
    async fn pair(&mut self) -> Res<Paired>;
    /// How often it is looked at.
    fn tick(&self) -> Duration { Duration::from_secs(1) }
}

/// The question whether to trust this computer may have been missed by then.
const MISSED: Duration = Duration::from_secs(25);
/// Out of sight for less than this, it was only unplugged; for longer than that, it was put
/// away. In between, it restarts.
const BLINK: Duration = Duration::from_secs(8);
const AWAY: Duration = Duration::from_secs(180);
/// The question that comes after its restart may have been declined, or it never restarted.
const DECLINED: Duration = Duration::from_secs(60);
/// How long it is asked again and again, as one that is locked refuses.
const REFUSES: Duration = Duration::from_secs(60);

/// Goes on as soon as each thing is done, in whatever order: only what is seen counts.
pub async fn meet(c: &mut impl Cable, mut say: impl FnMut(Step)) -> Result<Paired, Why> {
    let (mut step, mut since) = (Step::Cable, Instant::now());
    let (mut gone, mut mute, mut refused) = (None::<Instant>, None::<Instant>, None::<Instant>);
    let (mut restarted, mut revealed) = (false, false);
    if !c.has_image() { return Err(Why::NoImage) }
    // Each only once, until it changes.
    let mut said = None;
    let mut say = |s| if said.replace(s) != Some(s) { say(s) };
    say(step);
    loop {
        let seen = c.look().await;
        if seen != Seen::Mute { mute = None }
        if !matches!(seen, Seen::Nobody | Seen::Mute) && let Some(g) = gone.take() { restarted |= g.elapsed() >= BLINK }
        let next = match seen {
            Seen::Mute => { if mute.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(6) { return Err(Why::Mute) } step }
            Seen::Nobody if step.part() == Some(3) && gone.get_or_insert_with(Instant::now).elapsed() < AWAY => if gone.is_some_and(|g| g.elapsed() >= BLINK) { Step::Restarts } else { step },
            Seen::Nobody => { (gone, restarted, refused) = (None, false, None); Step::Cable }
            Seen::Wary => if step == Step::Replug || step == Step::Trust && since.elapsed() > MISSED { Step::Replug } else { Step::Trust },
            Seen::Off if step == Step::Confirm && since.elapsed() > DECLINED => { restarted = false; Step::Switch }
            Seen::Shut | Seen::Off if restarted => Step::Confirm,
            Seen::Shut => Step::Unlock,
            Seen::Off => { if !revealed { revealed = c.reveal().await } Step::Switch }
            Seen::On => {
                if refused.is_none() { say(Step::Pairs) }
                match c.pair().await {
                    Ok(p) => return Ok(p),
                    Err(e) => {
                        if refused.is_none() { eprintln!("omaphone: not paired yet: {e}") }
                        if refused.get_or_insert_with(Instant::now).elapsed() > REFUSES { return Err(Why::Refused) }
                        // Asked too often, it answers less and less.
                        sleep(4 * c.tick()).await;
                        Step::Unlock
                    }
                }
            }
        };
        if next != step { (step, since) = (next, Instant::now()) }
        say(step);
        sleep(c.tick()).await;
    }
}

/// Keeps what came of it, in place of what there was, which is put aside. Tells whether it is
/// another iPhone than before.
pub fn store(p: &Paired) -> Res<bool> {
    let read = |name: &str| std::fs::read(data_dir().join(name)).ok();
    if let Some(old) = read("pairing.plist") { keep("pairing.before", &old)? }
    let other = read("phone").is_some_and(|n| n.trim_ascii() != p.number.as_bytes());
    // Nothing goes before this is there.
    keep("pairing.plist", &p.file)?;
    keep("phone", p.number.as_bytes())?;
    let forget = |name: &str| { let _ = std::fs::remove_file(data_dir().join(name)); };
    if p.key.is_empty() { forget("phone.key") } else { keep("phone.key", &p.key)? }
    forget("last");
    // How bright it was before the mirror still holds for the same one.
    if other { forget("light") }
    Ok(other)
}

// ---------------------------------------------------------------- The real one

/// The iPhone at the end of the cable, through usbmuxd, which has it ask whether to trust
/// this computer as soon as it is plugged in.
#[derive(Default)]
pub struct Usb { mux: UsbmuxdAddr, who: Option<UsbmuxdDevice>, known: Option<(u32, bool)> }

const SOON: Duration = Duration::from_secs(5);

/// Whether the computer itself sees an iPhone on one of its ports.
fn plugged() -> bool {
    let read = |d: &std::path::Path, f: &str| std::fs::read_to_string(d.join(f)).unwrap_or_default();
    std::fs::read_dir("/sys/bus/usb/devices").is_ok_and(|all| all.flatten().any(|d| read(&d.path(), "idVendor").trim() == "05ac" && read(&d.path(), "idProduct").starts_with("12a8")))
}

impl Usb {
    /// Whether it is an iPhone, and not an iPad: it says so to anyone.
    async fn is(&mut self, d: &UsbmuxdDevice) -> bool {
        if let Some((id, phone)) = self.known && id == d.device_id { return phone }
        let ask = async { LockdownClient::connect(&self.to(d)).await?.get_value(Some("DeviceClass"), None).await };
        // Without an answer it is asked again the next time.
        let Ok(Ok(class)) = timeout(SOON, ask).await else { return true };
        let phone = class.as_string() == Some("iPhone");
        self.known = Some((d.device_id, phone));
        phone
    }
    fn to(&self, d: &UsbmuxdDevice) -> UsbmuxdProvider { d.to_provider(self.mux.clone(), "omaphone") }
    fn way(&self) -> Res<UsbmuxdProvider> { Ok(self.to(self.who.as_ref().ok_or("unplugged")?)) }
}

impl Cable for Usb {
    async fn look(&mut self) -> Seen {
        let all = timeout(SOON, async { self.mux.connect(0).await?.get_devices().await }).await;
        let Ok(Ok(all)) = all else { self.who = None; return if plugged() { Seen::Mute } else { Seen::Nobody } };
        self.who = None;
        for d in all.into_iter().filter(|d| d.connection_type == Connection::Usb) { if self.is(&d).await { self.who = Some(d); break } }
        let Ok(way) = self.way() else { return Seen::Nobody };
        let Ok(Ok(record)) = timeout(SOON, way.get_pairing_file()).await else { return Seen::Wary };
        let session = async { LockdownClient::connect(&way).await?.start_session(&record).await };
        match timeout(SOON, session).await { Ok(Ok(_)) => {} Ok(Err(IdeviceError::InvalidHostID)) => return Seen::Wary, _ => return Seen::Shut }
        let mode = async { AmfiClient::connect(&way).await?.get_developer_mode_status().await };
        match timeout(SOON, mode).await { Ok(Ok(true)) => Seen::On, Ok(Ok(false)) => Seen::Off, _ => Seen::Shut }
    }
    async fn reveal(&mut self) -> bool {
        let Ok(way) = self.way() else { return false };
        matches!(timeout(SOON, async { AmfiClient::connect(&way).await?.reveal_developer_mode_option_in_ui().await }).await, Ok(Ok(())))
    }
    async fn pair(&mut self) -> Res<Paired> {
        let way = self.way()?;
        let mut file = RpPairingFile::generate(&format!("omaphone-{}", uuid::Uuid::new_v4()));
        timeout(Duration::from_secs(20), async {
            // As it trusts this computer already, it asks for nothing, and takes this for a code.
            let mut control = RemotePairingLockdownService::connect(&way).await?.into_client(NAME)?;
            control.connect(&mut file, || async { "000000".to_string() }).await?;
            let key = control.paired_peer_device()?.public_key.clone();
            Ok(Paired { file: file.to_bytes(), number: way.udid.clone(), key })
        }).await.map_err(|_| "no answer")?
    }
}

/// The same meeting, told in a terminal.
pub async fn by_cable(again: bool) -> Res<()> {
    only(again)?;
    let words = Words::read(&Places::default());
    match meet(&mut Usb::default(), |s| println!("{}", words.say(s.words()))).await {
        Ok(p) => { store(&p)?; println!("{}", words.say(Step::Done.words())); Ok(()) }
        Err(why) => Err(words.say(crate::ui::Arrival::failure(why)).into()),
    }
}
fn only(again: bool) -> Res<()> { if link::is_paired() && !again { Err("an iPhone is paired already; add --again to pair another in its place".into()) } else { Ok(()) } }

// ---------------------------------------------------------------- Without a cable

/// The port the firewall has to let in meanwhile.
pub const PORT: u16 = 49717;

/// The iPhone starts it, from its developer settings, with the code shown here.
pub async fn by_air(port: u16, again: bool) -> Res<()> {
    only(again)?;
    let listener = TcpListener::bind(("::", port)).await?;
    let mut file = RpPairingFile::generate(&format!("omaphone-{}", uuid::Uuid::new_v4()));
    let info = PairableHostInfo::generate(NAME, MODEL);
    let mut args = vec![file.identifier.clone(), "_remotepairing-pairable-host._tcp".into(), port.to_string()];
    args.extend(info.mdns_txt_records(&file.identifier).into_iter().map(|(k, v)| format!("{k}={v}")));
    let _announce = Command::new("avahi-publish-service").args(&args).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true).spawn().map_err(|_| "avahi-publish-service is missing (package avahi)")?;
    println!("Waiting for the iPhone on port {port}, which the firewall has to let in for now.\nOn the iPhone: Settings > Privacy & Security > Developer Mode, then Settings > Developer, where \"{NAME}\" shows among the Macs to pair with.");
    loop {
        let (stream, _) = listener.accept().await?;
        stream.set_nodelay(true)?;
        let mut host = PairableHost::new(RpPairingSocket::new_device(stream), info.clone());
        match host.accept(&mut file, |code| async move { println!("Type this code on the iPhone: {code}") }).await {
            Ok(peer) => {
                store(&Paired { file: file.to_bytes(), number: peer.remotepairing_udid, key: peer.public_key })?;
                println!("Paired. The port can be closed again.");
                return Ok(());
            }
            Err(_) => println!("That didn't work. Try again from the iPhone."),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::Wire;

    /// All it said, how it ended, and how many seconds that took.
    async fn told(cable: &str) -> (Vec<Step>, Result<Vec<u8>, Why>, u64) {
        let (mut said, began) = (Vec::new(), Instant::now());
        let end = timeout(Duration::from_secs(3600), meet(&mut Wire::of(cable), |s| said.push(s))).await.expect("it never ends");
        (said, end.map(|p| p.file), began.elapsed().as_secs())
    }

    /// Everything from the beginning, as somebody new to it would.
    #[tokio::test(start_paused = true)]
    async fn from_nothing() {
        let (said, end, _) = told("nobody 5,wary 10,off 40,nobody 30,shut 20,off 10,on").await;
        assert_eq!(said, [Step::Cable, Step::Trust, Step::Switch, Step::Restarts, Step::Confirm, Step::Pairs]);
        assert_eq!(end, Ok(b"new".to_vec()));
        // What is done already isn't asked for.
        assert_eq!(told("on").await.0, [Step::Cable, Step::Pairs]);
        assert_eq!(told("wary 3,on").await.0, [Step::Cable, Step::Trust, Step::Pairs]);
    }

    /// Somebody changes their mind, or lets go of the cable.
    #[tokio::test(start_paused = true)]
    async fn on_the_way() {
        // Not trusted: it only asks again once it is plugged in again.
        assert_eq!(told("wary 40,nobody 2,wary 5,on").await.0, [Step::Cable, Step::Trust, Step::Replug, Step::Cable, Step::Trust, Step::Pairs]);
        // The cable is only moved, or the iPhone put away for good.
        assert_eq!(told("off 5,nobody 3,off 5,on").await.0, [Step::Cable, Step::Switch, Step::Pairs]);
        assert_eq!(told("off 5,nobody 400,off 5,on").await.0, [Step::Cable, Step::Switch, Step::Restarts, Step::Cable, Step::Switch, Step::Pairs]);
        // What comes after the restart was declined, or there was none.
        assert_eq!(told("off 5,nobody 20,off 90,nobody 20,off 5,on").await.0, [Step::Cable, Step::Switch, Step::Restarts, Step::Confirm, Step::Switch, Step::Restarts, Step::Confirm, Step::Pairs]);
        // Locked, it refuses, and is asked again.
        let (said, end, _) = told("refuses,refuses,on").await;
        assert_eq!((said, end.is_ok()), (vec![Step::Cable, Step::Pairs, Step::Unlock], true));
    }

    /// What can't go on says why, and none of them for ever.
    #[tokio::test(start_paused = true)]
    async fn in_vain() {
        assert_eq!(told("noimage,on").await, (vec![], Err(Why::NoImage), 0));
        let (_, end, after) = told("nobody 2,mute").await;
        assert!(end == Err(Why::Mute) && (7..10).contains(&after), "{after}");
        let (said, end, after) = told(&format!("{}on", "refuses,".repeat(500))).await;
        assert!(said == [Step::Cable, Step::Pairs, Step::Unlock] && end == Err(Why::Refused) && (55..70).contains(&after), "{said:?} {after}");
        // A moment without usbmuxd, which only starts once it is plugged in, is nothing.
        assert!(told("mute 3,wary 1,on").await.1.is_ok());
    }

    /// What usbmuxd and the iPhone answer, over their real protocol.
    #[tokio::test]
    async fn over_the_cable() {
        let d = std::env::temp_dir().join(format!("omaphone-cable-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let is = |s: &str| { std::fs::write(d.join("next"), s).unwrap(); std::fs::rename(d.join("next"), d.join("state")).unwrap() };
        is("absent");
        let _cable = Command::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fake-cable")).arg(&d).kill_on_drop(true).spawn().unwrap();
        let mut u = Usb { mux: UsbmuxdAddr::UnixSocket(d.join("socket").to_str().unwrap().into()), ..Default::default() };
        for _ in 0..500 { if d.join("socket").exists() { break } sleep(Duration::from_millis(20)).await }
        for (state, seen) in [("absent", Seen::Nobody), ("wary", Seen::Wary), ("forgot", Seen::Wary), ("locked", Seen::Shut), ("off", Seen::Off), ("on", Seen::On)] { is(state); assert_eq!(u.look().await, seen, "{state}") }
        assert!(u.reveal().await && std::fs::read_to_string(d.join("reveals")).unwrap() == "x");
        // It lets this computer in, and has nothing to be paired with.
        assert!(u.pair().await.is_err());
        // An iPad is nobody.
        is("ipad");
        u.known = None;
        assert_eq!(u.look().await, Seen::Nobody);
        assert!(u.pair().await.is_err());
        std::fs::remove_dir_all(d).unwrap();
    }
}
