//! The passcode, where iOS asks for it in Face ID's place: in an app that wants
//! to know who is there. The iPhone's owner is at the computer, where it can't
//! see them.
//!
//! Any app can draw such a screen to get the passcode. So nothing is offered, nor
//! typed, unless iOS itself says that all that is in front belongs to its own
//! program for this, which an app can't pretend to be. It is asked again right
//! before typing, and after the first digit, which has to have gone there.
use std::{future::Future, time::Duration};

use idevice::{ReadWrite, core_device::{AppServiceClient, ButtonState}, dvt::{notifications::NotificationsClient, remote_server::RemoteServerClient}};
use tokio::{sync::mpsc::{UnboundedReceiver, UnboundedSender}, time::{Instant, sleep, sleep_until}};

use crate::{focus::Names, link::Res, mark, phone::{News, Secret}, session::{Hands, Way}, ui::T};

const fn ms(n: u64) -> Duration { Duration::from_millis(n) }

/// iOS's own program, where only iOS can put one: the apps of the App Store all
/// live elsewhere.
const ITS: &str = "/Applications/LocalAuthenticationUIService.app";
/// Its other one for calls, whichever app they come through.
const CALLS: &str = "/Applications/InCallService.app";
fn within(path: &str, its: &str) -> bool { path.trim_start_matches("file://").strip_prefix(its).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')) }
fn is_call(path: &str) -> bool { within(path, CALLS) }
pub fn is_its(path: &str) -> bool {
    // In the trials, another app that has the ten digits.
    #[cfg(feature = "trial")]
    if let Ok(name) = std::env::var("OMAPHONE_ASKS") { return path.contains(&format!("/{name}.app")) }
    within(path, ITS)
}

/// Something in front: whether it is iOS's, which one it is, and its name.
#[derive(Clone, PartialEq)]
pub struct Thing { its: bool, id: Vec<u8>, name: String }

/// What is in front on the iPhone, and its keyboard.
pub trait Front {
    /// Things may have changed hands since.
    fn anew(&mut self) -> impl Future<Output = Res<()>>;
    /// The first thing, or the one after the last. Nothing comes when that is
    /// where it stands already.
    fn step(&mut self, first: bool, wait: Duration) -> impl Future<Output = Res<Option<Thing>>>;
    /// Where it stands, as far as known: on the first thing, or further.
    fn stands(&mut self) -> &mut Option<bool>;
    fn key(&mut self, code: u64) -> impl Future<Output = Res<()>>;
}

/// The first thing in front, wherever it stands, or the one after the last.
async fn go(f: &mut impl Front, first: bool, wait: Duration) -> Res<Option<Thing>> {
    let mut got = None;
    if first {
        let stood = f.stands().take();
        if stood != Some(true) { got = f.step(true, if stood.is_some() { wait } else { ms(250) }).await? }
        if got.is_none() && f.step(false, wait).await?.is_some() { got = f.step(true, wait).await? }
    } else { got = f.step(false, wait).await? }
    *f.stands() = got.is_some().then_some(first);
    Ok(got)
}

fn digit(t: &Thing) -> Option<char> { let mut c = t.name.split([',', '،', '、']).next()?.trim().chars(); c.next().filter(|d| d.is_numeric() && c.next().is_none()) }
/// The ten digits are there, in whatever script.
fn has_keys(things: &[Thing]) -> bool {
    let mut found: Vec<char> = things.iter().filter_map(digit).collect();
    found.sort();
    found.dedup();
    found.len() == 10
}

/// All there is on iOS's passcode screen, when it is in front, and nothing else.
async fn look(f: &mut impl Front) -> Res<Option<Vec<Thing>>> {
    f.anew().await?;
    let mut all = Vec::<Thing>::new();
    while all.len() < 40 {
        // After the last one, nothing comes any more.
        let Some(t) = go(f, all.is_empty(), if has_keys(&all) { ms(250) } else { ms(900) }).await? else { break };
        if !t.its { return Ok(None) }
        if all.iter().any(|a| a.id == t.id) { break }
        all.push(t);
    }
    Ok(has_keys(&all).then_some(all))
}

/// Whether something of it has another name now, or is new. `None` when it is
/// gone, or can't be told.
async fn changed(f: &mut impl Front, before: &[Thing]) -> Res<Option<bool>> {
    f.anew().await?;
    for i in 0..before.len() {
        match go(f, i == 0, ms(900)).await? { Some(t) if t.its => if !before.contains(&t) { return Ok(Some(true)) }, _ => return Ok(None) }
    }
    Ok(Some(false))
}

/// It is still the same, down to its first digit: where the passcode shows comes
/// before.
async fn same(f: &mut impl Front, clean: &[Thing]) -> Res<bool> {
    f.anew().await?;
    for (i, was) in clean.iter().enumerate() {
        if go(f, i == 0, ms(900)).await?.is_none_or(|t| t != *was) { return Ok(false) }
        if digit(was).is_some() { break }
    }
    Ok(true)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Filled {
    Typed,
    /// Something else is in front: nothing was typed.
    Elsewhere,
    /// The first digit didn't show there, and was taken back.
    Deaf,
}

const BACK: u64 = 0x2A;

/// Types the passcode there. `clean` is how the screen was before anybody typed,
/// and `used` whether somebody may have since.
async fn fill(f: &mut impl Front, digits: &[u8], clean: Option<&[Thing]>, used: bool) -> Res<Filled> {
    let mut before = match clean {
        Some(c) if !used && same(f, c).await? => c.to_vec(),
        _ => match look(f).await? { Some(all) => all, None => return Ok(Filled::Elsewhere) },
    };
    // With digits there already, the iPhone would count a wrong passcode.
    if let Some(clean) = clean && before != clean {
        for _ in 0..12 { f.key(BACK).await? }
        sleep(ms(150)).await;
        let Some(now) = look(f).await? else { return Ok(Filled::Elsewhere) };
        if now != clean { return Ok(Filled::Deaf) }
        before = now;
    }
    let key = |d: u8| if d == b'0' { 0x62 } else { 0x59 + (d - b'1') as u64 };
    let (first, rest) = digits.split_first().ok_or("no digits")?;
    f.key(key(*first)).await?;
    let mut there = false;
    for wait in [120, 300] {
        sleep(ms(wait)).await;
        match changed(f, &before).await? { Some(true) => { there = true; break } Some(false) => {} None => return Ok(Filled::Elsewhere) }
    }
    if !there { f.key(BACK).await?; return Ok(Filled::Deaf) }
    for d in rest { f.key(key(*d)).await? }
    if !matches!(digits.len(), 4 | 6) { f.key(0x28).await? }
    Ok(Filled::Typed)
}

/// Offers to type the passcode while iOS asks for it, and does so when told to.
/// `comes` tells when its program shows and leaves; `hold` keeps other fingers
/// away meanwhile, and `used` tells whether there were any since it was last asked.
pub async fn watch<F: Front>(mut open: impl AsyncFnMut() -> Res<F>, news: UnboundedSender<News>, mut asked: UnboundedReceiver<Secret>, mut comes: UnboundedReceiver<bool>, hold: impl Fn(bool), used: impl Fn() -> bool) {
    let mut front = None::<F>;
    let mut since = Instant::now();
    let mut next = None::<Instant>;
    // What is on it, once it is offered.
    let mut clean = None::<Vec<Thing>>;
    loop {
        let secret = tokio::select! {
            biased;
            s = asked.recv() => match s { Some(s) => Some(s), None => return },
            Some(here) = comes.recv() => {
                mark!("STEP asks {here}");
                if here { since = Instant::now(); if clean.is_none() { next = Some(since + ms(150)) } }
                else { next = None; front = None; if clean.take().is_some() { let _ = news.send(News::Prompt(false)); } }
                None
            }
            _ = sleep_until(next.unwrap_or(since)), if next.is_some() => None,
        };
        if secret.is_none() && next.is_none_or(|n| n > Instant::now()) { continue }
        if front.is_none() { front = open().await.map_err(|e| eprintln!("omaphone: what is in front can't be known: {e}")).ok() }
        let Some(f) = &mut front else { next = None; if secret.is_some() { let _ = news.send(News::Say(ELSEWHERE)); } continue };
        if let Some(s) = secret {
            hold(true);
            let done = fill(f, s.digits(), clean.as_deref(), used()).await;
            hold(false);
            drop(s);
            // Once for each time it is asked: the iPhone counts wrong ones.
            next = None;
            if clean.take().is_some() { let _ = news.send(News::Prompt(false)); }
            mark!("STEP filled {done:?}");
            let words = match done {
                Ok(Filled::Typed) => { sleep(ms(2500)).await; if matches!(look(f).await, Ok(Some(_))) { Some(T("The iPhone refused this passcode.")) } else { None } }
                Ok(Filled::Elsewhere) => Some(ELSEWHERE),
                Ok(Filled::Deaf) => Some(T("The iPhone doesn't take the passcode from here. Click its keys.")),
                Err(e) => { eprintln!("omaphone: the passcode screen can't be read: {e}"); Some(ELSEWHERE) }
            };
            if let Some(w) = words { eprintln!("omaphone: {w}"); let _ = news.send(News::Say(w)); }
            front = None;
            continue;
        }
        if clean.is_some() {
            // Its leaving may not be told.
            let still = async { f.anew().await?; go(f, true, ms(900)).await };
            if matches!(still.await, Ok(Some(t)) if t.its) { next = Some(Instant::now() + ms(700)); continue }
            clean = None;
            since = Instant::now();
            let _ = news.send(News::Prompt(false));
        } else {
            used();
            match look(f).await {
                Ok(Some(all)) => { mark!("STEP offered"); eprintln!("omaphone: iOS asks for the passcode"); clean = Some(all); let _ = news.send(News::Prompt(true)); next = Some(Instant::now() + ms(700)); continue }
                Ok(None) => {}
                Err(_) => front = None,
            }
        }
        // Face ID looks for somebody first.
        next = (since.elapsed() < ms(20_000)).then(|| Instant::now() + ms(400));
        if next.is_none() { front = None }
    }
}
const ELSEWHERE: &str = T("This isn't iOS's own passcode screen: nothing was typed.");

/// Tells when iOS's program comes to the screen, and when it leaves.
pub async fn listen(mut way: Way, to: UnboundedSender<bool>) -> Res<()> {
    let mut dvt: RemoteServerClient<Box<dyn ReadWrite>> = way.to().await?;
    let mut told = NotificationsClient::new(&mut dvt).await?;
    told.start_notifications().await?;
    // The first ones only tell how things are.
    loop { let n = told.get_notification().await?; if is_its(&n.exec_name) && to.send(n.state_description == "Running").is_err() { return Ok(()) } }
}

/// The real one, and the program that is looked for on it.
pub struct Phone { names: Names, apps: AppServiceClient<Box<dyn ReadWrite>>, hands: Hands, of: fn(&str) -> bool, its: Vec<u32>, stands: Option<bool> }
impl Phone {
    pub async fn new(way: &mut Way, hands: &Hands, of: fn(&str) -> bool) -> Res<Self> { Ok(Self { names: Names::new(way).await?, apps: way.to().await?, hands: hands.clone(), of, its: Vec::new(), stands: None }) }
}
/// Whether the first thing in front is of that program. Nothing may have a name.
async fn in_front(f: &mut impl Front) -> Res<Option<bool>> { f.anew().await?; Ok(go(f, true, ms(400)).await?.map(|t| t.its)) }
/// Whether a call is in front, when the iPhone tells. That its program runs
/// proves nothing: it always does.
pub async fn calling(way: &mut Way, hands: &Hands) -> Option<bool> {
    let look = async { in_front(&mut Phone::new(way, hands, is_call).await?).await };
    let seen = tokio::time::timeout(ms(1500), look).await.ok()?;
    mark!("STEP calling {seen:?}");
    seen.ok()?
}
impl Front for Phone {
    async fn anew(&mut self) -> Res<()> { self.its = self.apps.list_processes().await?.iter().filter(|p| p.executable_url.as_ref().is_some_and(|u| (self.of)(&u.relative))).map(|p| p.pid).collect(); Ok(()) }
    fn stands(&mut self) -> &mut Option<bool> { &mut self.stands }
    async fn step(&mut self, first: bool, wait: Duration) -> Res<Option<Thing>> {
        Ok(self.names.step(first, Instant::now() + wait).await?.map(|(id, name)| Thing { its: owner(&id).is_some_and(|p| self.its.contains(&p)), id, name }))
    }
    async fn key(&mut self, code: u64) -> Res<()> {
        for down in [ButtonState::Down, ButtonState::Up] { self.hands.keys.lock().await.send_keyboard(code, down).await?; sleep(ms(18)).await }
        Ok(())
    }
}
/// For the trials: how the walk over what is in front goes, one way after the
/// other. Nothing is touched.
#[cfg(feature = "trial")]
pub async fn walk(way: &mut Way) -> Res<()> {
    let mut names = Names::new(way).await?;
    for (round, moves) in [("from the start", [true, false, false, false, false]), ("again", [true, false, false, false, false]), ("the first, five times", [true; 5])] {
        println!("{round}");
        for first in moves {
            let began = Instant::now();
            let got = names.step(first, began + ms(900)).await?;
            println!("  first {first}: {} in {:?}", got.map_or("nothing".into(), |(id, name)| format!("{} of {:?}, {} letters", id.iter().skip(8).take(8).map(|b| format!("{b:02x}")).collect::<String>(), owner(&id), name.chars().count())), began.elapsed());
        }
    }
    Ok(())
}
/// The number of the program a thing belongs to: iOS begins its own name for the
/// thing with it.
fn owner(id: &[u8]) -> Option<u32> { Some(u32::from_le_bytes(id.get(..4)?.try_into().ok()?)).filter(|p| *p > 0) }

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};
    use tokio::sync::mpsc::unbounded_channel;

    /// A screen with a title, a field, ten digits, and a button that cancels.
    #[derive(Default)]
    struct Screen { its: bool, keys: usize, typed: Vec<u8>, deaf: bool, right: &'static [u8], refused: usize, all: Vec<u64>, gone: bool, leaves_after: Option<usize>, also: bool }
    /// Where it stands is the iPhone's own, and stays from one to the next.
    #[derive(Clone, Default)]
    struct Fake(Rc<RefCell<Screen>>, Rc<std::cell::Cell<usize>>, Option<bool>);
    impl Front for Fake {
        async fn anew(&mut self) -> Res<()> { sleep(ms(65)).await; Ok(()) }
        fn stands(&mut self) -> &mut Option<bool> { &mut self.2 }
        async fn step(&mut self, first: bool, wait: Duration) -> Res<Option<Thing>> {
            let to = if first { 0 } else { self.1.get() + 1 };
            // Where it stands already, nothing is said.
            if to == self.1.get() { sleep(wait).await; return Ok(None) }
            let s = self.0.borrow();
            let mut names = vec!["Saisissez le code de l’iPhone".to_owned(), format!("Code, {} valeurs sur 6", s.typed.len())];
            names.extend((0..s.keys).map(|k| format!("{}, Touche", (k + 1) % 10)));
            names.push(if s.typed.is_empty() { "Annuler" } else { "Effacer" }.into());
            let (its, there) = (s.its && !(s.also && to == 5), !s.gone);
            drop(s);
            let name = names.get(to).filter(|_| there).cloned();
            if name.is_some() { self.1.set(to) }
            sleep(if name.is_some() { ms(45) } else { wait }).await;
            Ok(name.map(|name| Thing { its, id: vec![to as u8], name }))
        }
        async fn key(&mut self, code: u64) -> Res<()> {
            sleep(ms(36)).await;
            let mut s = self.0.borrow_mut();
            s.all.push(code);
            if s.leaves_after == Some(s.all.len()) { (s.its, s.gone) = (false, false) }
            if s.deaf || !s.its { return Ok(()) }
            match code { BACK => { s.typed.pop(); } 0x62 => s.typed.push(b'0'), 0x59..0x62 => s.typed.push(b'1' + (code - 0x59) as u8), _ => {} }
            if s.typed.len() == 6 { if s.typed == s.right { s.gone = true } else { s.refused += 1; s.typed.clear() } }
            Ok(())
        }
    }
    fn screen() -> Fake { let f = Fake::default(); *f.0.borrow_mut() = Screen { its: true, keys: 10, right: b"123450", ..Default::default() }; f }
    const TYPED: [u64; 6] = [0x59, 0x5A, 0x5B, 0x5C, 0x5D, 0x62];

    #[test]
    fn only_ios_s_own() {
        for p in ["file:///Applications/LocalAuthenticationUIService.app/LocalAuthenticationUIService", "/Applications/LocalAuthenticationUIService.app"] { assert!(is_its(p), "{p}") }
        for p in ["file:///private/var/containers/Bundle/Application/1/LocalAuthenticationUIService.app/LocalAuthenticationUIService", "/Applications/LocalAuthenticationUIService.app.evil/x", "/Applications/MobilePhone.app/MobilePhone", "/private/var/Applications/LocalAuthenticationUIService.app/x", ""] { assert!(!is_its(p), "{p}") }
        assert_eq!(owner(&[0xb3, 0x67, 0, 0, 0, 0, 0x99]), Some(26547));
        assert!(owner(&[0, 0, 0, 0]).is_none() && owner(&[1, 2]).is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn a_call_in_front() {
        for p in ["file:///Applications/InCallService.app/InCallService", "/Applications/InCallService.app"] { assert!(is_call(p), "{p}") }
        for p in ["/private/var/containers/Bundle/Application/1/InCallService.app/InCallService", "/Applications/InCallService.app.evil/x", "/Applications/MobilePhone.app/MobilePhone", ""] { assert!(!is_call(p), "{p}") }
        for (its, gone, seen) in [(true, false, Some(true)), (false, false, Some(false)), (true, true, None)] {
            let mut f = screen();
            { let mut s = f.0.borrow_mut(); (s.its, s.gone) = (its, gone); }
            assert_eq!(in_front(&mut f).await.unwrap(), seen);
            assert!(f.0.borrow().all.is_empty());
        }
    }

    #[test]
    fn ten_digits() {
        let all = |f: fn(u32) -> String| (0..10).map(|d| Thing { its: true, id: vec![d as u8], name: f(d) }).collect::<Vec<_>>();
        assert!(has_keys(&all(|d| format!("{d}, Touche de clavier"))) && has_keys(&all(|d| d.to_string())));
        assert!(has_keys(&all(|d| char::from_u32(0x660 + d).unwrap().to_string())));
        assert!(!has_keys(&all(|d| format!("{d}0"))) && !has_keys(&all(|d| (d % 9).to_string())) && !has_keys(&[]));
    }

    #[tokio::test(start_paused = true)]
    async fn typed_once_and_whole() {
        let mut f = screen();
        let began = Instant::now();
        assert_eq!(fill(&mut f, b"123450", None, false).await.unwrap(), Filled::Typed);
        let s = f.0.borrow();
        assert!(s.gone && s.refused == 0);
        assert_eq!(s.all, TYPED);
        assert!(began.elapsed() < ms(1900), "{:?}", began.elapsed());
    }

    /// Known since it was offered, it takes less time; but it is still looked at.
    #[tokio::test(start_paused = true)]
    async fn typed_soon_where_it_was_offered() {
        let mut f = screen();
        let clean = look(&mut f).await.unwrap().unwrap();
        let began = Instant::now();
        assert_eq!(fill(&mut f, b"123450", Some(&clean), false).await.unwrap(), Filled::Typed);
        assert!(f.0.borrow().gone && f.0.borrow().refused == 0 && f.0.borrow().all == TYPED);
        assert!(began.elapsed() < ms(900), "{:?}", began.elapsed());
        let mut f = screen();
        let clean = look(&mut f).await.unwrap().unwrap();
        f.0.borrow_mut().its = false;
        assert_eq!(fill(&mut f, b"123450", Some(&clean), false).await.unwrap(), Filled::Elsewhere);
        assert!(f.0.borrow().all.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_for_an_imitation() {
        let ways: [fn(&mut Screen); 4] = [|s| s.its = false, |s| s.also = true, |s| s.keys = 9, |s| s.gone = true];
        for (i, way) in ways.iter().enumerate() {
            let mut f = screen();
            way(&mut f.0.borrow_mut());
            assert_eq!(fill(&mut f, b"123450", None, false).await.unwrap(), Filled::Elsewhere, "{i}");
            assert!(f.0.borrow().all.is_empty(), "{i}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn one_digit_at_most_goes_astray() {
        let mut f = screen();
        f.0.borrow_mut().deaf = true;
        assert_eq!(fill(&mut f, b"123450", None, false).await.unwrap(), Filled::Deaf);
        assert_eq!(f.0.borrow().all, [0x59, BACK], "and it is taken back");
        // It leaves as the first digit comes.
        let mut f = screen();
        f.0.borrow_mut().leaves_after = Some(1);
        assert_eq!(fill(&mut f, b"123450", None, false).await.unwrap(), Filled::Elsewhere);
        assert_eq!(f.0.borrow().all, [0x59]);
    }

    #[tokio::test(start_paused = true)]
    async fn digits_that_are_there_go_first() {
        let mut f = screen();
        let clean = look(&mut f).await.unwrap().unwrap();
        f.0.borrow_mut().typed = b"98".to_vec();
        assert_eq!(fill(&mut f, b"123450", Some(&clean), true).await.unwrap(), Filled::Typed);
        assert!(f.0.borrow().gone && f.0.borrow().refused == 0);
    }

    /// The whole of it, with the window's part played here.
    #[tokio::test(start_paused = true)]
    async fn offered_then_typed_once() {
        for right in [true, false] {
            let f = screen();
            // Face ID is at it: no digits yet.
            { let mut s = f.0.borrow_mut(); (s.keys, s.right) = (0, if right { b"123450" } else { b"999999" }); }
            let ((news, mut said), (ask, asked), (come, comes)) = (unbounded_channel(), unbounded_channel(), unbounded_channel());
            let g = f.clone();
            let play = async {
                sleep(ms(5000)).await;
                assert!(said.try_recv().is_err() && f.0.borrow().all.is_empty(), "nothing before it is asked");
                come.send(true).unwrap();
                sleep(ms(2500)).await;
                assert!(said.try_recv().is_err());
                f.0.borrow_mut().keys = 10;
                assert!(matches!(said.recv().await, Some(News::Prompt(true))));
                sleep(ms(9000)).await;
                assert!(said.try_recv().is_err() && f.0.borrow().all.is_empty(), "it waits for the user");
                ask.send(Secret::new(b"123450".to_vec()).unwrap()).unwrap();
                assert!(matches!(said.recv().await, Some(News::Prompt(false))));
                sleep(ms(60_000)).await;
                assert_eq!(f.0.borrow().all, TYPED);
                if right { assert!(said.try_recv().is_err()) } else { assert!(matches!(said.try_recv(), Ok(News::Say(w)) if w.contains("refused")) && said.try_recv().is_err(), "it isn't offered again") }
                come.send(false).unwrap();
                sleep(ms(100)).await;
                drop(ask);
            };
            tokio::join!(watch(async || Ok(g.clone()), news, asked, comes, |_| {}, || false), play);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_offer_leaves_with_it() {
        let f = screen();
        let ((news, mut said), (ask, asked), (come, comes)) = (unbounded_channel(), unbounded_channel(), unbounded_channel());
        let g = f.clone();
        let play = async {
            come.send(true).unwrap();
            assert!(matches!(said.recv().await, Some(News::Prompt(true))));
            // Nobody tells that it left.
            f.0.borrow_mut().its = false;
            assert!(matches!(said.recv().await, Some(News::Prompt(false))));
            // Asked for all the same.
            ask.send(Secret::new(b"123450".to_vec()).unwrap()).unwrap();
            assert!(matches!(said.recv().await, Some(News::Say(ELSEWHERE))));
            assert!(f.0.borrow().all.is_empty());
            drop(ask);
        };
        tokio::join!(watch(async || Ok(g.clone()), news, asked, comes, |_| {}, || false), play);
    }
}
