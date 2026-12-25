//! `omaphone-notify watch`: what the bar's panel shows and changes. It lives
//! as long as the panel is open: one line of JSON each time something changed,
//! one order per line the other way.
use std::{collections::HashMap, process::Stdio};

use futures_util::StreamExt;
use serde_json::{Value as Json, json};
use tokio::io::{AsyncBufReadExt, BufReader};
use zbus::{Connection, fdo, zvariant::OwnedValue};

use crate::{MIRROR, Res, SELF};

fn plain(v: &OwnedValue) -> Json {
    if let Ok(b) = bool::try_from(v) { return b.into() }
    if let Ok(i) = i32::try_from(v) { return i.into() }
    if let Ok(f) = f64::try_from(v) { return f.into() }
    String::try_from(v.clone()).map(Json::from).unwrap_or(Json::Null)
}

fn mirror_json(state: HashMap<String, OwnedValue>) -> Json { Json::Object(state.iter().map(|(k, v)| (k.clone(), plain(v))).collect()) }

async fn mirror(bus: &Connection) -> Json {
    match bus.call_method(Some(MIRROR.0), MIRROR.1, Some(MIRROR.0), "State", &()).await { Ok(r) => r.body().deserialize().map(mirror_json).unwrap_or(Json::Null), Err(_) => Json::Null }
}

/// "ready", "refused" by the iPhone, or "unknown" as long as no message came.
async fn messages(bus: &Connection) -> String {
    match bus.call_method(Some(SELF.0), SELF.1, Some(SELF.0), "Messages", &()).await { Ok(r) => r.body().deserialize().unwrap_or_default(), Err(_) => String::new() }
}
/// "ready", "waiting" for the iPhone, or "refused" by it.
async fn link(bus: &Connection) -> String {
    match bus.call_method(Some(SELF.0), SELF.1, Some("org.freedesktop.DBus.Properties"), "Get", &(SELF.0, "Link")).await { Ok(r) => r.body().deserialize::<OwnedValue>().ok().and_then(|v| String::try_from(v).ok()).unwrap_or_default(), Err(_) => String::new() }
}

async fn obey(bus: &Connection, order: &str) {
    let mut words = order.split_whitespace();
    let (what, value) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
    let on = value == "on";
    let _ = match what {
        "volume" => match value.parse::<f64>() { Ok(v) if (0.0..=1.0).contains(&v) => bus.call_method(Some(MIRROR.0), MIRROR.1, Some(MIRROR.0), "SetVolume", &v).await.map(|_| ()), _ => Ok(()) },
        "light" => match value.parse::<i32>() { Ok(v) if (0..=16).contains(&v) => bus.call_method(Some(MIRROR.0), MIRROR.1, Some(MIRROR.0), "SetLight", &v).await.map(|_| ()), _ => Ok(()) },
        "size" => bus.call_method(Some(MIRROR.0), MIRROR.1, Some(MIRROR.0), "SetSize", &value).await.map(|_| ()),
        "mute" => bus.call_method(Some(MIRROR.0), MIRROR.1, Some(MIRROR.0), "SetMuted", &on).await.map(|_| ()),
        "clipboard" => bus.call_method(Some(MIRROR.0), MIRROR.1, Some(MIRROR.0), "SetClipboard", &on).await.map(|_| ()),
        // Off means off at the next login too.
        "notifications" => { let _ = tokio::process::Command::new("systemctl").args(["--user", if on { "enable" } else { "disable" }, "--now", "omaphone-notify.service"]).stdout(Stdio::null()).stderr(Stdio::null()).status().await; Ok(()) }
        _ => Ok(()),
    };
}

pub async fn run() -> Res<()> {
    let bus = Connection::session().await?;
    let names = fdo::DBusProxy::new(&bus).await?;
    let mut owners = names.receive_name_owner_changed().await?;
    let mut changes = crate::listen(&bus, MIRROR.0, Some(MIRROR.0)).await?;
    let mut links = crate::listen(&bus, SELF.0, Some("org.freedesktop.DBus.Properties")).await?;
    let mut input = BufReader::new(tokio::io::stdin()).lines();
    let mut now = json!({ "mirror": mirror(&bus).await, "notifications": names.name_has_owner(SELF.0.try_into()?).await?, "messages": messages(&bus).await, "link": link(&bus).await });
    println!("{now}");
    loop {
        let before = now.clone();
        tokio::select! {
            line = input.next_line() => match line { Ok(Some(l)) => { obey(&bus, &l).await; } _ => return Ok(()) },
            Some(o) = owners.next() => if let Ok(a) = o.args() {
                let there = a.new_owner().is_some();
                if a.name() == MIRROR.0 { now["mirror"] = if there { mirror(&bus).await } else { Json::Null } }
                if a.name() == SELF.0 { now["notifications"] = there.into(); now["messages"] = messages(&bus).await.into(); now["link"] = link(&bus).await.into() }
            },
            Some(Ok(_)) = links.next() => now["link"] = link(&bus).await.into(),
            Some(Ok(m)) = changes.next() => if let Ok(s) = m.body().deserialize() { now["mirror"] = mirror_json(s) },
        }
        if now != before { println!("{now}") }
    }
}
