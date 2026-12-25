//! Who a sound is for. One that begins just after something was done from here is heard
//! here, and the iPhone keeps quiet meanwhile. Any other stays on the iPhone, and one that
//! was paused goes to where it is played again.
use std::time::{Duration, Instant};

/// How long an app may take to begin once it was touched.
const REACH: Duration = Duration::from_secs(10);
/// A shorter silence is part of the sound.
const PAUSE: Duration = Duration::from_millis(1500);
/// After a longer one, what comes next has nothing to do with it.
const LEFT: Duration = Duration::from_secs(10);
/// Packets with something to hear, of a hundredth of a second: this one isn't a mere click.
const LASTS: u32 = 100;

/// What the iPhone is to do: play it itself, keep quiet if it says that it plays, or keep
/// quiet as something surely does.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Iphone { #[default] Plays, Quiet, Surely }

/// What the iPhone says of what plays, when it does.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Player { #[default] Unknown, Paused, Plays, Louder }

#[derive(Default)]
pub struct Whose { hand: Option<Instant>, last: Option<Instant>, count: u32, player: Player, paused: bool, pub here: bool, told: Iphone }

impl Whose {
    /// Something was done from here.
    pub fn hand(&mut self, at: Instant) { self.hand = Some(at) }
    /// A packet came, with something to hear or not.
    pub fn sound(&mut self, heard: bool, at: Instant) -> bool {
        let calm = self.last.map(|l| at.saturating_duration_since(l));
        if !heard { if calm.is_some_and(|c| c > LEFT) { self.here = false } return self.here }
        if calm.is_none_or(|c| c > PAUSE) {
            self.count = 0;
            let ours = self.hand.is_some_and(|h| at.saturating_duration_since(h) < REACH && self.last.is_none_or(|l| h > l));
            if ours { self.here = true } else if self.paused || calm.is_none_or(|c| c > LEFT) { self.here = false }
        }
        // Heard again, it isn't paused any more, once the iPhone has said so too.
        if self.player != Player::Paused { self.paused = false }
        self.last = Some(at);
        self.count = self.count.saturating_add(1);
        self.here
    }
    /// Between two songs it may say so for an instant: only a silence makes it a pause.
    pub fn player(&mut self, p: Player) {
        if std::mem::replace(&mut self.player, p) == p { return }
        match p { Player::Paused => self.paused = true, Player::Louder => self.here = false, _ => {} }
    }
    /// The iPhone rings, somebody talks on it, or it isn't there any more.
    pub fn away(&mut self) { *self = Self { told: self.told, player: self.player, ..Default::default() } }
    /// What the iPhone is to be told, when that has changed.
    pub fn news(&mut self) -> Option<Iphone> {
        let now = if !self.here { Iphone::Plays } else if self.count >= LASTS { Iphone::Surely } else { Iphone::Quiet };
        (std::mem::replace(&mut self.told, now) != now).then_some(now)
    }
    pub fn told(&self) -> Iphone { self.told }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Iphone::*;

    struct Scene { w: Whose, at: Instant }
    impl Scene {
        fn new() -> Self { Self { w: Whose::default(), at: Instant::now() } }
        /// So many seconds of sound or of silence, and all that the iPhone was told.
        fn goes(&mut self, heard: bool, seconds: f32) -> Vec<Iphone> { (0..(seconds * 100.0) as u32).filter_map(|_| { self.at += Duration::from_millis(10); self.w.sound(heard, self.at); self.w.news() }).collect() }
        fn hand(&mut self) { self.w.hand(self.at) }
    }

    #[test] fn begun_from_here_it_is_heard_here() {
        let mut s = Scene::new();
        s.goes(false, 5.0); s.hand();
        assert_eq!(s.goes(false, 4.0), []);
        assert_eq!(s.goes(true, 60.0), [Quiet, Surely]);
        // The next song, by itself.
        assert_eq!(s.goes(false, 5.0), []);
        assert_eq!((s.goes(true, 0.5), s.w.here), (vec![Quiet], true));
        assert_eq!(s.goes(false, 11.0), [Plays]);
        assert_eq!((s.goes(true, 5.0), s.w.here), (vec![], false));
    }
    #[test] fn begun_on_the_iphone_it_stays_there() {
        let mut s = Scene::new();
        assert_eq!(s.goes(true, 5.0), []);
        // Whatever is done from here meanwhile, as long as it goes on.
        for _ in 0..20 { s.hand(); assert_eq!(s.goes(true, 1.0), []); s.hand(); assert_eq!(s.goes(false, 1.0), []) }
        // Another one is begun from here.
        s.goes(false, 2.0); s.hand();
        assert_eq!(s.goes(true, 2.0), [Quiet, Surely]);
    }
    /// Paused here, and played again wherever that is.
    #[test] fn a_pause_lets_it_change_sides() {
        for _ in 0..3 {
            let mut s = Scene::new();
            s.hand(); s.w.player(Player::Plays); s.goes(true, 20.0);
            s.hand(); s.goes(true, 0.2); s.w.player(Player::Paused); s.goes(true, 0.1);
            assert_eq!(s.goes(false, 2.0), []);
            s.w.player(Player::Plays);
            assert_eq!((s.goes(true, 3.0), s.w.here), (vec![Plays], false), "on the iPhone");
            s.w.player(Player::Paused); s.goes(false, 2.0); s.hand(); s.w.player(Player::Plays);
            assert_eq!((s.goes(true, 3.0), s.w.here), (vec![Quiet, Surely], true), "and from here again");
            s.w.player(Player::Paused); s.goes(false, 3.0); s.hand();
            // Its sound may come before its word.
            assert_eq!((s.goes(true, 0.3), s.w.here), (vec![Quiet], true)); s.w.player(Player::Plays);
            assert_eq!((s.goes(true, 3.0), s.w.here), (vec![Surely], true));
            // From one song to the next, it says that nothing plays for an instant.
            s.w.player(Player::Paused); s.goes(false, 0.8); s.w.player(Player::Plays);
            s.goes(true, 60.0);
            assert!(s.w.here);
            s.goes(false, 2.0); s.goes(true, 1.0);
            assert!(s.w.here, "nor is that a pause, long after");
        }
    }
    #[test] fn made_louder_there_it_is_wanted_there() {
        let mut s = Scene::new();
        s.hand(); s.goes(true, 5.0); s.w.player(Player::Louder);
        assert_eq!((s.goes(true, 5.0), s.w.here), (vec![Plays], false));
    }
    #[test] fn too_long_after_a_touch_it_has_nothing_to_do_with_it() {
        let mut s = Scene::new();
        s.hand(); s.goes(false, 11.0);
        assert_eq!(s.goes(true, 5.0), []);
    }
    #[test] fn a_click_doesnt_surely_play() {
        let mut s = Scene::new();
        s.hand();
        assert_eq!(s.goes(true, 0.3), [Quiet]);
        assert_eq!(s.goes(false, 11.0), [Plays]);
    }
    #[test] fn a_call_is_the_iphones() {
        let mut s = Scene::new();
        s.hand(); s.goes(true, 5.0); s.w.away();
        assert_eq!((s.w.news(), s.w.here), (Some(Plays), false));
    }
}
