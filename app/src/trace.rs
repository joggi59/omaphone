//! OMAPHONE_LOG names a file that gets what happens and when, in microseconds:
//! steps, sizes and times. Never what a picture shows, nor what is typed.
use std::{io::Write, sync::{Mutex, OnceLock}, time::{SystemTime, UNIX_EPOCH}};

fn log() -> Option<&'static Mutex<std::fs::File>> {
    static LOG: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();
    LOG.get_or_init(|| std::fs::File::create(std::env::var_os("OMAPHONE_LOG")?).ok().map(Mutex::new)).as_ref()
}
pub fn on() -> bool { log().is_some() }
pub fn note(line: std::fmt::Arguments) { if let Some(f) = log() { let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_micros()); let _ = writeln!(f.lock().unwrap(), "{now} {line}"); } }
#[macro_export]
macro_rules! mark { ($($t:tt)*) => { if $crate::trace::on() { $crate::trace::note(format_args!($($t)*)) } } }
