//! What the desktop has chosen: its colours, the size of its text, how round its
//! corners are, its language. All of it is followed as it changes, by the word
//! of the kernel: nothing is asked again and again.
use std::{collections::HashMap, os::fd::{AsRawFd, FromRawFd, OwnedFd}, path::{Path, PathBuf}};

use crate::draw::Rgb;

pub fn home() -> PathBuf { std::env::var_os("HOME").map_or_else(|| "/".into(), PathBuf::from) }

#[derive(Clone, PartialEq, Debug)]
pub struct Theme { colours: HashMap<String, Rgb>, pub text: f32, pub radius: f32 }

// Without Omarchy: a dark surface and Omarchy's fallback yellow.
const FALLBACK: [(&str, u32); 6] = [("accent", 0xFFD60A), ("background", 0x0E0E10), ("foreground", 0xE6E6E9), ("red", 0xF7768E), ("magenta", 0xBB9AF7), ("cyan", 0x7DCFFF)];
// Older and hand-made themes name some colours differently.
const ALIASES: [&[&str]; 5] = [&["background", "bg", "color0"], &["foreground", "fg", "color7"], &["red", "color1"], &["magenta", "color5", "purple"], &["cyan", "color6"]];

fn rgb(v: u32) -> Rgb { [(v >> 16 & 255) as f32 / 255.0, (v >> 8 & 255) as f32 / 255.0, (v & 255) as f32 / 255.0] }

/// Every `key = "#rrggbb"`, quoted or bare, with or without a comment.
fn colours(text: &str) -> HashMap<String, Rgb> {
    let mut all = HashMap::new();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim().trim_start_matches(['"', '\'']);
        let Some(hex) = value.strip_prefix('#').and_then(|v| v.get(..6)) else { continue };
        if value.get(7..8).is_some_and(|c| c.chars().all(|c| c.is_ascii_hexdigit())) { continue }
        if let Ok(v) = u32::from_str_radix(hex, 16) { all.insert(key.trim().to_owned(), rgb(v)); }
    }
    for names in ALIASES { for other in &names[1..] { if !all.contains_key(names[0]) && let Some(&c) = all.get(*other) { all.insert(names[0].into(), c); } } }
    all
}

/// `base-size` under `[font]` in a shell.toml.
fn base_size(path: &Path) -> Option<f32> {
    let mut font = false;
    for line in std::fs::read_to_string(path).ok()?.lines().map(str::trim) {
        if line.starts_with('[') { font = line.starts_with("[font]") }
        else if font && let Some(v) = line.strip_prefix("base-size").and_then(|v| v.trim_start().strip_prefix('=')) { return v.trim().split(|c: char| !c.is_ascii_digit()).next()?.parse().ok() }
    }
    None
}

impl Theme {
    pub fn read(places: &Places, radius: f32) -> Self {
        let size = base_size(&places.config.join("shell.toml")).or_else(|| base_size(&places.state.join("theme/shell.toml"))).filter(|&s| s > 0.0);
        Self { colours: colours(&std::fs::read_to_string(places.state.join("theme/colors.toml")).unwrap_or_default()), text: size.map_or(12.0, |s| s.clamp(8.0, 24.0)), radius }
    }
    pub fn colour(&self, name: &str) -> Rgb { self.colours.get(name).copied().unwrap_or_else(|| rgb(FALLBACK.iter().find(|f| f.0 == name).map_or(0xE6E6E9, |f| f.1))) }
    pub fn back(&self) -> Rgb { self.colour("background") }
    pub fn front(&self) -> Rgb { self.colour("foreground") }
    pub fn accent(&self) -> Rgb { self.colour("accent") }
    /// Black or white, whichever reads on the accent.
    pub fn on_accent(&self) -> Rgb {
        let line = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        let a = self.accent();
        if 0.2126 * line(a[0]) + 0.7152 * line(a[1]) + 0.0722 * line(a[2]) > 0.179 { [0.0; 3] } else { [1.0; 3] }
    }
}

/// The desktop's words, in its language.
#[derive(Default, PartialEq, Clone)]
pub struct Words { said: HashMap<String, String>, pub language: String, pub right_to_left: bool }
const CATALOGS: [(&str, &str); 2] = [("en", include_str!("i18n/en.json")), ("fr", include_str!("i18n/fr.json"))];
impl Words {
    pub fn read(places: &Places) -> Self { Self::of(std::fs::read_to_string(places.config.join("language")).ok().and_then(|t| t.lines().next().map(|l| l.trim().to_owned())).unwrap_or_default()) }
    pub fn of(code: String) -> Self {
        let mut parts = code.split('-');
        let base = parts.next().unwrap_or("");
        let fine = (2..=3).contains(&base.len()) && base.bytes().all(|b| b.is_ascii_lowercase()) && parts.next().is_none_or(|r| r.len() == 2 && r.bytes().all(|b| b.is_ascii_alphabetic())) && parts.next().is_none();
        let code = if fine { code.clone() } else { "en".into() };
        let base = code.split('-').next().unwrap().to_owned();
        let mut said = HashMap::new();
        // A missing string falls back toward English one step at a time.
        for wanted in ["en", &base, &code] { for (_, text) in CATALOGS.iter().filter(|c| c.0 == wanted) { said.extend(serde_json::from_str::<HashMap<String, String>>(text).expect("a catalog").into_iter().filter(|e| !e.1.is_empty())) } }
        Self { said, right_to_left: ["ar", "he", "fa", "ur"].contains(&base.as_str()), language: code }
    }
    pub fn say<'a>(&'a self, english: &'a str) -> &'a str { debug_assert!(self.said.is_empty() || self.said.contains_key(english), "{english}"); self.said.get(english).map_or(english, String::as_str) }
    pub fn percent(&self, part: f32) -> String { self.say("%1%").replacen("%1", &format!("{:.0}", part * 100.0), 1) }
}

/// Where the desktop keeps its choices.
#[derive(Clone)]
pub struct Places { pub state: PathBuf, pub config: PathBuf }
impl Default for Places { fn default() -> Self { let h = home(); Self { state: h.join(".local/state/omarchy/current"), config: h.join(".config/omarchy") } } }

/// Says when one of them may have changed.
pub struct Watch { fd: OwnedFd, places: Places }
impl Watch {
    pub fn new(places: Places) -> Self { let w = Self { fd: unsafe { OwnedFd::from_raw_fd(libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC)) }, places }; w.arm(); w }
    pub fn fd(&self) -> i32 { self.fd.as_raw_fd() }
    /// A theme switch replaces files and links, so what holds them is watched,
    /// and all of it again after each change. The nearest folder there is stands
    /// for one that isn't: Omarchy may come later.
    fn arm(&self) {
        for d in [self.places.state.join("theme"), self.places.state.clone(), self.places.config.clone()] {
            let Some(d) = d.ancestors().find(|d| d.exists()) else { continue };
            use std::os::unix::ffi::OsStrExt;
            let Ok(path) = std::ffi::CString::new(d.as_os_str().as_bytes()) else { continue };
            unsafe { libc::inotify_add_watch(self.fd.as_raw_fd(), path.as_ptr(), libc::IN_CLOSE_WRITE | libc::IN_CREATE | libc::IN_MOVED_TO | libc::IN_DELETE | libc::IN_MOVE_SELF | libc::IN_DELETE_SELF) };
        }
    }
    /// True when something did.
    pub fn read(&self) -> bool {
        let mut room = [0u8; 4096];
        let mut any = false;
        while unsafe { libc::read(self.fd.as_raw_fd(), room.as_mut_ptr().cast(), room.len()) } > 0 { any = true }
        if any { self.arm() }
        any
    }
}

/// What the user chose here, kept from one time to the next.
#[derive(Clone, PartialEq, Debug)]
pub struct Settings { pub clipboard: bool, pub frame: String, pub colour: u32, pub height: f32, pub light: u8, pub volume: f32, pub muted: bool, pub speed: f32, pub pixels: (i32, i32) }
impl Default for Settings { fn default() -> Self { Self { clipboard: true, frame: "auto".into(), colour: 0, height: 820.0, light: 0, volume: 1.0, muted: false, speed: 1.0, pixels: (1320, 2868) } } }
/// The least and the most the touchpad's speed can be.
pub const SPEEDS: (f32, f32) = (0.5, 2.0);
pub const FRAMES: [&str; 7] = ["auto", "silver", "black", "blue", "orange", "theme", "none"];
impl Settings {
    /// How loud it is now.
    pub fn loud(&self) -> f32 { if self.muted { 0.0 } else { self.volume } }
    pub fn path() -> PathBuf { std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home().join(".config"), PathBuf::from).join("omaphone/omaphone.conf") }
    pub fn read(path: &Path) -> Self {
        let mut s = Self::default();
        for line in std::fs::read_to_string(path).unwrap_or_default().lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            match k.trim() {
                "clipboard" => s.clipboard = v != "false",
                "frame" if FRAMES.contains(&v) => s.frame = v.into(),
                "phoneColor" => s.colour = v.parse().unwrap_or(0),
                "phoneHeight" => s.height = v.parse().unwrap_or(s.height).clamp(360.0, 2868.0),
                "light" => s.light = v.parse().unwrap_or(0).min(16),
                "speed" => s.speed = v.parse::<f32>().ok().filter(|v| v.is_finite()).unwrap_or(1.0).clamp(SPEEDS.0, SPEEDS.1),
                "phoneScreen" => if let Some((w, h)) = v.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))) && (300..5000).contains(&w) && (300..5000).contains(&h) { s.pixels = (w, h) },
                "muted" => s.muted = v == "true",
                "volume" => s.volume = v.parse().unwrap_or(1.0f32).clamp(0.0, 1.0),
                _ => {}
            }
        }
        s
    }
    pub fn write(&self, path: &Path) {
        let text = format!("[General]\nclipboard={}\nframe={}\nlight={}\nmuted={}\nphoneColor={}\nphoneHeight={:.0}\nphoneScreen={}x{}\nspeed={:.1}\nvolume={}\n", self.clipboard, self.frame, self.light, self.muted, self.colour, self.height, self.pixels.0, self.pixels.1, self.speed, self.volume);
        let _ = path.parent().map(std::fs::create_dir_all);
        // Whole or not at all.
        let new = path.with_extension("new");
        if std::fs::write(&new, text).is_ok() { let _ = std::fs::rename(&new, path); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn place() -> (PathBuf, Places) {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!("omaphone-theme-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::create_dir_all(d.join("state/theme")).unwrap();
        std::fs::create_dir_all(d.join("config")).unwrap();
        (d.clone(), Places { state: d.join("state"), config: d.join("config") })
    }
    #[test]
    fn reads_colours_as_themes_write_them() {
        let (d, p) = place();
        std::fs::write(p.state.join("theme/colors.toml"), "accent = \"#102030\" # blue\nbackground='#ffffff'\ncolor7 = #010203\nmode = \"light\"\nlong = \"#11223344\"\n").unwrap();
        let t = Theme::read(&p, 6.0);
        assert_eq!(t.accent(), rgb(0x102030));
        assert_eq!(t.back(), rgb(0xffffff));
        assert_eq!(t.front(), rgb(0x010203));
        assert_eq!(t.on_accent(), [1.0; 3]);
        assert_eq!((t.text, t.radius), (12.0, 6.0));
        std::fs::write(p.state.join("theme/shell.toml"), "[font]\nbase-size = 14\n").unwrap();
        assert_eq!(Theme::read(&p, 0.0).text, 14.0);
        // The user's own size goes before the theme's.
        std::fs::write(p.config.join("shell.toml"), "[bar]\nbase-size = 3\n[font]\nbase-size=11 # px\n").unwrap();
        assert_eq!(Theme::read(&p, 0.0).text, 11.0);
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn falls_back_without_omarchy() { let t = Theme::read(&Places { state: "/nowhere".into(), config: "/nowhere".into() }, 0.0); assert_eq!(t.accent(), rgb(0xFFD60A)); assert_eq!(t.on_accent(), [0.0; 3]) }
    #[test]
    fn hears_a_change_of_theme() {
        let (d, p) = place();
        let w = Watch::new(p.clone());
        assert!(!w.read());
        std::fs::write(p.config.join("language"), "da\n").unwrap();
        assert!(w.read() && !w.read());
        // As Omarchy does it: another folder takes the place of the first.
        std::fs::rename(p.state.join("theme"), p.state.join("old")).unwrap();
        std::fs::create_dir(p.state.join("theme")).unwrap();
        assert!(w.read());
        std::fs::write(p.state.join("theme/colors.toml"), "accent = \"#000000\"").unwrap();
        assert!(w.read());
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn speaks_the_language() {
        assert_eq!(Words::of("fr".into()).say("Close"), "Fermer");
        assert_eq!(Words::of("fr-CA".into()).say("Close"), "Fermer");
        assert_eq!(Words::of("da".into()).say("Close"), "Close");
        assert_eq!(Words::of("../../etc".into()).language, "en");
        assert_eq!(Words::of("fr".into()).percent(0.42), "42\u{202f}%".replace('\u{202f}', &Words::of("fr".into()).say("%1%").replace("%1", "").replace('%', "")));
        assert!(Words::of("ar".into()).right_to_left && !Words::of("fr".into()).right_to_left);
    }
    #[test]
    fn catalogs_are_whole() {
        let en: HashMap<String, String> = serde_json::from_str(CATALOGS[0].1).unwrap();
        for (code, text) in CATALOGS { let c: HashMap<String, String> = serde_json::from_str(text).unwrap(); for (k, v) in &c { assert!(en.contains_key(k), "{code}: {k}"); assert_eq!(k.contains("%1"), v.contains("%1"), "{code}: {k}") } assert_eq!(c.len(), en.len(), "{code}") }
        // Every string the window says is in them, and nothing else is.
        let mut said = std::collections::HashSet::new();
        for file in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "rs") && !p.ends_with("theme.rs")) {
            let text = std::fs::read_to_string(&file).unwrap();
            for part in text.split("say(\"").skip(1).chain(text.split("T(\"").skip(1)) { let k: String = serde_json::from_str(&format!("\"{}\"", { let mut end = 0; let b = part.as_bytes(); while b[end] != b'"' { if b[end] == b'\\' { end += 1 } end += 1 } &part[..end] })).unwrap(); assert!(en.contains_key(&k), "{}: {k}", file.display()); said.insert(k); }
        }
        let idle: Vec<_> = en.keys().filter(|k| *k != "%1%" && !said.contains(*k)).collect();
        assert!(idle.is_empty(), "{idle:?}");
    }
    #[test]
    fn keeps_what_was_chosen() {
        let (d, p) = place();
        let path = p.config.join("deep/omaphone.conf");
        let s = Settings { clipboard: false, frame: "blue".into(), colour: 8, height: 700.0, light: 3, volume: 0.25, muted: true, speed: 1.3, pixels: (1179, 2556) };
        s.write(&path);
        assert_eq!(Settings::read(&path), s);
        // As the first version wrote it, and with nonsense in it.
        std::fs::write(&path, "[General]\nclipboard=true\nframe=pink\nlight=99\nphoneHeight=820\nphoneScreen=12xlarge\nspeed=quick\nvolume=0.5\nother=1\n").unwrap();
        assert_eq!(Settings::read(&path), Settings { light: 16, volume: 0.5, ..Default::default() });
        assert_eq!(Settings::read(Path::new("/nowhere")), Settings::default());
        std::fs::remove_dir_all(d).unwrap();
    }
}
