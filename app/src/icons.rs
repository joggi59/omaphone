//! The logos of the iPhone's apps, asked to the iPhone itself and kept here:
//! no outside service learns which apps are on it.
use std::{collections::BTreeSet, path::PathBuf, time::Duration};

use idevice::{RsdService, springboardservices::SpringBoardServicesClient};

use crate::{link::{self, Res}, phone::is_app};

/// Among the desktop's own icons, so a kept notification finds its logo again
/// by name. `omaphone.` keeps them apart from everyone else's.
fn dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share")).join("icons/hicolor/256x256/apps")
}

fn apps_in(v: &plist::Value, found: &mut BTreeSet<String>) {
    match v {
        plist::Value::Array(a) => a.iter().for_each(|v| apps_in(v, found)),
        plist::Value::Dictionary(d) => {
            if let Some(app) = d.get("bundleIdentifier").or_else(|| d.get("displayIdentifier")).and_then(|v| v.as_string()) && is_app(app) { found.insert(app.into()); }
            d.values().for_each(|v| apps_in(v, found));
        }
        _ => {}
    }
}

/// Of these apps, or of all those on the home screen that have none yet.
pub async fn run(asked: Vec<String>) -> Res<()> {
    let mut link = link::connect(Duration::from_secs(4)).await?;
    let mut board = SpringBoardServicesClient::connect_rsd(&mut link.net, &mut link.rsd).await?;
    let all = asked.is_empty();
    let mut apps: BTreeSet<String> = asked.into_iter().filter(|a| is_app(a)).collect();
    if all { apps_in(&board.get_icon_state(Some("2")).await?, &mut apps) }
    // An app that isn't there gets a blank drawing: ask for one to know it.
    let blank = board.get_icon_pngdata("org.omaphone.none".into()).await.unwrap_or_default();
    let dir = dir();
    std::fs::create_dir_all(&dir)?;
    let mut kept = 0;
    for app in apps {
        let to = dir.join(format!("omaphone.{app}.png"));
        if all && to.exists() { continue }
        let Ok(Ok(png)) = tokio::time::timeout(Duration::from_secs(5), board.get_icon_pngdata(app)).await else { continue };
        if !png.starts_with(b"\x89PNG") || png.len() > 4 << 20 || png == blank { continue }
        // Whole or not at all: it may be read while it is written.
        let part = to.with_extension("part");
        std::fs::write(&part, png)?;
        std::fs::rename(&part, &to)?;
        kept += 1;
    }
    println!("{kept}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_are_found_wherever_they_are() {
        use plist::Value::{Array, Dictionary, String as Text};
        let with = |k: &str, v: plist::Value| Dictionary(plist::Dictionary::from_iter([(k, v)]));
        let app = |k: &str, v: &str| with(k, Text(v.into()));
        let folder = with("iconLists", Array(vec![Array(vec![app("bundleIdentifier", "com.apple.calculator"), app("displayIdentifier", "../../etc/passwd")])]));
        let mut found = BTreeSet::new();
        apps_in(&Array(vec![app("displayIdentifier", "net.whatsapp.WhatsApp"), folder]), &mut found);
        assert_eq!(found.into_iter().collect::<Vec<_>>(), ["com.apple.calculator", "net.whatsapp.WhatsApp"]);
    }
}
