//! Both clipboards as one, for as long as the mirror is open: what gets pasted is what was
//! copied last, wherever that was. Trouble with it never ends the mirror, no key waits for
//! it but the one that pastes, and nothing of what goes through is logged.
use std::{cell::RefCell, hash::{DefaultHasher, Hash, Hasher}, rc::Rc, time::Duration};

use idevice::{IdeviceError, core_device::{DataInclusionPolicy, GENERAL_PASTEBOARD, PasteboardPayload, PasteboardServiceClient, PasteboardSnapshot, UTI_PNG}};
use tokio::{sync::{mpsc::{UnboundedReceiver, UnboundedSender}, oneshot}, task::JoinHandle, time::timeout};

use crate::{phone::{Copied, Held, News}, photo::{self, Photo}, session::{Way, Wire}};

pub enum Ask {
    Follow(bool),
    /// Looks whether something was copied there that wasn't told.
    Pull,
    /// Something was copied on the computer.
    Copied(Held),
    /// What was copied last is to be pasted. Answers whether the iPhone holds it.
    Paste(Held, oneshot::Sender<bool>),
    /// Only on their way to its photos.
    Photos(Vec<Photo>, oneshot::Sender<bool>),
}

pub async fn run(asks: UnboundedReceiver<Ask>, way: Way, news: UnboundedSender<News>) { keep(asks, There { way, client: None, plain: false }, news).await }

async fn keep(mut asks: UnboundedReceiver<Ask>, board: impl Board, news: UnboundedSender<News>) {
    let mut clip = Clip { board, news, same: Rc::default(), wanted: false, follows: None };
    while let Some(ask) = asks.recv().await {
        match ask {
            Ask::Follow(on) => clip.follow(on).await,
            // Something newer goes there already.
            Ask::Pull => if asks.is_empty() { clip.pull().await },
            Ask::Copied(held) => clip.copied(held).await,
            Ask::Paste(held, done) => { let _ = done.send(clip.paste(held).await); }
            Ask::Photos(all, done) => { let _ = done.send(clip.put(What::Photos(&all)).await); }
        }
        clip.learns().await;
    }
}

enum What<'a> { Copied(&'a Copied), Photos(&'a [Photo]) }
impl What<'_> {
    fn bytes(&self) -> &[u8] { match self { Self::Copied(Copied::Text(t)) => t.as_bytes(), Self::Copied(Copied::Png(p)) => p, Self::Photos(all) => all.first().map_or(&[], |p| &p.bytes) } }
}

/// The iPhone's own clipboard.
trait Board {
    /// How often it changed, and with `all` what it holds. `None` when it doesn't answer.
    async fn look(&mut self, all: bool) -> Option<PasteboardSnapshot>;
    async fn put(&mut self, what: &What<'_>) -> bool;
    /// Tells each change from now on, for as long as anybody listens.
    async fn follow(&mut self, tell: impl Fn(&PasteboardSnapshot) -> bool + 'static) -> Option<JoinHandle<()>>;
}

/// All that comes with it, but for what is very large. And nothing of it.
const MOST: i64 = 8 << 20;
const ALL: DataInclusionPolicy = DataInclusionPolicy::Threshold(MOST);
const NONE: DataInclusionPolicy = DataInclusionPolicy::Threshold(1);

/// It only answers `plain` questions when it didn't take the one for nothing.
struct There { way: Way, client: Option<PasteboardServiceClient<Wire>>, plain: bool }
impl There {
    /// A way that was open for long may be dead: another one is tried then.
    async fn ask<T>(&mut self, waits: [u64; 2], work: impl AsyncFn(&mut PasteboardServiceClient<Wire>) -> Result<T, IdeviceError>) -> Option<T> {
        for wait in waits {
            let one = async {
                if self.client.is_none() { self.client = Some(self.way.to().await?) }
                work(self.client.as_mut().expect("just made")).await
            };
            if let Ok(Ok(done)) = timeout(Duration::from_secs(wait), one).await { return Some(done) }
            self.client = None;
        }
        None
    }
}
impl Board for There {
    async fn look(&mut self, all: bool) -> Option<PasteboardSnapshot> {
        if !all && !self.plain && let Some(s) = self.ask([1, 2], async |c| c.get_with_policy(GENERAL_PASTEBOARD, NONE).await).await { return Some(s) }
        let s = self.ask([2, 4], async |c| c.get_with_policy(GENERAL_PASTEBOARD, ALL).await).await;
        self.plain |= !all && s.is_some();
        s
    }
    async fn put(&mut self, what: &What<'_>) -> bool {
        let waits = match what { What::Photos(all) => [photo::patience(all).as_secs(); 2], _ => [2, 5] };
        self.ask(waits, async |c| match what {
            What::Copied(Copied::Text(t)) => c.set_text(t, GENERAL_PASTEBOARD).await,
            What::Copied(Copied::Png(p)) => c.set_image(p, UTI_PNG, GENERAL_PASTEBOARD).await,
            What::Photos(all) => photo::put(c, all).await,
        }).await.is_some()
    }
    async fn follow(&mut self, tell: impl Fn(&PasteboardSnapshot) -> bool + 'static) -> Option<JoinHandle<()>> {
        let work = async {
            let mut client: PasteboardServiceClient<Wire> = self.way.to().await?;
            client.set_change_notifications(true, GENERAL_PASTEBOARD, Some(ALL)).await?;
            Ok::<_, IdeviceError>(client)
        };
        let mut client = timeout(Duration::from_secs(6), work).await.ok()?.ok()?;
        Some(tokio::task::spawn_local(async move { while let Ok(s) = client.recv_push().await { if !tell(&s) { break } } }))
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Side { Here, There }

/// What is known of both of them.
#[derive(Default)]
struct Same {
    /// What both hold, and on which of them something was copied last.
    now: Option<Copied>, last: Option<Side>,
    /// The iPhone counts its changes: which one was the last that is known. What goes there
    /// from here is a change too, and no news. While it is on its way, its number isn't
    /// known yet; how long it is, and what it adds up to, tell it from any other.
    seen: Option<i64>, going: bool, mine: Option<(usize, u64)>,
}
impl Same {
    /// Whether that is a change it wasn't known to have. What it held at first is none.
    fn changed(&mut self, count: Option<i64>) -> bool {
        match (count, self.seen) {
            // One that was told late. Far below, it counts from the start again.
            (Some(n), Some(seen)) => !(seen - 8..=seen).contains(&n),
            (n, _) => { self.seen = n; false }
        }
    }
    /// The iPhone holds this now: what of it the computer has to be told.
    fn there(&mut self, s: &PasteboardSnapshot) -> Option<Copied> {
        if self.going || !self.changed(s.change_count) { return None }
        self.seen = s.change_count;
        if self.mine.is_some_and(|m| is(s, m)) { return None }
        self.mine = None;
        // It was emptied: nobody copied anything.
        if s.items.is_empty() { self.now = None; return None }
        let what = what(s);
        self.last = Some(Side::There);
        if what.is_some() && what == self.now { return None }
        self.now = what.clone();
        what
    }
    /// The computer holds this now: what the iPhone has to be told.
    fn here(&mut self, what: Option<Copied>) -> Option<Copied> {
        self.last = Some(Side::Here);
        if what.is_some() && what == self.now { return None }
        (self.now, self.mine) = (None, None);
        what
    }
}
fn sum(b: &[u8]) -> (usize, u64) { let mut h = DefaultHasher::new(); b.hash(&mut h); (b.len(), h.finish()) }
/// Whether it holds what was put there from here.
fn is(s: &PasteboardSnapshot, mine: (usize, u64)) -> bool {
    s.items.first().is_some_and(|i| i.data.iter().any(|e| match &e.payload { PasteboardPayload::Inline(b) => sum(b) == mine, PasteboardPayload::Promised { size } => *size == Some(mine.0 as i64) && mine.0 as i64 >= MOST, _ => false }))
}

/// It is `wanted` that both hold the same, and one `follows` what is copied there.
struct Clip<B> { board: B, news: UnboundedSender<News>, same: Rc<RefCell<Same>>, wanted: bool, follows: Option<JoinHandle<()>> }
impl<B> Drop for Clip<B> { fn drop(&mut self) { if let Some(t) = self.follows.take() { t.abort() } } }

impl<B: Board> Clip<B> {
    async fn follow(&mut self, on: bool) {
        self.wanted = on;
        if let Some(t) = self.follows.take() { t.abort() }
        if !on { return }
        let (same, news) = (self.same.clone(), self.news.clone());
        self.follows = self.board.follow(move |s| tell(&same, &news, s)).await;
        self.look().await;
    }
    async fn pull(&mut self) {
        if !self.wanted { return }
        // It tells nothing any more, or never did.
        if self.follows.as_ref().is_none_or(|f| f.is_finished()) { return self.follow(true).await }
        self.look().await;
    }
    /// Passes on what was copied there and wasn't told. False when it doesn't answer.
    async fn look(&mut self) -> bool {
        let Some(s) = self.board.look(false).await else { return false };
        if !self.same.borrow_mut().changed(s.change_count) { return true }
        let Some(s) = self.board.look(true).await else { return false };
        tell(&self.same, &self.news, &s);
        true
    }
    async fn copied(&mut self, held: Held) {
        self.same.borrow_mut().last = Some(Side::Here);
        let what = held.await.ok().flatten();
        let new = self.same.borrow_mut().here(what);
        if let Some(what) = new { self.put(What::Copied(&what)).await; }
    }
    /// Has the iPhone hold what was copied last. Where that fails, something older would be
    /// pasted: false.
    async fn paste(&mut self, held: Held) -> bool {
        // What was copied there an instant ago may not have been told yet.
        let answers = self.look().await;
        let (last, now) = { let s = self.same.borrow(); (s.last, s.now.clone()) };
        if last == Some(Side::There) { return true }
        match held.await {
            Ok(Some(what)) => answers && now.as_ref() == Some(&what) || self.put(What::Copied(&what)).await,
            // Nothing that it could take. That was copied here since: it isn't there.
            Ok(None) => last.is_none(),
            Err(_) => false,
        }
    }
    async fn put(&mut self, what: What<'_>) -> bool {
        { let mut s = self.same.borrow_mut(); (s.going, s.mine) = (true, Some(sum(what.bytes()))) }
        let there = self.board.put(&what).await;
        let mut s = self.same.borrow_mut();
        (s.last, s.now) = (Some(Side::Here), match what { What::Copied(c) if there => Some(c.clone()), _ => None });
        there
    }
    /// What went there was a change. When there was more than one since, something may have
    /// been copied there as well.
    async fn learns(&mut self) {
        if !self.same.borrow().going { return }
        let count = self.board.look(false).await.and_then(|s| s.change_count);
        let more = {
            let mut s = self.same.borrow_mut();
            s.going = false;
            let more = s.seen.is_some_and(|before| count != Some(before + 1));
            if !more { s.seen = count }
            more
        };
        if more { self.look().await; }
    }
}

/// What the computer can take of it. A link may come without any text.
fn what(s: &PasteboardSnapshot) -> Option<Copied> {
    let link = || s.items.iter().flat_map(|i| &i.data).find_map(|e| match &e.payload {
        PasteboardPayload::Inline(b) if e.uti == "public.url" => String::from_utf8(b.clone()).ok().filter(|u| u.contains(':') && !u.contains(char::is_whitespace) && !u.starts_with("bplist")),
        _ => None,
    });
    match (s.text().filter(|t| !t.is_empty()).or_else(link), s.image()) { (Some(t), _) => Some(Copied::Text(t)), (_, Some((UTI_PNG, i))) if !i.is_empty() => Some(Copied::Png(i)), _ => None }
}

/// Passes on what was copied there, once. False when the window is gone.
fn tell(same: &RefCell<Same>, news: &UnboundedSender<News>, s: &PasteboardSnapshot) -> bool {
    let new = same.borrow_mut().there(s);
    new.is_none_or(|new| news.send(News::Copied(new)).is_ok())
}

#[cfg(test)]
mod tests {
    use idevice::core_device::{PasteboardEntry, PasteboardItem};
    use tokio::{sync::mpsc::unbounded_channel, time::sleep};

    use super::*;
    fn snapshot(all: &[(&str, &[u8])], count: i64) -> PasteboardSnapshot {
        let data = all.iter().map(|(uti, b)| PasteboardEntry { uti: uti.to_string(), payload: PasteboardPayload::Inline(b.to_vec()) }).collect();
        PasteboardSnapshot { pasteboard_name: None, change_count: Some(count), items: if all.is_empty() { vec![] } else { vec![PasteboardItem { index: 0, types: vec![], data }] } }
    }

    #[test]
    fn what_can_be_taken() {
        let (holds, text) = (|all: &[(&str, &[u8])]| what(&snapshot(all, 1)), |t: &str| Some(Copied::Text(t.into())));
        assert_eq!(holds(&[("public.utf8-plain-text", "café".as_bytes()), ("public.url", b"https://a.b/c")]), text("café"));
        assert_eq!(holds(&[("public.url", b"https://a.b/c")]), text("https://a.b/c"));
        assert_eq!(holds(&[("public.utf8-plain-text", b""), ("public.url", b"tel:12")]), text("tel:12"));
        assert_eq!(holds(&[("public.png", b"png")]), Some(Copied::Png(b"png".to_vec())));
        for no in [&[("public.url", &b"bplist00https://a.b"[..])][..], &[("public.url", b"no link")], &[("public.jpeg", b"jpeg")], &[]] { assert_eq!(holds(no), None) }
    }

    const TEXT: &str = "public.utf8-plain-text";
    type Tells = Rc<dyn Fn(&PasteboardSnapshot) -> bool>;
    /// The iPhone's clipboard, `Rc` so that a hand can copy there. It tells its changes
    /// after a while, and counts so many for each that comes from here.
    #[derive(Default)]
    struct Room { holds: Vec<(&'static str, Vec<u8>)>, count: i64, by: i64, late: u64, tells: Option<Tells>, silent: bool, deaf: bool, refuses: u32, puts: Vec<Vec<u8>> }
    #[derive(Clone)]
    struct Fake(Rc<RefCell<Room>>);
    impl Room {
        fn snapshot(&self) -> PasteboardSnapshot { snapshot(&self.holds.iter().map(|h| (h.0, &h.1[..])).collect::<Vec<_>>(), self.count) }
    }
    impl Fake {
        fn holds(&self, all: &[(&'static str, &[u8])], by: i64) {
            let mut r = self.0.borrow_mut();
            (r.holds, r.count) = (all.iter().map(|h| (h.0, h.1.to_vec())).collect(), r.count + by);
            let (s, late) = (r.snapshot(), r.late);
            if let Some(tell) = r.tells.clone().filter(|_| !r.silent) { tokio::task::spawn_local(async move { sleep(Duration::from_millis(late)).await; tell(&s); }); }
        }
    }
    impl Board for Fake {
        async fn look(&mut self, all: bool) -> Option<PasteboardSnapshot> {
            sleep(Duration::from_millis(12)).await;
            if self.0.borrow().deaf { sleep(Duration::from_secs(3)).await; return None }
            let r = self.0.borrow();
            Some(if all { r.snapshot() } else { snapshot(&[("nothing of it", b"")], r.count) })
        }
        async fn put(&mut self, what: &What<'_>) -> bool {
            sleep(Duration::from_millis(12)).await;
            if self.0.borrow().deaf { sleep(Duration::from_secs(7)).await; return false }
            let (kind, by) = (match what { What::Copied(Copied::Text(_)) => TEXT, What::Copied(_) => UTI_PNG, What::Photos(all) => all[0].kind }, self.0.borrow().by);
            self.0.borrow_mut().puts.push(what.bytes().to_vec());
            self.holds(&[(kind, what.bytes())], by);
            sleep(Duration::from_millis(12)).await;
            true
        }
        async fn follow(&mut self, tell: impl Fn(&PasteboardSnapshot) -> bool + 'static) -> Option<JoinHandle<()>> {
            let mut r = self.0.borrow_mut();
            if r.refuses > 0 { r.refuses -= 1; return None }
            r.tells = Some(Rc::new(tell));
            Some(tokio::task::spawn_local(std::future::pending()))
        }
    }

    /// The mirror, with somebody at each of the two.
    struct Both { there: Fake, asks: UnboundedSender<Ask>, news: UnboundedReceiver<News> }
    impl Both {
        async fn new(room: Room) -> Self {
            let (there, (asks, asked), (say, news)) = (Fake(Rc::new(RefCell::new(room))), unbounded_channel(), unbounded_channel());
            tokio::task::spawn_local(keep(asked, there.clone(), say));
            let b = Self { there, asks, news };
            let _ = b.asks.send(Ask::Follow(true));
            b.waits(100).await;
            b
        }
        async fn waits(&self, ms: u64) { sleep(Duration::from_millis(ms)).await }
        fn held(what: Option<Copied>) -> Held { let (to, held) = oneshot::channel(); let _ = to.send(what); held }
        async fn copies(&self, what: Option<Copied>) { let _ = self.asks.send(Ask::Copied(Self::held(what))); self.waits(200).await }
        async fn pulls(&self) { let _ = self.asks.send(Ask::Pull); self.waits(200).await }
        /// What gets pasted: `None` when nothing is.
        async fn pastes(&self, held: Held) -> Option<Vec<u8>> {
            let (done, there) = oneshot::channel();
            let _ = self.asks.send(Ask::Paste(held, done));
            let there = there.await.unwrap();
            let r = self.there.0.borrow();
            there.then(|| r.holds.first().map_or(Vec::new(), |h| h.1.clone()))
        }
        /// What the computer was told, and what went to the iPhone.
        fn told(&mut self) -> Vec<Copied> { std::iter::from_fn(|| self.news.try_recv().ok()).filter_map(|n| match n { News::Copied(c) => Some(c), _ => None }).collect() }
        fn put(&self) -> Vec<String> { std::mem::take(&mut self.there.0.borrow_mut().puts).iter().map(|p| String::from_utf8_lossy(p).into()).collect() }
    }
    fn text(t: &str) -> Option<Copied> { Some(Copied::Text(t.into())) }

    /// Whatever it counts for what comes from here, and however late it tells its changes.
    async fn each(test: impl AsyncFn(&dyn Fn() -> Room)) {
        for (by, late) in [(1, 1), (1, 20), (1, 90), (2, 1), (2, 90)] {
            let room = move || Room { holds: vec![(TEXT, b"before".to_vec())], count: 300, by, late, ..Default::default() };
            tokio::task::LocalSet::new().run_until(test(&room)).await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn each_way_once() {
        each(async |room| for silent in [false, true] {
            // What either held before is no news.
            let mut b = Both::new(Room { silent, ..room() }).await;
            b.pulls().await;
            assert_eq!((b.told(), b.put().len()), (vec![], 0));
            // From the computer: it comes back, and isn't news. Nor is it sent again when the
            // desktop's own list of copies takes it over, or when it is pasted.
            for _ in 0..2 { b.copies(text("a")).await }
            assert_eq!(b.pastes(Both::held(text("a"))).await.unwrap(), b"a");
            b.pulls().await;
            assert_eq!((b.told(), b.put()), (vec![], vec!["a".into()]));
            // From the iPhone: the same.
            b.there.holds(&[(TEXT, b"b")], 1);
            b.waits(100).await;
            b.pulls().await;
            assert_eq!(b.told(), [Copied::Text("b".into())]);
            b.copies(text("b")).await;
            assert_eq!((b.pastes(Both::held(text("b"))).await.unwrap(), b.put().len()), (b"b".to_vec(), 0));
            // Copied there again, much later, the one from here is news.
            b.copies(None).await;
            b.there.holds(&[(TEXT, b"a")], 1);
            b.waits(100).await;
            b.pulls().await;
            assert_eq!(b.told(), [Copied::Text("a".into())]);
        }).await;
    }

    /// What was copied last gets pasted. Never something older, on either side.
    #[tokio::test(start_paused = true)]
    async fn the_last_one_counts() {
        each(async |room| {
            // On the iPhone, an instant before, and it wasn't told yet: also what can't come
            // here. The computer still holds something older.
            for holds in [(TEXT, &b"new"[..]), ("public.jpeg", b"\xff\xd8\xff")] {
                let b = Both::new(Room { silent: true, ..room() }).await;
                b.copies(text("old")).await;
                b.put();
                b.there.holds(&[holds], 1);
                assert_eq!((b.pastes(Both::held(text("old"))).await.unwrap(), b.put().len()), (holds.1.to_vec(), 0));
                // Then on the computer again.
                b.copies(text("newer")).await;
                assert_eq!(b.pastes(Both::held(text("newer"))).await.unwrap(), b"newer");
            }
            // A picture was copied here, that only goes there to be pasted. A look at the
            // iPhone, which changed nothing, doesn't put its older text in its place.
            let mut b = Both::new(room()).await;
            b.there.holds(&[(TEXT, b"old")], 1);
            b.waits(100).await;
            assert_eq!(b.told().len(), 1);
            b.copies(None).await;
            b.pulls().await;
            assert_eq!(b.told(), []);
            assert_eq!(b.pastes(Both::held(Some(Copied::Png(b"png".to_vec())))).await.unwrap(), b"png");
            b.waits(200).await;
            assert_eq!(b.told(), []);
            // Something that nobody can bring there, or that can't be read: not the older one.
            b.copies(None).await;
            assert_eq!(b.pastes(Both::held(None)).await, None);
            let (_, unread) = oneshot::channel();
            assert_eq!(b.pastes(unread).await, None);
            // Nobody copied anything here since it opened: its own.
            let b = Both::new(room()).await;
            assert_eq!((b.pastes(Both::held(None)).await.unwrap(), b.put().len()), (b"before".to_vec(), 0));
            // An app there empties it: it is brought there again.
            b.copies(text("c")).await;
            b.there.holds(&[], 1);
            b.waits(100).await;
            assert_eq!((b.pastes(Both::held(text("c"))).await.unwrap(), b.put().len()), (b"c".to_vec(), 2));
            // It takes a while to read it. What was copied since comes after it.
            let (to, held) = oneshot::channel();
            let _ = b.asks.send(Ask::Copied(held));
            tokio::task::spawn_local(async move { sleep(Duration::from_millis(900)).await; let _ = to.send(text("slow")); });
            assert_eq!(b.pastes(Both::held(text("quick"))).await.unwrap(), b"quick");
        }).await;
    }

    /// They go to its photos, and don't come back. What was copied last is still that.
    #[tokio::test(start_paused = true)]
    async fn pictures_on_their_way() {
        each(async |room| for kind in [UTI_PNG, "public.jpeg"] {
            let mut b = Both::new(room()).await;
            b.there.holds(&[(TEXT, b"there")], 1);
            b.waits(100).await;
            assert_eq!(b.told().len(), 1);
            let (done, there) = oneshot::channel();
            let _ = b.asks.send(Ask::Photos(vec![Photo { kind, bytes: b"photo".to_vec() }], done));
            assert!(there.await.unwrap());
            b.waits(200).await;
            b.pulls().await;
            assert_eq!((b.told(), b.put()), (vec![], vec!["photo".into()]));
            assert_eq!(b.pastes(Both::held(text("there"))).await.unwrap(), b"there");
        }).await;
    }

    /// It didn't answer, or didn't want to tell its changes: it is asked again.
    #[tokio::test(start_paused = true)]
    async fn when_it_does_not_answer() {
        each(async |room| {
            let mut b = Both::new(Room { refuses: 1, ..room() }).await;
            b.there.holds(&[(TEXT, b"one")], 1);
            b.waits(100).await;
            assert_eq!(b.told(), []);
            b.pulls().await;
            assert_eq!(b.told(), [Copied::Text("one".into())]);
            b.there.holds(&[(TEXT, b"two")], 1);
            b.waits(100).await;
            assert_eq!(b.told(), [Copied::Text("two".into())]);
            // Nothing is pasted, rather than what it held before.
            b.there.0.borrow_mut().deaf = true;
            b.copies(text("three")).await;
            assert_eq!(b.pastes(Both::held(text("three"))).await, None);
            b.waits(20_000).await;
            b.there.0.borrow_mut().deaf = false;
            assert_eq!(b.pastes(Both::held(text("three"))).await.unwrap(), b"three");
            b.waits(200).await;
            assert_eq!(b.told(), []);
        }).await;
    }
}
