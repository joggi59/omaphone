//! Pictures of this computer, for the iPhone's photos. AirDrop needs a Wi-Fi of its own,
//! and nothing else that iOS offers puts them there: they go into its clipboard, and a
//! shortcut that its owner made once keeps them. Nothing is typed nor tapped for that.
use std::{cell::Cell, collections::HashMap, io::Read, time::Duration};

use idevice::{IdeviceError, core_device::{AppServiceClient, GENERAL_PASTEBOARD, PasteboardServiceClient, UTI_JPEG, UTI_PNG}, lockdown::LockdownClient};
use tokio::time::{Instant, sleep, timeout};
use zbus::{Connection, zvariant::Value};

use crate::{bus, fake, link::{self, Link, Res}, session::{Way, Wire}, theme::{Places, Words}, ui::T};

pub struct Photo { pub kind: &'static str, pub bytes: Vec<u8> }
// What it shows is nobody's business.
impl std::fmt::Debug for Photo { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "{} of {}", self.kind, self.bytes.len()) } }

/// What became of them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sent { There, Locked, Lost, /** Not now: it is asked again. */ Later }
const SAID: [(Sent, &str); 3] = [(Sent::There, "there"), (Sent::Locked, "locked"), (Sent::Lost, "lost")];
impl Sent {
    pub fn word(self) -> &'static str { SAID.iter().find(|s| s.0 == self).map_or("later", |s| s.1) }
    pub fn of(word: &str) -> Self { SAID.iter().find(|s| s.1 == word).map_or(Self::Later, |s| s.0) }
}

/// By what it holds, whatever its name says.
pub fn kind(b: &[u8]) -> Option<&'static str> {
    Some(match b {
        [0x89, b'P', b'N', b'G', ..] => UTI_PNG,
        [0xff, 0xd8, 0xff, ..] => UTI_JPEG,
        [b'G', b'I', b'F', b'8', ..] => "com.compuserve.gif",
        [_, _, _, _, b'f', b't', b'y', b'p', b'h', b'e', b'i', b'c' | b'x', ..] => "public.heic",
        [_, _, _, _, b'f', b't', b'y', b'p', b'm', b'i', b'f', b'1', ..] => "public.heif",
        _ => return None,
    })
}

/// In one go: all of it is held in memory, here and there.
pub const MOST: u64 = 100 << 20;

/// What the iPhone takes of these files: all of them, or none.
pub fn read(files: &[String]) -> Result<Vec<Photo>, &'static str> {
    let (mut all, mut left) = (Vec::new(), MOST);
    for f in files {
        let mut bytes = Vec::new();
        std::fs::File::open(f).and_then(|f| f.take(left + 1).read_to_end(&mut bytes)).map_err(|_| T("This picture can't be read."))?;
        left = left.checked_sub(bytes.len() as u64).ok_or(T("That is too much at once."))?;
        all.push(Photo { kind: kind(&bytes).ok_or(T("The iPhone only takes pictures: PNG, JPEG, HEIC or GIF."))?, bytes });
    }
    Ok(all)
}

/// How long they may take, on a slow network.
pub fn patience(photos: &[Photo]) -> Duration { Duration::from_secs(3 + (photos.iter().map(|p| p.bytes.len()).sum::<usize>() >> 20) as u64) }

pub async fn put(client: &mut PasteboardServiceClient<Wire>, photos: &[Photo]) -> Result<(), IdeviceError> { client.set_items(&photos.iter().map(|p| (p.kind, &p.bytes[..])).collect::<Vec<_>>(), GENERAL_PASTEBOARD).await }

/// Runs the shortcut. Its name is one word that no keyboard corrects, with the capital
/// letter an iPhone gives it.
pub async fn keep(apps: &mut AppServiceClient<Wire>) -> Result<(), IdeviceError> { apps.open_url("com.apple.shortcuts", "shortcuts://run-shortcut?name=Photo&input=clipboard").await.map(|_| ()) }

/// A link of its own, when the mirror is closed.
struct Own { way: Way, _link: Link }
impl Own {
    async fn open() -> Res<Self> {
        let mut l = link::connect(Duration::from_secs(14)).await?;
        if link::ensure_image(&mut l, Duration::from_secs(60), || ()).await? { drop(l); l = link::connect(Duration::from_secs(30)).await?; }
        Ok(Self { way: Way { net: l.net.clone(), rsd: l.rsd.clone() }, _link: l })
    }
    async fn send(&mut self, photos: &[Photo]) -> Res<Sent> {
        let locked = async { Ok::<_, IdeviceError>(self.way.to::<LockdownClient>().await?.get_value(Some("PasswordProtected"), None).await?.as_boolean()) };
        if timeout(Duration::from_secs(3), locked).await?? == Some(true) { return Ok(Sent::Locked) }
        let work = async { put(&mut self.way.to().await?, photos).await };
        timeout(patience(photos), work).await??;
        timeout(Duration::from_secs(5), async { keep(&mut self.way.to().await?).await }).await??;
        Ok(Sent::There)
    }
}

/// Over the mirror's own link while it is open: two of them would only share the network.
async fn send(desk: Option<&Connection>, files: &[String], own: &mut Option<Own>) -> Result<Sent, &'static str> {
    if let Some(b) = desk && let Some(sent) = bus::photos(b, files).await { return Ok(sent) }
    let photos = read(files)?;
    if fake::wanted() { return Ok(fake::photos(&photos).await) }
    // What was held up may be another iPhone's fault, or the network's: from the start.
    let work = async { if own.is_none() { *own = Some(Own::open().await?) } own.as_mut().expect("just made").send(&photos).await };
    let e = match work.await { Ok(s) => return Ok(s), Err(e) => e };
    *own = None;
    eprintln!("omaphone: {e}");
    match e.to_string().as_str() {
        "unpaired" => Err(T("No iPhone is paired with this computer yet.")), "noddi" => Err(T("The developer image for iOS is missing from ~/.local/share/omaphone/ddi.")),
        "notfound" => Err(T("Your iPhone can't be found. It has to be on the same Wi-Fi as this computer.")),
        "stranger" => Err(T("Another device answers in your iPhone's place. Nothing was sent to it.")),
        "image" => Err(T("Your iPhone didn't take the developer image. Unlock it, leave its screen on, and try again.")),
        _ => Ok(Sent::Lost),
    }
}

/// How long an iPhone is waited for that is locked.
const WAITS: Duration = Duration::from_secs(60);

async fn all(desk: Option<&Connection>, files: &[String], told: &Cell<Option<&'static str>>) -> Result<(), &'static str> {
    read(files)?;
    let (end, mut own, mut lost) = (Instant::now() + WAITS, None, false);
    loop {
        match send(desk, files, &mut own).await? {
            Sent::There => return Ok(()),
            Sent::Lost if std::mem::replace(&mut lost, true) => return Err(T("The picture could not be sent.")),
            Sent::Locked if Instant::now() > end => return Err(T("The iPhone stayed locked: nothing was sent.")),
            Sent::Locked => told.set(Some(T("Unlock the iPhone: the picture goes as soon as it is open."))),
            Sent::Later if Instant::now() > end => return Err(T("The picture could not be sent.")),
            Sent::Lost | Sent::Later => {}
        }
        sleep(Duration::from_millis(700)).await;
    }
}

/// A word on the desktop, in place of the one before.
async fn says(desk: Option<&Connection>, words: &Words, last: &mut u32, what: &str) {
    const NOTES: (&str, &str) = ("org.freedesktop.Notifications", "/org/freedesktop/Notifications");
    let Some(bus) = desk else { return };
    let hints = HashMap::from([("desktop-entry", Value::from("omaphone")), ("transient", true.into())]);
    let sent = timeout(Duration::from_secs(2), bus.call_method(Some(NOTES.0), NOTES.1, Some(NOTES.0), "Notify", &("Omaphone", *last, "omaphone", words.say(what), "", [""; 0].as_slice(), hints, -1i32))).await;
    if let Ok(Ok(id)) = sent { *last = id.body().deserialize().unwrap_or(0) }
}

/// Sends them, and tells on the desktop what comes of it: whoever clicked has nothing
/// else to look at.
pub async fn run(files: Vec<String>) -> Res<()> {
    let (words, desk, mut last) = (Words::read(&Places::default()), Connection::session().await.ok(), 0);
    let files: Vec<String> = files.iter().map(|f| std::fs::canonicalize(f).ok().and_then(|p| p.to_str().map(str::to_owned)).unwrap_or(f.clone())).collect();
    let told = Cell::new(None);
    let mut work = std::pin::pin!(all(desk.as_ref(), &files, &told));
    let (mut now, slow) = (None, Instant::now() + Duration::from_secs(1));
    let end = loop {
        tokio::select! {
            r = &mut work => break r,
            _ = sleep(Duration::from_millis(100)) => {
                let what = told.get().or((Instant::now() > slow).then_some(T("Sending to the iPhone…")));
                if what != now { now = what; if let Some(w) = what { says(desk.as_ref(), &words, &mut last, w).await } }
            }
        }
    };
    says(desk.as_ref(), &words, &mut last, end.err().unwrap_or(T("Sent to the iPhone."))).await;
    end.map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_takes() {
        for (b, k) in [
            (&b"\x89PNG\r\n\x1a\n"[..], Some("public.png")), (b"\xff\xd8\xff\xe0..JFIF", Some("public.jpeg")), (b"GIF89a", Some("com.compuserve.gif")),
            (b"\0\0\0\x18ftypheic", Some("public.heic")), (b"\0\0\0\x18ftypheix", Some("public.heic")), (b"\0\0\0\x18ftypmif1", Some("public.heif")),
            (b"\0\0\0\x18ftypisom", None), (b"%PDF-1.7", None), (b"\x89PN", None), (b"", None),
        ] { assert_eq!(kind(b), k, "{b:?}") }
    }

    #[test]
    fn all_of_them_or_none() {
        let place = std::env::temp_dir().join(format!("omaphone-photos-{}", std::process::id()));
        std::fs::create_dir_all(&place).unwrap();
        let file = |name: &str, b: &[u8]| { let p = place.join(name); std::fs::write(&p, b).unwrap(); p.to_str().unwrap().to_owned() };
        // Its name doesn't count.
        let (a, b, text) = (file("a.txt", b"\x89PNG one"), file("b é.jpg", b"\xff\xd8\xff two"), file("c.png", b"words"));
        let took = read(&[a.clone(), b.clone()]).ok().unwrap();
        assert_eq!(took.iter().map(|p| (p.kind, &p.bytes[..])).collect::<Vec<_>>(), [("public.png", &b"\x89PNG one"[..]), ("public.jpeg", b"\xff\xd8\xff two")]);
        assert_eq!(patience(&took), Duration::from_secs(3));
        assert!(read(&[a.clone(), text]).err().unwrap().contains("only takes pictures"));
        assert!(read(&[a.clone(), format!("{b}.gone")]).err().unwrap().contains("can't be read"));
        assert!(read(&[place.to_str().unwrap().into()]).err().unwrap().contains("can't be read"));
        // One that is too large isn't read to its end.
        let large = file("d.png", b"\x89PNG");
        std::fs::File::options().write(true).open(&large).unwrap().set_len(MOST + (1 << 30)).unwrap();
        assert!(read(&[a, large]).err().unwrap().contains("too much"));
        std::fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn a_word_for_each() { for s in [Sent::There, Sent::Locked, Sent::Lost, Sent::Later] { assert_eq!(Sent::of(s.word()), s) } }
}
