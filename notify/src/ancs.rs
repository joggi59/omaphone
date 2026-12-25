//! The iPhone's notification service for accessories (ANCS), without the transport:
//! what is asked of the iPhone, and how its answers are read.
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const SERVICE: &str = "7905f431-b5ce-4e99-a40f-4b1e122d00d0";
pub const SOURCE: &str = "9fbf120d-6301-42d9-8c58-25e699a21dbd";
pub const CONTROL: &str = "69d1d8f3-45e1-49a8-9821-9bbdfdaad9d9";
pub const DATA: &str = "22eac6e9-24d6-4bb5-be44-b36ace7c7bfb";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event { Added, Changed, Removed }

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Notice {
    pub event: Event, pub silent: bool, pub old: bool, pub category: u8, pub uid: u32,
    /// Whether it can be said yes to, and no: for a call, answering and declining.
    pub yes: bool, pub no: bool,
}
/// The categories that matter here.
pub const CALL: u8 = 1;
pub const MISSED: u8 = 2;

pub fn notice(v: &[u8]) -> Option<Notice> {
    if v.len() < 8 { return None }
    let event = match v[0] { 0 => Event::Added, 1 => Event::Changed, 2 => Event::Removed, _ => return None };
    Some(Notice { event, silent: v[1] & 1 != 0, old: v[1] & 4 != 0, yes: v[1] & 8 != 0, no: v[1] & 16 != 0, category: v[2], uid: u32::from_le_bytes([v[4], v[5], v[6], v[7]]) })
}

const TITLE: u8 = 1; const SUBTITLE: u8 = 2; const TEXT: u8 = 3; const DATE: u8 = 5;

#[derive(Debug, Clone, PartialEq)]
pub enum Ask { Notification(u32), App(String) }

impl Ask {
    pub fn bytes(&self) -> Vec<u8> {
        match self {
            Ask::Notification(uid) => {
                let mut b = vec![0]; b.extend(uid.to_le_bytes()); b.push(0);
                for (what, most) in [(TITLE, 128u16), (SUBTITLE, 128), (TEXT, 1024)] { b.push(what); b.extend(most.to_le_bytes()) }
                b.push(DATE);
                b
            }
            Ask::App(id) => { let mut b = vec![1]; b.extend(id.as_bytes()); b.extend([0, 0]); b }
        }
    }
    /// Reads the answer gathered so far. None until it is whole. An answer to
    /// something else is an error: it must be dropped.
    pub fn answer(&self, b: &[u8]) -> Result<Option<Answer>, ()> {
        match self {
            Ask::Notification(uid) => {
                if b.first().is_some_and(|c| *c != 0) { return Err(()) }
                let Some(id) = b.get(1..5) else { return Ok(None) };
                if id != uid.to_le_bytes() { return Err(()) }
                let mut got = [const { None::<String> }; 6];
                let mut at = 5;
                while let Some((what, value, next)) = attribute(b, at) { if let Some(slot) = got.get_mut(what as usize) { *slot = Some(value) } at = next }
                let [Some(app), Some(title), Some(subtitle), Some(text), _, Some(date)] = got else { return Ok(None) };
                Ok(Some(Answer::Notification { app, title, subtitle, text, date: when(&date) }))
            }
            Ask::App(id) => {
                if b.first().is_some_and(|c| *c != 1) { return Err(()) }
                let Some(end) = b.iter().skip(1).position(|c| *c == 0).map(|i| i + 1) else { return Ok(None) };
                if &b[1..end] != id.as_bytes() { return Err(()) }
                Ok(attribute(b, end + 1).map(|(_, name, _)| Answer::App(name)))
            }
        }
    }
}

fn attribute(b: &[u8], at: usize) -> Option<(u8, String, usize)> {
    let head = b.get(at..at + 3)?;
    let end = at + 3 + u16::from_le_bytes([head[1], head[2]]) as usize;
    Some((head[0], String::from_utf8_lossy(b.get(at + 3..end)?).into_owned(), end))
}

#[derive(Debug, PartialEq)]
pub enum Answer { Notification { app: String, title: String, subtitle: String, text: String, date: Option<SystemTime> }, App(String) }

/// "20261223T124500", by the clock on the iPhone's wall, which is taken for the
/// one here.
fn when(date: &str) -> Option<SystemTime> {
    let n = |r: std::ops::Range<usize>| date.get(r)?.parse::<i32>().ok();
    let mut t: libc::tm = unsafe { std::mem::zeroed() };
    (t.tm_year, t.tm_mon, t.tm_mday) = (n(0..4)? - 1900, n(4..6)? - 1, n(6..8)?);
    (t.tm_hour, t.tm_min, t.tm_sec, t.tm_isdst) = (n(9..11)?, n(11..13)?, n(13..15)?, -1);
    let s = unsafe { libc::mktime(&mut t) };
    (s > 0).then(|| UNIX_EPOCH + Duration::from_secs(s as u64))
}

/// Says yes or no to a notification on the iPhone itself. For most of them, no
/// clears it.
pub fn act(uid: u32, yes: bool) -> Vec<u8> { let mut b = vec![2]; b.extend(uid.to_le_bytes()); b.push(!yes as u8); b }

#[cfg(test)]
mod tests {
    use super::*;
    fn put(b: &mut Vec<u8>, what: u8, s: &str) { b.push(what); b.extend((s.len() as u16).to_le_bytes()); b.extend(s.as_bytes()) }

    #[test] fn reads_a_notice() {
        assert_eq!(notice(&[0, 0b10100, 4, 1, 7, 0, 0, 0]), Some(Notice { event: Event::Added, silent: false, old: true, category: 4, uid: 7, yes: false, no: true }));
        assert_eq!(notice(&[0, 0, 4]), None);
        assert_eq!(notice(&[9; 8]), None);
    }
    #[test] fn reads_an_answer_that_comes_in_pieces() {
        let ask = Ask::Notification(258);
        let mut b = vec![0, 2, 1, 0, 0];
        for (w, s) in [(0, "com.example.app"), (1, "Zoé"), (2, ""), (3, "Déjà là ?"), (5, "20261223T124501")] { put(&mut b, w, s) }
        for cut in 0..b.len() { assert_eq!(ask.answer(&b[..cut]), Ok(None), "at {cut}") }
        assert_eq!(ask.answer(&b), Ok(Some(Answer::Notification { app: "com.example.app".into(), title: "Zoé".into(), subtitle: "".into(), text: "Déjà là ?".into(), date: when("20261223T124501") })));
    }
    #[test] fn refuses_the_answer_to_another_question() {
        assert_eq!(Ask::Notification(1).answer(&[0, 2, 0, 0, 0]), Err(()));
        assert_eq!(Ask::Notification(1).answer(&[1, b'a', 0]), Err(()));
        assert_eq!(Ask::App("a.b".into()).answer(b"\x01c.d\0"), Err(()));
    }
    #[test] fn reads_the_name_of_an_app() {
        let mut b = b"\x01com.example.app\0".to_vec(); put(&mut b, 0, "Exemple");
        assert_eq!(Ask::App("com.example.app".into()).answer(&b), Ok(Some(Answer::App("Exemple".into()))));
        assert_eq!(Ask::App("com.example.app".into()).answer(&b[..b.len() - 1]), Ok(None));
    }
    #[test] fn asks_for_what_is_shown() {
        assert_eq!(Ask::Notification(1).bytes(), [0, 1, 0, 0, 0, 0, 1, 128, 0, 2, 128, 0, 3, 0, 4, 5]);
        assert_eq!(act(1, false), [2, 1, 0, 0, 0, 1]);
        assert_eq!(act(1, true), [2, 1, 0, 0, 0, 0]);
    }
    #[test] fn reads_a_date() {
        let day = |d| when(d).unwrap();
        assert_eq!(day("20261223T124501").duration_since(day("20261223T124400")).unwrap().as_secs(), 61);
        for d in ["", "hier", "20261223", "20261223T12h", "é0261223T124501"] { assert_eq!(when(d), None, "{d}") }
    }
}
