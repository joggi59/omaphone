//! Only built with the `trial` feature: what the iPhone sends, kept in files.
/// FILM=<file> gets what the iPhone shows, seen from so far that nothing can be
/// read: enough to know the lock screen from the passcode's keys.
pub fn film(p: &crate::decoder::Picture) {
    use std::io::Write;
    static FILM: std::sync::OnceLock<Option<std::sync::Mutex<std::fs::File>>> = std::sync::OnceLock::new();
    let Some(f) = FILM.get_or_init(|| std::fs::File::create(std::env::var_os("FILM")?).ok().map(std::sync::Mutex::new)) else { return };
    let (columns, rows, w, h) = (36usize, 40usize, p.width as usize, p.height as usize);
    let line = |r: usize| (0..columns).map(|c| {
        let (mut sum, mut n) = (0usize, 0usize);
        for y in (r * h / rows..(r + 1) * h / rows).step_by(6) { for x in (c * w / columns..(c + 1) * w / columns).step_by(4) { sum += unsafe { *p.planes[0].offset(y as isize * p.strides[0] as isize + x as isize) } as usize; n += 1 } }
        b" .:-=+*#%@"[(sum / n * 10 / 256).min(9)] as char
    }).collect::<String>();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_micros());
    let _ = writeln!(f.lock().unwrap(), "{now}\n{}", (0..rows).map(line).collect::<Vec<_>>().join("\n"));
}

/// 0: nothing is kept. 1: from the next whole picture on. 2: all that comes.
static KEEPS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
/// Only once it is asked to, on a page that may be kept: what came before is
/// nobody's business.
pub fn record() { KEEPS.store(1, std::sync::atomic::Ordering::Relaxed) }
/// The pictures as they come, each after its length, in the file `DUMP` names.
pub fn dump(data: &[u8]) {
    use std::{io::Write, sync::atomic::Ordering::Relaxed};
    match KEEPS.load(Relaxed) { 0 => return, 1 => { if !crate::hevc::whole(data) { return } KEEPS.store(2, Relaxed); crate::mark!("RECORDS from here") } _ => {} }
    static TO: std::sync::OnceLock<Option<std::sync::Mutex<std::fs::File>>> = std::sync::OnceLock::new();
    let Some(f) = TO.get_or_init(|| std::env::var_os("DUMP").and_then(|p| std::fs::File::create(p).ok()).map(std::sync::Mutex::new)) else { return };
    let mut f = f.lock().unwrap();
    let _ = f.write_all(&(data.len() as u32).to_be_bytes()).and_then(|_| f.write_all(data));
}

/// What a trial wants of `name`: the variable's own words, or those of the file it
/// names after an @, which may change on the way.
fn wish(name: &str) -> Option<String> {
    let v = std::env::var(name).ok()?;
    match v.strip_prefix('@') { Some(path) => std::fs::read_to_string(path).ok().map(|t| t.trim().to_owned()), None => Some(v) }
}
/// OMAPHONE_SOUND: the mode the sound is asked for in, by its own numbers.
pub fn sound() -> Option<i64> { let mode = wish("OMAPHONE_SOUND")?.parse().ok()?; eprintln!("omaphone: the sound is asked for in mode {mode}"); Some(mode) }
/// How long a tap lasts at least, in milliseconds: OMAPHONE_TAP.
pub fn tap() -> Option<u64> { let ms = wish("OMAPHONE_TAP")?.parse().ok()?; crate::mark!("TAP {ms}"); Some(ms) }
/// OMAPHONE_QUICK=no: what comes is confirmed when Linux likes, as before.
pub fn late() -> bool {
    static WAS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let late = wish("OMAPHONE_QUICK").is_some_and(|w| w == "no");
    if WAS.swap(late, std::sync::atomic::Ordering::Relaxed) != late { crate::mark!("QUICK {}", !late) }
    late
}
/// OMAPHONE_PACE=no: each picture is shown as soon as it is there, as before.
pub fn hasty() -> bool {
    static WAS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let hasty = wish("OMAPHONE_PACE").is_some_and(|w| w == "no");
    if WAS.swap(hasty, std::sync::atomic::Ordering::Relaxed) != hasty { crate::mark!("PACE {}", !hasty) }
    hasty
}

/// OMAPHONE_ROOM: how much the iPhone is told it may send, in kbit/s.
pub fn room() -> Option<u32> {
    static WAS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let room = wish("OMAPHONE_ROOM")?.parse().ok()?;
    if WAS.swap(room, std::sync::atomic::Ordering::Relaxed) != room { crate::mark!("ROOM {room}") }
    Some(room)
}

/// OMAPHONE_SLOW=yes: as if the network had got too slow for so fine a picture.
pub fn slow() -> bool { wish("OMAPHONE_SLOW").is_some_and(|w| w == "yes") }

/// OMAPHONE_COUNT: what the iPhone is told instead of how many packets came: `real`, the
/// number it gave to the last one itself; `turn.<n>`, how many since the picture was asked
/// for, from nothing again after n; `top.<n>`, never more than n; `from.<n>`, n now, and
/// on from there; `still.<n>`, always n.
pub fn counted(sum: u32, number: u16) -> Option<u32> {
    static WAS: std::sync::Mutex<(String, u32)> = std::sync::Mutex::new((String::new(), 0));
    let word = wish("OMAPHONE_COUNT")?;
    let mut was = WAS.lock().unwrap();
    // Asked for anew, it counts from nothing.
    if was.0 != word || sum < was.1 { *was = (word.clone(), sum); crate::mark!("COUNT {word} at {sum}, number {number}") }
    let (what, n) = word.split_once('.').map_or((word.as_str(), 0), |(w, n)| (w, n.parse().unwrap_or(0)));
    Some(match what { "real" => number as u32, "turn" if n > 0 => sum % n, "top" => sum.min(n), "from" => n + sum - was.1, "still" => n, _ => return None } & 0xffff)
}
/// OMAPHONE_LOST, a file: what brings the iPhone to its passcode isn't done the next time,
/// as if it hadn't noticed: `slide`, only the finger of the first of its two tries; `once`,
/// all of that one; `all`, both. Then nothing is written there any more.
pub fn lost(what: &str) -> bool {
    let lost = wish("OMAPHONE_LOST").is_some_and(|w| w == what);
    if lost { crate::mark!("LOST {what}"); if let Some(f) = std::env::var("OMAPHONE_LOST").ok().as_deref().and_then(|f| f.strip_prefix('@')) { let _ = std::fs::write(f, ""); } }
    lost
}
/// OMAPHONE_BACK: after how many milliseconds the finest picture may come back.
pub fn back() -> Option<std::time::Duration> { wish("OMAPHONE_BACK")?.parse().ok().map(std::time::Duration::from_millis) }

/// OMAPHONE_SIZE: how large the picture is asked for, `<width>x<height>`, or `none`: as large
/// as the iPhone's screen. Else, or as `fit`, as it is anywhere else.
pub fn size() -> Option<Option<(u32, u32)>> {
    match wish("OMAPHONE_SIZE")?.as_str() { "fit" => None, "none" => Some(None), w => { let (w, h) = w.split_once('x')?; Some(Some((w.parse().ok()?, h.parse().ok()?))) } }
}
/// Another way to ask for the picture: OMAPHONE_MODE is what it is for, by its own
/// numbers, and OMAPHONE_TOP the most it may take, in Mbit/s.
pub fn asked() -> Option<idevice::core_device::ScreenVideoOptions> {
    let mut o = idevice::core_device::ScreenVideoOptions::default();
    let (mode, top) = (wish("OMAPHONE_MODE"), wish("OMAPHONE_TOP"));
    if mode.is_none() && top.is_none() { return None }
    if let Some(m) = mode.and_then(|m| m.parse().ok()) { o.mode = m }
    if let Some(t) = top.and_then(|t| t.parse::<u64>().ok()) { for (kind, most, _) in &mut o.ladder { if *kind == 0 { *most = (*most).min(t * 1_000_000) } } }
    Some(o)
}
/// What the iPhone says it will send: how much, how large, and in which way. Not
/// where to, nor who it is.
pub fn answered(v: &plist::Value) {
    const TOLD: [&str; 22] = ["TXMaxBitrate", "TXMinBitrate", "CustomWidth", "CustomHeight", "VideoResolution", "Framerate", "HDRMode", "PixelFormat", "KeyFrameInterval", "TilesPerFrame", "IsltrpEnabled", "VideoStreamMode", "JitterBufferMode", "TxPayloadType", "RxPayloadType", "TxCodecFeatureListString", "RxCodecFeatureListString", "SRTPCipherSuite", "TransportProtocolType", "AccessNetworkType", "RTCPSendInterval", "CaptureSource"];
    match v {
        plist::Value::Dictionary(d) => for (k, v) in d {
            if TOLD.contains(&k.as_str()) { crate::mark!("ANSWER {k} {}", match v { plist::Value::Dictionary(d) => format!("{:?}", d.values().collect::<Vec<_>>()), v => format!("{v:?}") }) }
            else if k == "negotiatorAnswer" && let Some(d) = v.as_data() { offered(d) }
            else { answered(v) }
        },
        plist::Value::Array(a) => for v in a { answered(v) },
        _ => {}
    }
}
/// The other half of the talk, by its numbers.
fn offered(answer: &[u8]) {
    let Ok(plist::Value::Dictionary(d)) = plist::from_bytes::<plist::Value>(answer) else { return };
    if let Some(m) = d.get("avcMediaStreamNegotiatorMode") { crate::mark!("ANSWER mode {m:?}") }
    let Some(blob) = d.get("avcMediaStreamNegotiatorMediaBlob").and_then(|b| b.as_data()) else { return };
    let Ok(plain) = idevice::core_device::unpack_media_blob(blob) else { return };
    let mut said = String::new();
    fields(&plain, &mut said);
    crate::mark!("ANSWER offers {said}");
}
/// Numbers by their fields; a text only when it is a list of features.
fn fields(d: &[u8], to: &mut String) -> bool {
    use std::fmt::Write;
    let mut at = 0;
    let number = |at: &mut usize| { let (mut v, mut by) = (0u64, 0); loop { let b = *d.get(*at)?; *at += 1; v |= ((b & 127) as u64) << by; by += 7; if b < 128 { return Some(v) } if by > 63 { return None } } };
    while at < d.len() {
        let Some(tag) = number(&mut at) else { return false };
        let _ = write!(to, " {}", tag >> 3);
        match tag & 7 {
            0 => match number(&mut at) { Some(v) => { let _ = write!(to, "={v}"); } None => return false },
            2 => {
                let Some(part) = number(&mut at).and_then(|n| d.get(at..at + n as usize)) else { return false };
                at += part.len();
                let mut inside = String::new();
                if part.starts_with(b"FLS") || part.windows(4).any(|w| w == b"FLS;") { let _ = write!(to, "={:?}", String::from_utf8_lossy(part)); }
                else if !part.is_empty() && fields(part, &mut inside) { let _ = write!(to, "({})", inside.trim()); }
                else { let _ = write!(to, "=[{}]", part.len()); }
            }
            1 => at += 8, 5 => at += 4, _ => return false,
        }
    }
    at == d.len()
}

/// What still comes to the port of a picture that was left for another one.
pub async fn left(sock: std::sync::Arc<idevice::tcp::handle::UdpSocketHandle>) {
    let (began, mut count, mut last) = (tokio::time::Instant::now(), 0, std::time::Duration::ZERO);
    while let Ok(Ok(_)) = tokio::time::timeout_at(began + std::time::Duration::from_secs(5), sock.recv()).await { count += 1; last = began.elapsed() }
    crate::mark!("LEFT {count} packets still came for the former one, the last after {} ms", last.as_millis());
}
