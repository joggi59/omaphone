//! The first meeting: the iPhone starts it, from its developer settings, with
//! the code shown here.
use std::process::Stdio;

use idevice::remote_pairing::{PairableHost, PairableHostInfo, RpPairingFile, RpPairingSocket};
use tokio::{net::TcpListener, process::Command};

use crate::link::{MODEL, NAME, Res, data_dir, keep};

/// The port the firewall has to let in meanwhile.
pub const PORT: u16 = 49717;

pub async fn run(port: u16, again: bool) -> Res<()> {
    if data_dir().join("pairing.plist").exists() && !again { return Err("an iPhone is paired already; add --again to pair another in its place".into()) }
    let listener = TcpListener::bind(("::", port)).await?;
    let mut file = RpPairingFile::generate(&format!("omaphone-{}", uuid::Uuid::new_v4()));
    let info = PairableHostInfo::generate(NAME, MODEL);
    let mut args = vec![file.identifier.clone(), "_remotepairing-pairable-host._tcp".into(), port.to_string()];
    args.extend(info.mdns_txt_records(&file.identifier).into_iter().map(|(k, v)| format!("{k}={v}")));
    let _announce = Command::new("avahi-publish-service").args(&args).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true).spawn().map_err(|_| "avahi-publish-service is missing (package avahi)")?;
    println!("Waiting for the iPhone on port {port}, which the firewall has to let in for now.\nOn the iPhone: Settings > Privacy & Security > Developer Mode, then Settings > Developer, where \"{NAME}\" shows among the Macs to pair with.");
    loop {
        let (stream, _) = listener.accept().await?;
        stream.set_nodelay(true)?;
        let mut host = PairableHost::new(RpPairingSocket::new_device(stream), info.clone());
        match host.accept(&mut file, |code| async move { println!("Type this code on the iPhone: {code}") }).await {
            Ok(_) => {
                keep("pairing.plist", &file.to_bytes())?;
                // What was known of the one before doesn't hold any more.
                for old in ["phone", "last", "light"] { let _ = std::fs::remove_file(data_dir().join(old)); }
                println!("Paired. The port can be closed again.");
                return Ok(());
            }
            Err(_) => println!("That didn't work. Try again from the iPhone."),
        }
    }
}
