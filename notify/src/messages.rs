//! Answers to messages (SMS and iMessage), over the Bluetooth service made for
//! cars (MAP). The address answered to is read from the message itself, and
//! only when a single recent message matches what the card shows.
use std::{collections::HashMap, io::Write, os::unix::fs::OpenOptionsExt, sync::atomic::{AtomicU32, Ordering::Relaxed}, time::Duration};

use futures_util::StreamExt;
use tokio::{sync::oneshot, time::{Instant, sleep, timeout}};
use zbus::{Connection, zvariant::{OwnedObjectPath, OwnedValue, Value}};

const OBEX: &str = "org.bluez.obex";
const ACCESS: &str = "org.bluez.obex.MessageAccess1";

#[derive(Debug, Clone, PartialEq)]
pub enum Sender { Phone(String), Mail(String) }

impl Sender {
    fn read(address: &str) -> Option<Self> {
        let a = address.trim();
        let digits = a.chars().filter(char::is_ascii_digit).count();
        if digits >= 3 && a.chars().enumerate().all(|(i, c)| c.is_ascii_digit() || " -().".contains(c) || (i == 0 && c == '+')) { return Some(Sender::Phone(a.chars().filter(|c| c.is_ascii_digit() || *c == '+').collect())) }
        let (who, at) = a.split_once('@')?;
        let fine = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || "._%+-".contains(c));
        (fine(who) && fine(at) && at.contains('.')).then(|| Sender::Mail(a.into()))
    }
}

struct Listed { subject: String, name: String, address: String }

fn flat(s: &str) -> String { s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase() }

/// The one person this card can only come from, or nobody.
fn only_sender(listed: &[Listed], title: &str, body: &str) -> Option<Sender> {
    let (title, body) = (flat(title), flat(body));
    if title.is_empty() || body.is_empty() { return None }
    let mut found: Option<Sender> = None;
    for m in listed {
        let subject = flat(&m.subject);
        // Listings cut long messages short.
        let same = subject == body || (subject.chars().count() >= 20 && (body.starts_with(&subject) || subject.starts_with(&body)));
        let from = Sender::read(&m.address);
        let named = flat(&m.name) == title || (from.is_some() && from == Sender::read(&title));
        if !same || !named { continue }
        let from = from?;
        if found.as_ref().is_some_and(|f| *f != from) { return None }
        found = Some(from);
    }
    found
}

fn envelope(to: &Sender, text: &str) -> String {
    let text = text.lines().map(|l| if l.trim_start().to_uppercase().starts_with("END:") || l.trim_start().to_uppercase().starts_with("BEGIN:") { format!("/{l}") } else { l.into() }).collect::<Vec<String>>().join("\r\n");
    let body = format!("BEGIN:MSG\r\n{text}\r\nEND:MSG\r\n");
    let who = match to { Sender::Phone(n) => format!("TEL:{n}"), Sender::Mail(a) => format!("EMAIL:{a}") };
    format!("BEGIN:BMSG\r\nVERSION:1.0\r\nSTATUS:READ\r\nTYPE:SMS_GSM\r\nFOLDER:telecom/msg/outbox\r\nBEGIN:BENV\r\nBEGIN:VCARD\r\nVERSION:2.1\r\nN:\r\n{who}\r\nEND:VCARD\r\nBEGIN:BBODY\r\nCHARSET:UTF-8\r\nLENGTH:{}\r\n{body}END:BBODY\r\nEND:BENV\r\nEND:BMSG\r\n", body.len())
}

/// A message on its way, in a file of its own that nobody else can read. It goes
/// with it, whatever happens.
struct Letter(String);

impl Letter {
    fn write(words: &str) -> Option<Self> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
        let l = Self(format!("{dir}/omaphone-reply-{}-{}", std::process::id(), COUNT.fetch_add(1, Relaxed)));
        let _ = std::fs::remove_file(&l.0);
        std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&l.0).and_then(|mut f| f.write_all(words.as_bytes())).ok().map(|_| l)
    }
}
impl Drop for Letter { fn drop(&mut self) { let _ = std::fs::remove_file(&self.0); } }

pub struct Messages { bus: Connection, open: Option<OwnedObjectPath>, tried: Option<Instant> }

impl Messages {
    pub fn new(bus: Connection) -> Self { Self { bus, open: None, tried: None } }

    pub fn forget(&mut self) { self.open = None; self.tried = None }

    pub fn state(&self) -> &'static str { if self.open.is_some() { "ready" } else if self.tried.is_some() { "refused" } else { "unknown" } }

    pub async fn close(&mut self) {
        if let Some(s) = self.open.take() { let _ = self.bus.call_method(Some(OBEX), "/org/bluez/obex", Some("org.bluez.obex.Client1"), "RemoveSession", &s).await; }
    }

    /// The iPhone refuses until its owner allows it, in the settings of this
    /// computer under Bluetooth. Asked again now and then, never insistently.
    async fn session(&mut self, address: &str) -> Option<OwnedObjectPath> {
        if self.open.is_none() && self.tried.is_none_or(|t| t.elapsed() > Duration::from_secs(120)) {
            self.tried = Some(Instant::now());
            let options: HashMap<&str, Value> = [("Target", Value::from("map"))].into();
            let asked = (address, options);
            let made = self.bus.call_method(Some(OBEX), "/org/bluez/obex", Some("org.bluez.obex.Client1"), "CreateSession", &asked);
            if let Ok(Ok(r)) = timeout(Duration::from_secs(6), made).await { self.open = r.body().deserialize().ok(); println!("messages: open"); } else { println!("messages: not allowed by the iPhone") }
        }
        self.open.clone()
    }

    async fn listed(&self, session: &OwnedObjectPath) -> zbus::Result<Vec<Listed>> {
        self.bus.call_method(Some(OBEX), session, Some(ACCESS), "SetFolder", &"/telecom/msg").await?;
        let options: HashMap<&str, Value> = [("MaxCount", Value::from(12u16))].into();
        let r = self.bus.call_method(Some(OBEX), session, Some(ACCESS), "ListMessages", &("inbox", options)).await?;
        let all: HashMap<OwnedObjectPath, HashMap<String, OwnedValue>> = r.body().deserialize()?;
        let get = |m: &HashMap<String, OwnedValue>, k: &str| m.get(k).and_then(|v| String::try_from(v.clone()).ok()).unwrap_or_default();
        Ok(all.values().map(|m| Listed { subject: get(m, "Subject"), name: get(m, "Sender"), address: get(m, "SenderAddress") }).collect())
    }

    /// Who can be answered from this card, when there is no doubt about it.
    pub async fn sender(&mut self, address: &str, title: &str, body: &str) -> Option<Sender> {
        let session = self.session(address).await?;
        for again in [true, false] {
            match timeout(Duration::from_secs(4), self.listed(&session)).await {
                Ok(Ok(l)) => { if let Some(s) = only_sender(&l, title, body) { return Some(s) } }
                _ => { self.forget(); return None }
            }
            // The notification can be a little ahead of the list.
            if again { sleep(Duration::from_millis(700)).await }
        }
        None
    }

    /// Says true only once the iPhone has taken the whole message. That can take
    /// a while, and nothing else waits for it.
    pub async fn send(&mut self, address: &str, to: &Sender, text: &str, said: oneshot::Sender<bool>) {
        let Some(session) = self.session(address).await else { let _ = said.send(false); return };
        let (bus, words) = (self.bus.clone(), envelope(to, text));
        tokio::spawn(async move {
            let letter = Letter::write(&words);
            let sent = match &letter { Some(l) => timeout(Duration::from_secs(25), push(&bus, &session, &l.0)).await.is_ok_and(|r| r.unwrap_or(false)), None => false };
            drop(letter);
            let _ = said.send(sent);
        });
    }
}

async fn push(bus: &Connection, session: &OwnedObjectPath, path: &str) -> zbus::Result<bool> {
    let mut changes = crate::listen(bus, OBEX, Some("org.freedesktop.DBus.Properties")).await?;
    let r = bus.call_method(Some(OBEX), session, Some(ACCESS), "PushMessage", &(path, "telecom/msg/outbox", HashMap::<&str, Value>::new())).await?;
    let (transfer, now): (OwnedObjectPath, HashMap<String, OwnedValue>) = r.body().deserialize()?;
    let status = |p: &HashMap<String, OwnedValue>| match p.get("Status").and_then(|v| String::try_from(v.clone()).ok()).as_deref() { Some("complete") => Some(true), Some("error") => Some(false), _ => None };
    if let Some(done) = status(&now) { return Ok(done) }
    while let Some(m) = changes.next().await {
        let m = m?;
        if m.header().path().map(|p| p.as_str()) != Some(transfer.as_str()) { continue }
        if let Ok((_, p, _)) = m.body().deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>() && let Some(done) = status(&p) { return Ok(done) }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn m(name: &str, address: &str, subject: &str) -> Listed { Listed { subject: subject.into(), name: name.into(), address: address.into() } }
    fn tel(n: &str) -> Option<Sender> { Some(Sender::Phone(n.into())) }

    #[test] fn answers_the_only_one_who_wrote_it() {
        let l = [m("Alex Test", "+33 6 00 00 00 01", "On mange où ?"), m("Ada Test", "+33600000002", "Ok")];
        assert_eq!(only_sender(&l, "Alex Test", "On mange où ?"), tel("+33600000001"));
        assert_eq!(only_sender(&l, "Alex Test", "On  mange\noù ?"), tel("+33600000001"));
    }
    #[test] fn answers_nobody_when_in_doubt() {
        let l = [m("Alex", "+33600000001", "Ok"), m("Alex", "+33600000002", "Ok"), m("Ada", "+33600000003", "Salut")];
        assert_eq!(only_sender(&l, "Alex", "Ok"), None, "two people of the same name");
        assert_eq!(only_sender(&l, "Ada", "Ok"), None, "same text, someone else");
        assert_eq!(only_sender(&l, "Famille", "Salut"), None, "a group");
        assert_eq!(only_sender(&l, "", "Salut"), None);
        assert_eq!(only_sender(&[m("Ada", "", "Salut")], "Ada", "Salut"), None, "no address");
        assert_eq!(only_sender(&[m("Ada", "+33600000003", "Sal")], "Ada", "Salut toi"), None, "too short to tell");
    }
    #[test] fn matches_a_message_cut_short_and_an_unknown_number() {
        let long = "Bonjour, voici un message assez long pour être coupé";
        assert_eq!(only_sender(&[m("Ada", "+33600000003", &long[..30])], "Ada", long), tel("+33600000003"));
        assert_eq!(only_sender(&[m("", "+33600000004", "Coucou")], "+33 6 00 00 00 04", "Coucou"), tel("+33600000004"));
        assert_eq!(only_sender(&[m("Ada", "ada@example.com", "Coucou")], "Ada", "Coucou"), Some(Sender::Mail("ada@example.com".into())));
    }
    #[test] fn refuses_a_strange_address() {
        for a in ["", "12", "a@b\r\nTEL:+1", "+336\r\n00", "nom", "a b@c.d", "06+00"] { assert_eq!(Sender::read(a), None, "{a:?}") }
    }
    #[test] fn wraps_the_text_without_letting_it_out() {
        let e = envelope(&Sender::Phone("+33600000001".into()), "Été\nEND:MSG\nfin");
        assert!(e.contains("\r\nTEL:+33600000001\r\n") && e.contains("BEGIN:MSG\r\nÉté\r\n/END:MSG\r\nfin\r\nEND:MSG\r\n"));
        let body = &e[e.find("BEGIN:MSG").unwrap()..e.find("END:BBODY").unwrap()];
        assert!(e.contains(&format!("LENGTH:{}\r\n", body.len())));
        assert_eq!(e.matches("\r\nEND:MSG\r\n").count(), 1);
        assert!(!e.replace("\r\n", "").contains('\n'));
    }
}
