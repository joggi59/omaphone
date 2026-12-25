//! What becomes of a notification of the iPhone on the desktop.
use std::{collections::HashMap, path::PathBuf, time::{Duration, SystemTime}};

use serde::Deserialize;

/// The iPhone says there that it is being watched from a computer. That is for whoever
/// holds it: it is left alone, and isn't repeated here.
pub const WATCHED: &str = "com.apple.RemotePairing.AuditActivityNotifications";
pub const MESSAGES: &str = "com.apple.MobileSMS";

/// ~/.config/omaphone/notifications.json, read again for each notification.
#[derive(Deserialize, Debug, Default)]
#[serde(default)]
pub struct Wishes {
    /// Apps left out.
    pub exclude: Vec<String>,
    /// Apps this computer may tell about by itself: how to know that it does.
    pub told_here: HashMap<String, ToldHere>,
}

#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum ToldHere {
    /// While a window whose class holds this is open.
    Window(String),
    /// While a program of this name runs.
    Process(String),
    /// When this file changes around the same time.
    File(String),
}

impl ToldHere {
    /// How long to hold the card back for an answer.
    pub fn wait(&self) -> Duration { Duration::from_secs(if matches!(self, ToldHere::File(_)) { 20 } else { 0 }) }

    pub fn told(&self, since: SystemTime) -> bool {
        match self {
            ToldHere::Window(class) => std::process::Command::new("hyprctl").args(["clients", "-j"]).output().ok()
                .and_then(|o| serde_json::from_slice::<Vec<serde_json::Value>>(&o.stdout).ok())
                .is_some_and(|w| w.iter().any(|w| w["class"].as_str().is_some_and(|c| c.contains(class.as_str())))),
            ToldHere::Process(name) => std::fs::read_dir("/proc").into_iter().flatten().flatten()
                .any(|p| std::fs::read_to_string(p.path().join("comm")).is_ok_and(|c| c.trim_end() == name)),
            ToldHere::File(path) => {
                let path = path.strip_prefix("~/").map(|p| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(p)).unwrap_or_else(|| path.into());
                std::fs::metadata(path).and_then(|m| m.modified()).is_ok_and(|m| m + Duration::from_secs(20) >= since)
            }
        }
    }
}

impl Wishes {
    pub fn path() -> PathBuf {
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")).join("omaphone/notifications.json")
    }

    pub fn read() -> Self {
        std::fs::read(Self::path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
}

#[derive(Debug, PartialEq)]
pub struct Card { pub title: String, pub body: String, pub passing: bool }

/// The text comes from anyone who can write to this iPhone: nothing in it may
/// act as markup, nor pass for another line of the card.
fn plain(s: &str, most: usize) -> String {
    let mut out = String::new();
    for c in s.trim().chars().filter(|c| !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') && (*c == '\n' || !c.is_control())).take(most) {
        match c { '&' => out.push_str("&amp;"), '<' => out.push_str("&lt;"), '>' => out.push_str("&gt;"), c => out.push(c) }
    }
    out
}

/// A sign-in code is shown, but not kept in the history.
pub fn is_code(text: &str) -> bool {
    let low = text.to_lowercase();
    let said = ["code", "otp", "vérif", "verif", "mot de passe", "password", "passcode", "authentif", "sécurité", "security", "3d secure", "2fa"].iter().any(|w| low.contains(w));
    let digits = text.split(|c: char| !(c.is_alphanumeric() || c == '-')).any(|w| { let n = w.chars().filter(char::is_ascii_digit).count(); (4..=8).contains(&n) && w.chars().filter(|c| c.is_alphabetic()).count() <= 2 })
        || text.as_bytes().windows(7).any(|w| w[3] == b' ' && [0, 1, 2, 4, 5, 6].iter().all(|i| w[*i].is_ascii_digit()));
    said && digits
}

pub fn card(app_name: &str, title: &str, subtitle: &str, text: &str) -> Card {
    let title = if title.trim().is_empty() { app_name } else { title };
    let body = [plain(subtitle, 128), plain(text, 1024)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n");
    // The title isn't markup on the desktop, so it stays as it came.
    Card { title: title.trim().replace(['\n', '\r'], " ").chars().take(128).collect(), body, passing: is_code(&format!("{title} {subtitle} {text}")) }
}

/// Somebody calls: who, then what kind of call it is and through which app. It
/// is worth nothing once it rings no more, so it isn't kept.
pub fn call(app_name: &str, title: &str, text: &str, french: bool) -> Card {
    let text = plain(text, 128);
    let kind = if text.is_empty() { if french { "Appel entrant".into() } else { "Incoming call".into() } } else { text };
    let app = plain(app_name, 64);
    let body = if kind.to_lowercase().contains(&app.to_lowercase()) { kind } else { format!("{kind} · {app}") };
    Card { title: card(app_name, title, "", "").title, body, passing: true }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn keeps_markup_harmless() {
        let c = card("App", "A", "", "<img src=\"https://example.invalid/t\"> & <b>x</b>\u{202e}\u{7}");
        assert_eq!(c.body, "&lt;img src=\"https://example.invalid/t\"&gt; &amp; &lt;b&gt;x&lt;/b&gt;");
    }
    #[test] fn joins_subtitle_and_text() {
        assert_eq!(card("Agenda", "", "Salle 2", "14 h"), Card { title: "Agenda".into(), body: "Salle 2\n14 h".into(), passing: false });
        assert_eq!(card("A", "a\nb", "", "").title, "a b");
    }
    #[test] fn says_who_calls_and_how() {
        assert_eq!(call("Téléphone", "Zoé", "", true), Card { title: "Zoé".into(), body: "Appel entrant · Téléphone".into(), passing: true });
        assert_eq!(call("WhatsApp", "Zoé", "Appel vocal WhatsApp", true).body, "Appel vocal WhatsApp");
        assert_eq!(call("Phone", "", "<b>", false), Card { title: "Phone".into(), body: "&lt;b&gt; · Phone".into(), passing: true });
    }
    #[test] fn knows_a_sign_in_code() {
        for t in ["Votre code est 123456", "G-482913 is your verification code", "Code de sécurité : 123 456", "Votre mot de passe à usage unique : 9081"] { assert!(is_code(t), "{t}") }
        for t in ["Rendez-vous à 1430 demain", "Le code de la route", "Appelle le 0600000000, code promo", "On se voit en 2026 ?"] { assert!(!is_code(t), "{t}") }
    }
    #[test] fn reads_the_wishes() {
        let w: Wishes = serde_json::from_str("{\"exclude\":[\"a.b\"],\"told_here\":{\"c.d\":{\"window\":\"web.example\"}}}").unwrap();
        assert!(w.exclude == ["a.b"]);
        assert_eq!(w.told_here["c.d"], ToldHere::Window("web.example".into()));
    }
    #[test] fn knows_when_this_computer_told_already() {
        let file = std::env::temp_dir().join(format!("omaphone-told-{}", std::process::id()));
        let rule = ToldHere::File(file.to_string_lossy().into());
        assert!(!rule.told(SystemTime::now()));
        std::fs::write(&file, "1").unwrap();
        assert!(rule.told(SystemTime::now()));
        assert!(!rule.told(SystemTime::now() + Duration::from_secs(60)));
        std::fs::remove_file(&file).unwrap();
        assert!(!ToldHere::Process("no-such-program".into()).told(SystemTime::now()));
    }
}
