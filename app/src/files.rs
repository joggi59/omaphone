//! Files of this computer, dropped on the window. What an iPhone takes for a photo goes to
//! its photos, as photo.rs does it. All the rest goes to its Files app: an app that shares
//! its folder there lets a computer write in it, locked or not, and nothing shows on the
//! screen. Never into what is in front: that may be a conversation.
use std::{future::Future, io::Read, path::{Path, PathBuf}, time::Duration};

use idevice::{Idevice, IdeviceError, ReadWrite, RsdService, afc::{AfcClient, opcode::AfcFopenMode}, house_arrest::HouseArrestClient};
use plist::{Dictionary, Value};
use tokio::{sync::mpsc::channel, task::spawn_blocking, time::{Instant, sleep, timeout}};

use crate::{link::Res, photo::{self, Photo, Sent}, session::Way, ui::T};

/// How far it is, or what became of it.
#[derive(Clone, PartialEq, Debug)]
pub enum Parcel {
    /// The iPhone isn't there yet.
    Later,
    /// That part of it is there.
    Goes(f32),
    /// The photos wait for the iPhone to be opened.
    Waits,
    /// So many are in its photos and in its files, there in the folder of that app.
    There { photos: usize, files: usize, folder: String },
    Not(&'static str),
}
pub const LOST: &str = T("The connection was cut: not everything was sent.");

/// What stands at the other end.
pub trait There {
    /// The folder that an app shares, and how the iPhone calls that app.
    fn folder(&mut self) -> impl Future<Output = Res<Option<(AfcClient, String)>>>;
    fn photos(&mut self, photos: Vec<Photo>) -> impl Future<Output = Sent>;
    fn locked(&self) -> bool;
    /// It isn't wanted any more.
    fn enough(&self) -> bool;
}

/// The files of this computer that a drop is about, among what it lists.
pub fn listed(list: &[u8]) -> Vec<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let hex = |b: Option<&u8>| b.and_then(|b| (*b as char).to_digit(16)).map(|d| d as u8);
    list.split(|b| *b == b'\n').map(|l| l.strip_suffix(b"\r").unwrap_or(l)).filter_map(|l| {
        let rest = l.strip_prefix(b"file://")?;
        // Between the slashes there may be the name of this computer.
        let path = &rest[rest.iter().position(|b| *b == b'/')?..];
        let (mut out, mut i) = (Vec::with_capacity(path.len()), 0);
        while i < path.len() {
            match (path[i], hex(path.get(i + 1)), hex(path.get(i + 2))) { (b'%', Some(a), Some(b)) => { out.push(a << 4 | b); i += 3 } (b, ..) => { out.push(b); i += 1 } }
        }
        Some(PathBuf::from(std::ffi::OsString::from_vec(out)))
    }).collect()
}

/// What goes where: photos, and the rest with how large it is.
#[derive(Default, Debug)]
struct Sorted { photos: Vec<String>, files: Vec<(PathBuf, u64)> }
fn sort(all: &[PathBuf]) -> Result<Sorted, &'static str> {
    let (mut out, mut room) = (Sorted::default(), photo::MOST);
    for p in all {
        let bad = |_| T("This file can't be read.");
        let about = std::fs::metadata(p).map_err(bad)?;
        if about.is_dir() { return Err(T("A folder can't be sent. Drop the files it holds.")) }
        // Anything else, such as a device, would never end.
        if !about.is_file() { return Err(T("This file can't be read.")) }
        let mut head = Vec::new();
        std::fs::File::open(p).and_then(|f| f.take(16).read_to_end(&mut head)).map_err(bad)?;
        // Its photos all go through its clipboard at once: what it has no room for goes the other way.
        match p.to_str().filter(|_| photo::kind(&head).is_some() && about.len() <= room) {
            Some(p) => { room -= about.len(); out.photos.push(p.into()) }
            None => out.files.push((p.clone(), about.len())),
        }
    }
    Ok(out)
}

/// In the folder while it isn't all there: Files doesn't show it, and the next one takes it away.
const PART: &str = "/Documents/.omaphone.part";
/// Small enough for the picture and the hand to pass in between.
const BIT: usize = 256 << 10;
/// An iPhone that takes none for so long is gone.
const STALLS: Duration = Duration::from_secs(20);
/// How long its photos wait for it to be opened.
const WAITS: Duration = Duration::from_secs(60);

/// A name that no other has there. One that begins with a dot would never show.
fn free(name: &str, taken: &[String]) -> String {
    let name = match name.trim_start_matches('.') { "" => "file", n => n };
    // Two that only differ by their capitals would be hard to tell apart.
    let same = |a: &str| taken.iter().any(|t| t.to_lowercase() == a.to_lowercase());
    if !same(name) { return name.into() }
    let (stem, kind) = match name.rfind('.') { Some(i) if i > 0 => name.split_at(i), _ => (name, "") };
    (2..).map(|n| format!("{stem} ({n}){kind}")).find(|n| !same(n)).expect("one of them is free")
}

enum Stop { Enough, Unread, Full, Gone(Box<dyn std::error::Error>) }
impl From<IdeviceError> for Stop { fn from(e: IdeviceError) -> Self { Self::Gone(e.into()) } }
impl From<tokio::time::error::Elapsed> for Stop { fn from(e: tokio::time::error::Elapsed) -> Self { Self::Gone(e.into()) } }

async fn soon<T>(what: impl Future<Output = Result<T, IdeviceError>>) -> Result<T, Stop> { Ok(timeout(STALLS, what).await??) }

/// Writes one, and only then gives it its name. Tells each bit that is there.
async fn write(to: &mut AfcClient, from: &Path, taken: &mut Vec<String>, enough: impl Fn() -> bool, mut more: impl FnMut(u64)) -> Result<(), Stop> {
    let mut file = std::fs::File::open(from).map_err(|_| Stop::Unread)?;
    // Read aside: a slow disk must not hold the picture back.
    let (say, mut bits) = channel(4);
    spawn_blocking(move || loop {
        let mut bit = vec![0; BIT];
        let read = file.read(&mut bit).map(|n| { bit.truncate(n); bit });
        let last = read.as_ref().map_or(true, Vec::is_empty);
        if say.blocking_send(read).is_err() || last { return }
    });
    let mut there = soon(to.open(PART, AfcFopenMode::WrOnly)).await?;
    let mut size = 0u64;
    let end = loop {
        if enough() { break Err(Stop::Enough) }
        match bits.recv().await {
            Some(Ok(bit)) if bit.is_empty() => break Ok(()),
            Some(Ok(bit)) => { soon(there.write_entire(&bit)).await?; size += bit.len() as u64; more(bit.len() as u64) }
            _ => break Err(Stop::Unread),
        }
    };
    soon(there.close()).await?;
    if let Err(e) = end { let _ = soon(to.remove(PART)).await; return Err(e) }
    if soon(to.get_file_info(PART)).await?.size as u64 != size { let _ = soon(to.remove(PART)).await; return Err(Stop::Gone("it isn't all there".into())) }
    loop {
        let name = free(&from.file_name().unwrap_or_default().to_string_lossy(), taken);
        let place = format!("/Documents/{name}");
        taken.push(name);
        // An accent can be written in two ways, which are one for iOS, and it would take the place of the other.
        if timeout(STALLS, to.get_file_info(&place)).await?.is_err() { soon(to.rename(PART, place)).await?; return Ok(()) }
    }
}

/// Sends what was dropped, and says all along how far it is.
pub async fn send(all: Vec<PathBuf>, there: &mut impl There, say: impl Fn(Parcel)) {
    say(Parcel::Goes(0.0));
    say(match deliver(all, there, &say).await { Ok(p) => p, Err(why) => Parcel::Not(why) })
}
async fn deliver(all: Vec<PathBuf>, there: &mut impl There, say: &impl Fn(Parcel)) -> Result<Parcel, &'static str> {
    let Sorted { photos, files } = spawn_blocking(move || sort(&all)).await.unwrap_or(Err(T("This file can't be read.")))?;
    let many = (photos.len(), files.len());
    let mut folder = String::new();
    if !files.is_empty() {
        let found = timeout(STALLS, there.folder()).await.unwrap_or_else(|e| Err(e.into()));
        let (mut to, name) = found.map_err(|e| { eprintln!("omaphone: no folder for files: {e}"); LOST })?.ok_or(T("No app of your iPhone shares a folder in Files. Chrome has one."))?;
        folder = name;
        let (whole, mut done, mut told) = (files.iter().map(|f| f.1).sum::<u64>().max(1), 0u64, Instant::now());
        let work = async {
            let mut taken = soon(to.list_dir("/Documents")).await?;
            // One that was cut on its way.
            if taken.iter().any(|n| PART.ends_with(&format!("/{n}"))) { soon(to.remove(PART)).await?; }
            // With some left for the iPhone itself. Not every folder tells.
            if let Ok(Ok(d)) = timeout(STALLS, to.get_device_info()).await && (d.free_bytes as u64) < whole + (200 << 20) { return Err(Stop::Full) }
            for (from, _) in &files {
                write(&mut to, from, &mut taken, || there.enough(), |n| {
                    done += n;
                    if told.elapsed() > Duration::from_millis(80) { told = Instant::now(); say(Parcel::Goes((done as f32 / whole as f32).min(1.0))) }
                }).await?;
            }
            Ok(())
        };
        match work.await {
            Ok(()) => say(Parcel::Goes(1.0)),
            Err(Stop::Enough) => return Err(T("Stopped: not everything was sent.")),
            Err(Stop::Unread) => return Err(T("This file can't be read.")),
            Err(Stop::Full) => return Err(T("There isn't enough room left on the iPhone.")),
            Err(Stop::Gone(e)) => { eprintln!("omaphone: a file didn't get there: {e}"); return Err(LOST) }
        }
    }
    if !photos.is_empty() {
        let (end, mut lost, mut waits) = (Instant::now() + WAITS, false, false);
        loop {
            if there.enough() { return Err(T("Stopped: not everything was sent.")) }
            if !there.locked() {
                if std::mem::take(&mut waits) { say(Parcel::Goes(1.0)) }
                let p = photos.clone();
                let read = spawn_blocking(move || photo::read(&p)).await.unwrap_or(Err(T("This file can't be read.")))?;
                match there.photos(read).await {
                    Sent::There => break,
                    Sent::Lost if std::mem::replace(&mut lost, true) => return Err(T("The picture could not be sent.")),
                    _ => {}
                }
            } else if !std::mem::replace(&mut waits, true) { say(Parcel::Waits) }
            if Instant::now() > end { return Err(if there.locked() { T("The iPhone stayed locked: nothing was sent.") } else { T("The picture could not be sent.") }) }
            sleep(Duration::from_millis(250)).await;
        }
    }
    Ok(Parcel::There { photos: many.0, files: many.1, folder })
}

/// What iOS tells of the apps.
struct Apps(Idevice);
impl RsdService for Apps {
    fn rsd_service_name() -> std::borrow::Cow<'static, str> { "com.apple.mobile.installation_proxy.shim.remote".into() }
    async fn from_stream(stream: Box<dyn ReadWrite>) -> Result<Self, IdeviceError> { let mut i = Idevice::new(stream, ""); i.rsd_checkin().await?; Ok(Self(i)) }
}
impl Apps {
    async fn all(&mut self) -> Result<Dictionary, IdeviceError> {
        let wants: Vec<Value> = ["CFBundleDisplayName", "CFBundleName", "UIFileSharingEnabled", "LSSupportsOpeningDocumentsInPlace"].map(Value::from).into();
        let what = Dictionary::from_iter([("ApplicationType", Value::from("User")), ("ReturnAttributes", wants.into())]);
        self.0.send_plist(Dictionary::from_iter([("Command", Value::from("Lookup")), ("ClientOptions", what.into())]).into()).await?;
        Ok(self.0.read_plist().await?.remove("LookupResult").and_then(Value::into_dictionary).unwrap_or_default())
    }
}

/// Those whose folder is in Files, the likeliest first: where its own downloads are, somebody
/// will look for a file. Then by name, so that it is the same each time.
fn sharing(all: &Dictionary) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = all.iter().filter_map(|(id, a)| {
        let a = a.as_dictionary()?;
        // Some write it as a word.
        let on = |k: &str| a.get(k).is_some_and(|v| v.as_boolean() == Some(true) || v.as_string().is_some_and(|s| ["yes", "true", "1"].contains(&s.to_lowercase().as_str())));
        let name = ["CFBundleDisplayName", "CFBundleName"].iter().find_map(|k| a.get(k)?.as_string().filter(|n| !n.is_empty()))?;
        (on("UIFileSharingEnabled") && on("LSSupportsOpeningDocumentsInPlace")).then(|| (id.clone(), name.to_owned()))
    }).collect();
    out.sort_by_key(|(id, name)| (id != "com.google.chrome.ios", name.to_lowercase()));
    out
}

/// The iPhone's own. What was found once is known for as long as it is there.
#[derive(Default)]
pub struct Folder(Option<(String, String)>);
impl Folder {
    pub async fn open(&mut self, way: &mut Way) -> Res<Option<(AfcClient, String)>> {
        if let Some((id, name)) = &self.0 && let Ok(c) = way.to::<HouseArrestClient>().await?.vend_documents(id.as_str()).await { return Ok(Some((c, name.clone()))) }
        self.0 = None;
        for (id, name) in sharing(&way.to::<Apps>().await?.all().await?) {
            match way.to::<HouseArrestClient>().await?.vend_documents(id.as_str()).await {
                Ok(c) => { self.0 = Some((id, name.clone())); return Ok(Some((c, name))) }
                Err(e) => eprintln!("omaphone: {id} doesn't open its folder: {e}"),
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    #[test]
    fn what_a_drop_lists() {
        let names = |l: &[u8]| listed(l).into_iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(names(b"# from here\r\nfile:///home/a%20b/%C3%A9t%C3%A9.jpg\r\nfile://host/tmp/x\r\n"), ["/home/a b/été.jpg", "/tmp/x"]);
        assert_eq!(names(b"file:///100%/a%zz%4"), ["/100%/a%zz%4"]);
        assert_eq!(names(b"https://example.org/a.png\ntext\nfile://\n\n"), [""; 0]);
        // The end of a line may be missing, and a name need not be a text.
        assert_eq!(listed(b"file:///tmp/%ff")[0].as_os_str().len(), 6);
    }

    #[test]
    fn a_name_of_its_own() {
        let taken = ["a.pdf", "A (2).pdf", "notes", "été.tar.gz"].map(str::to_owned);
        for (n, to) in [("b.pdf", "b.pdf"), ("a.pdf", "a (3).pdf"), ("A.PDF", "A (3).PDF"), ("notes", "notes (2)"), ("Été.tar.gz", "Été.tar (2).gz"), (".env", "env"), ("...", "file"), ("..a.pdf", "a (3).pdf")] { assert_eq!(free(n, &taken), to, "{n}") }
    }

    #[test]
    fn whose_folder_it_is() {
        let app = |name: &str, shares: Value, place: Value| Value::Dictionary(Dictionary::from_iter([("CFBundleDisplayName", Value::from(name)), ("UIFileSharingEnabled", shares), ("LSSupportsOpeningDocumentsInPlace", place)]));
        let mut all = Dictionary::from_iter([("z.last", app("zulu", true.into(), true.into())), ("b.app", app("Beta", "YES".into(), true.into())), ("half", app("Half", true.into(), false.into())), ("none", app("", true.into(), true.into()))]);
        assert_eq!(sharing(&all).iter().map(|a| &a.0[..]).collect::<Vec<_>>(), ["b.app", "z.last"]);
        all.insert("com.google.chrome.ios".into(), app("Chrome", true.into(), true.into()));
        assert_eq!(sharing(&all)[0].1, "Chrome");
    }

    /// The fake iPhone's folder, at the end of a connection as the real one's: see "files" in tests/fake-engine.
    struct Fake { place: PathBuf, how: &'static str, locked: Cell<u32>, photos: RefCell<Vec<(&'static str, usize)>>, answers: RefCell<Vec<Sent>>, enough: Cell<u32> }
    impl Fake {
        fn new(name: &str, how: &'static str) -> Self {
            let place = std::env::temp_dir().join(format!("omaphone-files-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&place);
            std::fs::create_dir_all(place.join("there")).unwrap();
            Self { place, how, locked: 0.into(), photos: Default::default(), answers: Default::default(), enough: u32::MAX.into() }
        }
        fn file(&self, name: &str, holds: &[u8]) -> PathBuf { let p = self.place.join(name); std::fs::write(&p, holds).unwrap(); p }
        fn has(&self) -> Vec<String> { let mut n: Vec<String> = std::fs::read_dir(self.place.join("there")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect(); n.sort(); n }
        async fn send(&mut self, all: &[&PathBuf]) -> Vec<Parcel> { let said = RefCell::new(Vec::new()); send(all.iter().map(|p| p.to_path_buf()).collect(), self, |p| said.borrow_mut().push(p)).await; said.into_inner() }
    }
    impl Drop for Fake { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.place); } }
    impl There for Fake {
        async fn folder(&mut self) -> Res<Option<(AfcClient, String)>> { if self.how == "none" { return Ok(None) } Ok(Some((crate::fake::folder(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fake-engine").as_ref(), &self.place.join("there"), self.how)?, "Chrome".into()))) }
        async fn photos(&mut self, p: Vec<Photo>) -> Sent { self.photos.borrow_mut().extend(p.iter().map(|p| (p.kind, p.bytes.len()))); self.answers.borrow_mut().pop().unwrap_or(Sent::There) }
        fn locked(&self) -> bool { let n = self.locked.get(); self.locked.set(n.saturating_sub(1)); n > 0 }
        fn enough(&self) -> bool { let n = self.enough.get(); self.enough.set(n.saturating_sub(1)); n == 0 }
    }
    fn there(photos: usize, files: usize) -> Option<Parcel> { Some(Parcel::There { photos, files, folder: if files > 0 { "Chrome".into() } else { String::new() } }) }

    #[tokio::test]
    async fn each_goes_where_it_belongs() {
        let mut f = Fake::new("sorts", "");
        let big: Vec<u8> = (0..3_000_000u32).map(|i| (i * 7 + i / 251) as u8).collect();
        let (a, b, c, d) = (f.file("Été 1.pdf", &big), f.file("empty.txt", b""), f.file("photo.bin", b"\x89PNG one"), f.file("film.mov", b"\0\0\0\x14ftypqt  film"));
        let said = f.send(&[&a, &b, &c, &d]).await;
        assert_eq!(said.last().cloned(), there(1, 3), "{said:?}");
        assert_eq!(f.has(), ["empty.txt", "film.mov", "Été 1.pdf"]);
        assert!(std::fs::read(f.place.join("there/Été 1.pdf")).unwrap() == big, "it isn't the same");
        assert_eq!(*f.photos.borrow(), [("public.png", 8)]);
        // It only ever grows.
        let parts: Vec<f32> = said.iter().filter_map(|p| if let Parcel::Goes(p) = p { Some(*p) } else { None }).collect();
        assert!(parts.is_sorted() && parts[0] == 0.0 && *parts.last().unwrap() == 1.0, "{parts:?}");
        // Once more: nothing takes the place of what is there.
        assert_eq!(f.send(&[&a]).await.last().cloned(), there(0, 1));
        assert_eq!(f.has(), ["empty.txt", "film.mov", "Été 1 (2).pdf", "Été 1.pdf"]);
    }

    #[tokio::test]
    async fn what_cant_be_sent() {
        let mut f = Fake::new("refuses", "");
        let (a, folder, gone) = (f.file("a.pdf", b"one"), f.place.join("there"), f.place.join("gone"));
        for (what, why) in [(&folder, "A folder"), (&gone, "can't be read"), (&PathBuf::from("/dev/zero"), "can't be read")] {
            let said = f.send(&[&a, what]).await;
            assert!(matches!(said.last(), Some(Parcel::Not(w)) if w.contains(why)), "{what:?}: {said:?}");
        }
        assert_eq!(f.has(), [""; 0], "all of them, or none");
        for (how, why) in [("none", "shares a folder"), ("full", "enough room"), ("cut 2", "was cut"), ("short", "was cut"), ("refuses", "was cut")] {
            f.how = how;
            let big = f.file("big.bin", &vec![1; 2_000_000]);
            let said = f.send(&[&big]).await;
            assert!(matches!(said.last(), Some(Parcel::Not(w)) if w.contains(why)), "{how}: {said:?}");
            assert!(f.has().iter().all(|n| n == ".omaphone.part"), "{how}: half a file shows: {:?}", f.has());
        }
        // What was cut is taken away by the next one.
        std::fs::write(f.place.join("there/.omaphone.part"), "half").unwrap();
        f.how = "";
        assert_eq!(f.send(&[&a]).await.last().cloned(), there(0, 1));
        assert_eq!(f.has(), ["a.pdf"]);
    }

    #[tokio::test]
    async fn stopped_on_its_way() {
        let mut f = Fake::new("stops", "");
        let big = f.file("big.bin", &vec![1; 4_000_000]);
        f.enough.set(3);
        let said = f.send(&[&big]).await;
        assert!(matches!(said.last(), Some(Parcel::Not(w)) if w.starts_with("Stopped")), "{said:?}");
        assert_eq!(f.has(), [""; 0]);
    }

    #[tokio::test(start_paused = true)]
    async fn photos_wait_for_it_to_be_opened() {
        let mut f = Fake::new("waits", "none");
        let a = f.file("a.jpg", b"\xff\xd8\xff one");
        // Opened after a while.
        f.locked.set(20);
        assert_eq!(f.send(&[&a]).await, [Parcel::Goes(0.0), Parcel::Waits, Parcel::Goes(1.0), there(1, 0).unwrap()]);
        // Never.
        f.locked.set(u32::MAX);
        let (began, said) = (Instant::now(), f.send(&[&a]).await);
        assert!(matches!(said.last(), Some(Parcel::Not(w)) if w.contains("stayed locked")) && (60..62).contains(&began.elapsed().as_secs()), "{said:?}");
        // Lost once it is tried again, and twice it is told.
        f.locked.set(0);
        for (answers, end) in [(vec![Sent::There, Sent::Lost], there(1, 0)), (vec![Sent::Lost, Sent::Lost], Some(Parcel::Not("The picture could not be sent.")))] {
            f.answers.replace(answers);
            assert_eq!(f.send(&[&a]).await.last().cloned(), end);
        }
    }

    #[test]
    fn photos_that_are_too_many_go_as_files() {
        let f = Fake::new("many", "");
        let (a, b) = (f.file("a.jpg", b"\xff\xd8\xff"), f.file("b.jpg", b"\xff\xd8\xff"));
        for p in [&a, &b] { std::fs::File::options().write(true).open(p).unwrap().set_len(photo::MOST * 2 / 3).unwrap() }
        let s = sort(&[a, b.clone()]).unwrap();
        assert_eq!((s.photos.len(), s.files), (1, vec![(b, photo::MOST * 2 / 3)]));
    }
}
