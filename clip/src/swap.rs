//! One visit to the iPhone, over Wi-Fi: fetches what was copied there, or brings what was
//! copied here, and hangs up. It is a program of its own, so that nothing of it stays.
use std::{io::{Read, Write}, time::Duration};

use idevice::{RsdService, core_device::{DataInclusionPolicy, GENERAL_PASTEBOARD, PasteboardPayload, PasteboardServiceClient, PasteboardSnapshot, UTI_JPEG, UTI_PNG}};
use tokio::time::timeout;

use crate::{board::{Copied, Kind, MOST}, link::{self, Link, Res}};

const SERVICE: &str = "com.apple.coredevice.pasteboardservice";
const ALL: DataInclusionPolicy = DataInclusionPolicy::Threshold(MOST as i64);
const NONE: DataInclusionPolicy = DataInclusionPolicy::Threshold(1);

/// What became of a visit.
#[derive(PartialEq, Debug)]
pub enum Came { Same(i64), New(i64, Option<Copied>), Sent(i64), Mirror }

/// A line that says it, then what was copied, as it is.
pub fn told(c: &Came) -> Vec<u8> {
    match c {
        Came::Mirror => b"mirror\n".to_vec(), Came::Same(n) => format!("same {n}\n").into(), Came::Sent(n) => format!("sent {n}\n").into(),
        Came::New(n, None) => format!("other {n}\n").into(),
        Came::New(n, Some((k, b))) => { let mut all = format!("{} {n}\n", k.word()).into_bytes(); all.extend(b); all }
    }
}
pub fn heard(mut all: Vec<u8>) -> Option<Came> {
    let end = all.iter().position(|b| *b == b'\n')?;
    let head = String::from_utf8(all.drain(..=end).take(end).collect()).ok()?;
    let mut words = head.split(' ');
    let (what, n) = (words.next()?, words.next().and_then(|n| n.parse().ok()));
    Some(match what { "mirror" => Came::Mirror, "same" => Came::Same(n?), "sent" => Came::Sent(n?), "other" => Came::New(n?, None), k => Came::New(n?, Some((Kind::of(k)?, { all.shrink_to_fit(); all }))) })
}

/// What this computer can take of it. A link may come without any text.
fn what(s: &PasteboardSnapshot) -> Option<Copied> {
    let of = |uti: &str| s.items.iter().flat_map(|i| &i.data).find_map(|e| match &e.payload { PasteboardPayload::Inline(b) if e.uti == uti && !b.is_empty() => Some(b.clone()), _ => None });
    let link = || of("public.url").and_then(|b| String::from_utf8(b).ok()).filter(|u| u.contains(':') && !u.contains(char::is_whitespace) && !u.starts_with("bplist"));
    if let Some(t) = s.text().filter(|t| !t.is_empty()).or_else(link) { return Some((Kind::Text, t.into_bytes())) }
    of(UTI_PNG).map(|b| (Kind::Png, b)).or_else(|| of(UTI_JPEG).map(|b| (Kind::Jpeg, b)))
}

/// The mirror does all this itself while it is open.
async fn mirror() -> bool {
    let asked = async { zbus::fdo::DBusProxy::new(&zbus::Connection::session().await?).await?.name_has_owner("org.omaphone.Mirror".try_into().expect("a name")).await.map_err(zbus::Error::from) };
    matches!(timeout(Duration::from_secs(2), asked).await, Ok(Ok(true)))
}

async fn reach() -> Res<Link> {
    let mut l = link::connect(Duration::from_secs(6)).await?;
    // After it has restarted, the iPhone may have forgotten this.
    if !l.rsd.services.contains_key(SERVICE) && link::ensure_image(&mut l, Duration::from_secs(60), || ()).await? { drop(l); l = link::connect(Duration::from_secs(30)).await? }
    Ok(l)
}

async fn count(c: &mut PasteboardServiceClient<Box<dyn idevice::ReadWrite>>) -> Res<i64> { Ok(c.get_with_policy(GENERAL_PASTEBOARD, NONE).await?.change_count.ok_or("it doesn't count")?) }

async fn visit(known: Option<i64>, brings: Option<Copied>) -> Res<Came> {
    let mut l = reach().await?;
    let work = async {
        let mut c = PasteboardServiceClient::connect_rsd(&mut l.net, &mut l.rsd).await?;
        if let Some((kind, bytes)) = brings {
            match kind {
                Kind::Text => c.set_text(std::str::from_utf8(&bytes)?, GENERAL_PASTEBOARD).await?,
                Kind::Png => c.set_image(&bytes, UTI_PNG, GENERAL_PASTEBOARD).await?,
                Kind::Jpeg => c.set_image(&bytes, UTI_JPEG, GENERAL_PASTEBOARD).await?,
            }
            return Ok(Came::Sent(count(&mut c).await?));
        }
        let now = count(&mut c).await?;
        if Some(now) == known { return Ok(Came::Same(now)) }
        let s = c.get_with_policy(GENERAL_PASTEBOARD, ALL).await?;
        // Which kinds there were, never what they hold.
        #[cfg(feature = "trial")]
        eprintln!("{:?}", s.items.iter().map(|i| (&i.types, i.data.iter().map(|e| (&e.uti, matches!(e.payload, PasteboardPayload::Inline(_)))).collect::<Vec<_>>())).collect::<Vec<_>>());
        Ok(Came::New(s.change_count.unwrap_or(now), what(&s)))
    };
    timeout(Duration::from_secs(12), work).await.map_err(|_| "it took too long")?
}

/// `pull <number of the last change that is known>`, or `push <kind>` with it on the input.
pub fn run(words: &[&str]) -> Res<()> {
    let (known, brings) = match words {
        ["pull", n] => (n.parse().ok(), None),
        ["push", k] => { let mut b = Vec::new(); std::io::stdin().take(MOST as u64 + 1).read_to_end(&mut b)?; (None, Some((Kind::of(k).ok_or("what kind?")?, b))) }
        _ => return Err("pull or push?".into()),
    };
    let work = async { if mirror().await { Ok(Came::Mirror) } else { visit(known, brings).await } };
    let came = tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(work)?;
    Ok(std::io::stdout().write_all(&told(&came))?)
}

/// The address of the paired iPhone, as Bluetooth knows it.
pub fn who() -> Res<()> {
    type Objects = std::collections::HashMap<zbus::zvariant::OwnedObjectPath, std::collections::HashMap<String, std::collections::HashMap<String, zbus::zvariant::OwnedValue>>>;
    let ask = async {
        let bus = zbus::Connection::system().await?;
        bus.call_method(Some("org.bluez"), "/", Some("org.freedesktop.DBus.ObjectManager"), "GetManagedObjects", &()).await?.body().deserialize::<Objects>()
    };
    let all = tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(async { timeout(Duration::from_secs(5), ask).await })??;
    let word = |d: &std::collections::HashMap<String, zbus::zvariant::OwnedValue>, k: &str| d.get(k).and_then(|v| String::try_from(v.clone()).ok());
    let phone = all.values().filter_map(|i| i.get("org.bluez.Device1")).find(|d| word(d, "Icon").as_deref() == Some("phone") && d.get("Paired").is_some_and(|v| bool::try_from(v).unwrap_or(false))).and_then(|d| word(d, "Address"));
    println!("{}", phone.ok_or("no iPhone is paired over Bluetooth")?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use idevice::core_device::{PasteboardEntry, PasteboardItem};
    use super::*;
    #[test]
    fn told_and_heard() {
        for c in [Came::Same(7), Came::Sent(8), Came::Mirror, Came::New(9, None), Came::New(10, Some((Kind::Text, "deux\nlignes é".into()))), Came::New(11, Some((Kind::Jpeg, vec![0xFF, 0xD8, b'\n', 0])))] { assert_eq!(heard(told(&c)), Some(c)) }
        for no in [&b""[..], b"text 3", b"same\n", b"what 3\n", b"\xff\n"] { assert_eq!(heard(no.to_vec()), None) }
    }
    #[test]
    fn what_can_be_taken() {
        let of = |all: &[(&str, &[u8])]| what(&PasteboardSnapshot { pasteboard_name: None, change_count: Some(1), items: vec![PasteboardItem { index: 0, types: vec![], data: all.iter().map(|(uti, b)| PasteboardEntry { uti: uti.to_string(), payload: PasteboardPayload::Inline(b.to_vec()) }).collect() }] });
        let text = |t: &str| Some((Kind::Text, t.as_bytes().to_vec()));
        assert_eq!(of(&[("public.utf8-plain-text", "café".as_bytes()), ("public.url", b"https://a.b/c")]), text("café"));
        assert_eq!(of(&[("public.url", b"https://a.b/c")]), text("https://a.b/c"));
        assert_eq!(of(&[("public.jpeg", b"j"), ("public.png", b"p")]), Some((Kind::Png, b"p".to_vec())));
        assert_eq!(of(&[("public.heic", b"h"), ("public.jpeg", b"j")]), Some((Kind::Jpeg, b"j".to_vec())));
        for no in [&[("public.url", &b"bplist00https://a.b"[..])][..], &[("public.heic", b"h")], &[]] { assert_eq!(of(no), None) }
    }
}
