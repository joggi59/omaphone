//! Finds the paired iPhone on the network and opens the tunnel to it.
use std::{collections::HashMap, io, net::{IpAddr, SocketAddr, SocketAddrV6}, os::{fd::AsRawFd, unix::fs::OpenOptionsExt}, path::PathBuf, pin::Pin, task::{Context, Poll}, time::Duration};

use futures_util::{StreamExt, stream::FuturesUnordered};
use idevice::{
    cryptexd::{Cryptex1Assets, install_ddi, installed_ddi},
    remote_pairing::{PeerDevice, RemotePairingClient, RpPairingFile, RpPairingSocket, connect_tls_psk_tunnel_native},
    rsd::RsdHandshake,
    tcp::{adapter::Adapter, handle::AdapterHandle},
};
use tokio::{io::{AsyncRead, AsyncWrite, ReadBuf}, net::TcpStream, time::{Instant, sleep, sleep_until, timeout}};
use zbus::{Connection, MatchRule, MessageStream, message::Type, zvariant::OwnedObjectPath};

/// What the iPhone is told of this computer: the same for everyone.
pub const NAME: &str = "Omarchy";
pub const MODEL: &str = "Mac14,2";
pub const SCREEN: &str = "com.apple.coredevice.displayservice";

pub type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub fn data_dir() -> PathBuf { PathBuf::from(std::env::var_os("HOME").expect("HOME")).join(".local/share/omaphone") }

/// Whoever reads these files can drive the iPhone, or knows where it is: they
/// are their owner's alone.
pub fn keep(name: &str, bytes: &[u8]) -> Res<()> {
    std::fs::create_dir_all(data_dir())?;
    let (part, path) = (data_dir().join(format!("{name}.part")), data_dir().join(name));
    let _ = std::fs::remove_file(&part);
    std::io::Write::write_all(&mut std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&part)?, bytes)?;
    Ok(std::fs::rename(part, path)?)
}

pub fn is_paired() -> bool { data_dir().join("pairing.plist").exists() }
/// The developer image, which the user brings.
pub fn has_image() -> bool { data_dir().join("ddi/BuildManifest.plist").exists() }

/// The devices that say they can be reached, as they say it. Avahi remembers
/// them, so those that are there come at once, and the others as they wake up.
struct Seen { bus: Connection, events: MessageStream }

impl Seen {
    async fn start() -> zbus::Result<Self> {
        let bus = Connection::system().await?;
        let rule = MatchRule::builder().msg_type(Type::Signal).interface("org.freedesktop.Avahi.ServiceBrowser")?.member("ItemNew")?.build();
        let events = MessageStream::for_match_rule(rule, &bus, Some(64)).await?;
        let _: OwnedObjectPath = bus.call_method(Some("org.freedesktop.Avahi"), "/", Some("org.freedesktop.Avahi.Server"), "ServiceBrowserNew", &(-1i32, -1i32, "_remotepairing._tcp", "", 0u32)).await?.body().deserialize()?;
        Ok(Self { bus, events })
    }

    /// The next one that is the iPhone. Only the owner of the pairing can
    /// recognise it: its identifier changes.
    async fn next(&mut self, irk: &[u8]) -> Option<SocketAddr> {
        type Found = (i32, i32, String, String, String, String, i32, String, u16, Vec<Vec<u8>>, u32);
        loop {
            let m = self.events.next().await?.ok()?;
            let Ok((face, proto, name, kind, domain, _)) = m.body().deserialize::<(i32, i32, String, String, String, u32)>() else { continue };
            let which = (face, proto, name, kind, domain, -1i32, 0u32);
            let asked = self.bus.call_method(Some("org.freedesktop.Avahi"), "/", Some("org.freedesktop.Avahi.Server"), "ResolveService", &which);
            let Ok(Ok(r)) = timeout(Duration::from_secs(3), asked).await else { continue };
            let Ok((face, _, _, _, _, _, _, ip, port, txt, _)) = r.body().deserialize::<Found>() else { continue };
            let txt: HashMap<String, String> = txt.iter().filter_map(|t| std::str::from_utf8(t).ok()?.split_once('=').map(|(k, v)| (k.into(), v.into()))).collect();
            let (Some(id), Some(tag)) = (txt.get("identifier"), txt.get("authTag")) else { continue };
            if !PeerDevice::validate_auth_tag(irk, id, tag) { continue }
            match ip.parse::<IpAddr>() {
                // Without its interface, such an address leads nowhere.
                Ok(IpAddr::V6(v)) if v.is_unicast_link_local() => return Some(SocketAddrV6::new(v, port, 0, face as u32).into()),
                Ok(ip) => return Some((ip, port).into()),
                Err(_) => {}
            }
        }
    }
}

/// Waits until it can be reached again. Nothing runs meanwhile: the network says
/// when it comes back.
pub async fn appears() {
    let Some(irk) = RpPairingFile::read_from_file(data_dir().join("pairing.plist")).await.ok().and_then(|p| p.alt_irk) else { return std::future::pending().await };
    let Ok(mut seen) = Seen::start().await else { return std::future::pending().await };
    // What Avahi remembers was tried just now.
    let start = Instant::now();
    while let Some(to) = seen.next(&irk).await { if start.elapsed() > Duration::from_secs(2) && dial(to, Duration::from_secs(3)).await.is_ok() { return } }
    std::future::pending().await
}

async fn dial(to: SocketAddr, most: Duration) -> Res<TcpStream> {
    let s = timeout(most, TcpStream::connect(to)).await.map_err(|_| "notfound")?.map_err(|_| "notfound")?;
    s.set_nodelay(true)?;
    // Out of reach, the iPhone says nothing, and Linux would wait a quarter of
    // an hour. What is sent all along makes the silence tell.
    let own = socket2::SockRef::from(&s);
    own.set_tcp_user_timeout(Some(Duration::from_secs(4)))?;
    own.set_tcp_keepalive(&socket2::TcpKeepalive::new().with_time(Duration::from_secs(4)).with_interval(Duration::from_secs(2)))?;
    Ok(s)
}

/// The iPhone keeps what doesn't fill a packet until all it sent is confirmed, and
/// Linux likes to confirm late, by up to 40 ms: a picture then came with the next
/// one, or with the one after. Confirmed as soon as all that came is read, each
/// comes on its own.
#[derive(Debug)]
struct Prompt { way: TcpStream, fresh: bool }

impl AsyncRead for Prompt {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, to: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let before = to.filled().len();
        let r = Pin::new(&mut self.way).poll_read(cx, to);
        self.fresh |= to.filled().len() > before;
        if r.is_pending() && std::mem::take(&mut self.fresh) {
            #[cfg(feature = "trial")]
            if crate::trial::late() { return r }
            let _ = socket2::SockRef::from(&self.way).set_tcp_quickack(true);
        }
        r
    }
}
impl AsyncWrite for Prompt {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, from: &[u8]) -> Poll<io::Result<usize>> { Pin::new(&mut self.way).poll_write(cx, from) }
    fn poll_write_vectored(mut self: Pin<&mut Self>, cx: &mut Context<'_>, from: &[io::IoSlice<'_>]) -> Poll<io::Result<usize>> { Pin::new(&mut self.way).poll_write_vectored(cx, from) }
    fn is_write_vectored(&self) -> bool { self.way.is_write_vectored() }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> { Pin::new(&mut self.way).poll_flush(cx) }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> { Pin::new(&mut self.way).poll_shutdown(cx) }
}

/// Where it answered last, if the computer is still at the same place: it is
/// asked at once, while the network is searched.
fn last() -> Option<SocketAddr> {
    let text = std::fs::read_to_string(data_dir().join("last")).ok()?;
    let (them, us) = text.trim().split_once(' ')?;
    let them: SocketAddr = them.parse().ok()?;
    let way = std::net::UdpSocket::bind(if them.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }).ok()?;
    way.connect(them).ok()?;
    (way.local_addr().ok()?.ip().to_string() == us).then_some(them)
}

/// How much had come when it was looked at first, and how many out of their order by then.
#[derive(Default)]
struct Early(Option<(tokio::time::Instant, u64, u32)>);
impl Early {
    /// Whether more of them came since, and still wait for what is missing. Once that has
    /// come, they don't any more: what one was late by is no reason to wait for ever.
    fn waits(&mut self, since: tokio::time::Instant, came: u64, early: u32) -> bool {
        match self.0 { Some((s, c, e)) if (s, c) == (since, came) => early > e, _ => { self.0 = Some((since, came, early)); false } }
    }
}

/// Tells a line where something is held up from one where nobody says anything.
#[derive(Clone)]
pub struct Line(std::sync::Arc<(socket2::Socket, std::sync::Mutex<Early>)>);
impl Line {
    fn of(way: &TcpStream) -> io::Result<Self> { Ok(Self(std::sync::Arc::new((socket2::SockRef::from(way).try_clone()?, Default::default())))) }
    /// Nothing came `since` then, and either nobody confirmed what was sent, not even once
    /// it was sent again, or more and more waits behind something that got lost.
    pub fn stuck(&self, since: tokio::time::Instant) -> bool {
        // How often it had to send again, how much came, and how many out of their order.
        let Some(now) = self.now() else { return false };
        let (again, came, early) = (now[2], u64::from_ne_bytes(now[128..136].try_into().unwrap()), u32::from_ne_bytes(now[224..228].try_into().unwrap()));
        self.0.1.lock().unwrap().waits(since, came, early) || again > 0
    }
    /// How much it was given in all, and whether as much as that has arrived.
    pub fn given(&self) -> u64 {
        let (here, mut waits) = (self.arrived(), 0i32);
        unsafe { libc::ioctl(self.0.0.as_raw_fd(), libc::TIOCOUTQ, &raw mut waits) };
        here.unwrap_or(0) + waits.max(0) as u64
    }
    pub fn has(&self, all: u64) -> bool { self.arrived().is_none_or(|n| n >= all) }
    fn arrived(&self) -> Option<u64> { self.now().map(|now| u64::from_ne_bytes(now[120..128].try_into().unwrap())) }
    /// What the kernel knows of it, as it lays it out.
    fn now(&self) -> Option<[u8; 256]> {
        let mut now = [0u8; 256];
        let mut size = now.len() as libc::socklen_t;
        (unsafe { libc::getsockopt(self.0.0.as_raw_fd(), libc::IPPROTO_TCP, libc::TCP_INFO, now.as_mut_ptr().cast(), &mut size) } == 0).then_some(now)
    }
}

/// The tunnel closes when the control connection is dropped, so it is kept.
pub struct Link { pub net: AdapterHandle, pub rsd: RsdHandshake, pub line: Line, _control: Box<dyn std::any::Any + Send> }

/// Waits for the iPhone at most this long. What is announced outlives it by an
/// hour, and one that sleeps takes a moment to answer: only an answer counts.
pub async fn connect(patience: Duration) -> Res<Link> {
    let pairing = RpPairingFile::read_from_file(data_dir().join("pairing.plist")).await.map_err(|_| "unpaired")?;
    let irk = pairing.alt_irk.clone().ok_or("unpaired")?;
    let end = Instant::now() + patience;
    let mut seen = Seen::start().await.ok();
    let mut known: Vec<SocketAddr> = Vec::new();
    let mut calls = FuturesUnordered::new();
    let call = |to: SocketAddr, wait: u64| async move { sleep(Duration::from_millis(wait)).await; (to, dial(to, Duration::from_secs(3)).await) };
    if let Some(to) = last() { known.push(to); calls.push(call(to, 0)) }
    let mut stranger = false;
    crate::mark!("STEP looking");
    loop {
        tokio::select! {
            found = async { match &mut seen { Some(s) => s.next(&irk).await, None => std::future::pending().await } } => match found {
                Some(to) => if !known.contains(&to) { crate::mark!("STEP found"); known.push(to); calls.push(call(to, 0)) },
                None => seen = None,
            },
            Some((to, answer)) = calls.next() => match answer {
                Ok(s) => {
                    crate::mark!("STEP reached");
                    match timeout(Duration::from_secs(8), open(to, s, pairing.clone())).await {
                        Ok(Ok(link)) => return Ok(link),
                        Ok(Err(e)) if e.to_string() == "stranger" => stranger = true,
                        _ => calls.push(call(to, 500)),
                    }
                }
                Err(_) => calls.push(call(to, 300)),
            },
            _ = sleep_until(end) => return Err(if stranger { "stranger" } else { "notfound" }.into()),
        }
    }
}

async fn open(to: SocketAddr, first: TcpStream, mut pairing: RpPairingFile) -> Res<Link> {
    let us = first.local_addr()?.ip();
    let mut control = RemotePairingClient::new(RpPairingSocket::new(first), NAME);
    control.attempt_pair_verify().await?;
    control.validate_pairing(&mut pairing).await?; // never pairs again from here
    crate::mark!("STEP recognised");
    let port = control.create_tcp_listener().await?;
    let mut there = to;
    there.set_port(port);
    let way = dial(there, Duration::from_secs(5)).await?;
    let line = Line::of(&way)?;
    let tunnel = connect_tls_psk_tunnel_native(Prompt { way, fresh: false }, control.encryption_key()).await?;
    let i = &tunnel.info;
    let (mine, its, rsd_port, mtu) = (i.client_address.parse()?, i.server_address.parse()?, i.server_rsd_port, i.mtu as usize);
    let mut a = Adapter::new(Box::new(tunnel.into_inner()), mine, its);
    a.set_mss(mtu.min(8192) - 60);
    let mut net = a.to_async_handle();
    crate::mark!("STEP tunnel");
    let rsd = RsdHandshake::new(net.connect(rsd_port).await?).await?;
    crate::mark!("STEP services");
    recognise(&rsd)?;
    let _ = keep("last", format!("{to} {us}").as_bytes());
    Ok(Link { net, rsd, line, _control: Box::new(control) })
}

/// The iPhone checks who this computer is, and nothing so far has checked the
/// iPhone: what announces it can be copied by anyone on the same Wi-Fi, who
/// would then be given the passcode. Its number never leaves the tunnel.
fn recognise(rsd: &RsdHandshake) -> Res<()> {
    let Some(number) = rsd.properties.get("UniqueDeviceID").and_then(|v| v.as_string()) else { return Err("stranger".into()) };
    match std::fs::read_to_string(data_dir().join("phone")) {
        Ok(known) if known.trim() == number => Ok(()),
        Ok(_) => Err("stranger".into()),
        Err(_) => keep("phone", number.as_bytes()),
    }
}

/// The screen and touch services come with the developer image, which the iPhone
/// forgets when iOS is updated, and may when it restarts. Returns true when it had to
/// be loaded. It can take all of it and then say nothing, as one did until it was unlocked
/// by hand: `slow` is called once it takes long, and after `most` it is given up.
pub async fn ensure_image(link: &mut Link, most: Duration, slow: impl FnOnce()) -> Res<bool> {
    if link.rsd.services.contains_key(SCREEN) { return Ok(false) }
    let work = async {
        if installed_ddi(&mut link.net, &mut link.rsd).await?.is_none() {
            if !has_image() { return Err("noddi".into()) }
            let assets = Cryptex1Assets::load(data_dir().join("ddi").to_str().ok_or("path")?).await?;
            install_ddi(&mut link.net, &mut link.rsd, &assets).await?;
        }
        Ok(true)
    };
    held(work, most, slow).await
}

/// Longer than the image takes to get there and to be taken by an iPhone that is open.
const LONG: Duration = Duration::from_secs(20);
async fn held<T>(work: impl Future<Output = Res<T>>, most: Duration, slow: impl FnOnce()) -> Res<T> {
    let mut work = std::pin::pin!(work);
    if let Ok(done) = timeout(LONG.min(most), &mut work).await { return done }
    slow();
    timeout(most.saturating_sub(LONG), work).await.unwrap_or_else(|_| Err("image".into()))
}

#[cfg(test)]
mod tests {
    use tokio::{io::AsyncWriteExt, net::TcpListener};

    use super::*;

    /// One that comes too late holds the others up until it is there, and no longer.
    #[test]
    fn held_up_until_it_is_there() {
        let (mut e, t) = (Early::default(), tokio::time::Instant::now());
        assert_eq!([(100, 7), (100, 7), (100, 9), (100, 9), (400, 9), (400, 9), (400, 10), (700, 10), (700, 10)].map(|(came, early)| e.waits(t, came, early)), [false, false, true, true, false, false, true, false, false]);
        // Heard again since: it begins anew.
        assert_eq!([(1, 12), (1, 12), (1, 13)].map(|(s, early)| e.waits(t + Duration::from_secs(s), 700, early)), [false, false, true]);
    }

    /// The iPhone may keep its answer until it is unlocked by hand: that is said once, and
    /// it is waited for, but not for ever.
    #[tokio::test(start_paused = true)]
    async fn an_answer_that_is_kept() {
        let (told, most) = (std::cell::Cell::new(0), Duration::from_secs(600));
        let after = |s: u64| held(async move { sleep(Duration::from_secs(s)).await; Ok(s) }, most, || told.set(told.get() + 1));
        assert_eq!((after(5).await.unwrap(), told.get()), (5, 0));
        assert_eq!((after(300).await.unwrap(), told.get()), (300, 1));
        let began = Instant::now();
        assert_eq!(after(10_000).await.unwrap_err().to_string(), "image");
        assert_eq!((began.elapsed().as_secs(), told.get()), (600, 2));
        // What it does answer is passed on as it is.
        assert_eq!(held(async { Err::<(), _>("no".into()) }, most, || ()).await.unwrap_err().to_string(), "no");
    }

    /// What was given to it, and what of that has arrived.
    #[tokio::test]
    async fn what_has_arrived() {
        let there = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut way = TcpStream::connect(there.local_addr().unwrap()).await.unwrap();
        let (_other, _) = there.accept().await.unwrap();
        let line = Line::of(&way).unwrap();
        let none = line.given();
        way.write_all(&[7; 1000]).await.unwrap();
        let some = line.given();
        assert_eq!(some - none, 1000);
        for _ in 0..500 { if line.has(some) { break } sleep(Duration::from_millis(1)).await }
        assert!(line.has(some) && !line.has(some + 1) && !line.stuck(tokio::time::Instant::now()));
        // Nobody reads there: once it is full, what comes last doesn't arrive.
        while timeout(Duration::from_millis(50), way.write(&[0; 1 << 16])).await.is_ok() {}
        let all = line.given();
        assert!(all > some && !line.has(all) && line.has(some));
    }
}
