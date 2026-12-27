//! The mouse under the right stick. A small push moves it slowly and to the edge it goes at the
//! speed you chose; held there it speeds up, to cross the screen, and calms down as soon as you
//! ease off. Moving slowly, or on letting go, the buttons nearby pull the cursor to them.

// Only macOS says where the buttons are.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::jump::Target;

const DEADZONE: f32 = 0.14;
/// Pushed further than this, the stick is at its edge.
const EDGE: f32 = 0.9;
/// How long at the edge before it speeds up, and how long it takes to reach the top speed.
const BEFORE: f32 = 0.10;
const RISE: f32 = 0.45;
/// The top speed, against the one you chose.
const BOOST: f32 = 4.0;
/// Points per second that are fast enough whatever you chose.
const FASTEST: f32 = 4200.0;

/// Faster than this it is going somewhere else: nothing pulls it.
const CALM: f32 = 900.0;
/// How near a button pulls, in points: on the way, and where the stick is let go.
const NEAR: f64 = 10.0;
const NEAR_AT_REST: f64 = 24.0;
/// Up to this long, a side is held by its middle. Along a longer one the cursor moves freely.
const SHORT: f64 = 120.0;
/// How quickly it goes to the button, in seconds.
const GLIDE: f64 = 0.03;
/// After this long without moving it, the cursor may be somewhere else (the trackpad, a jump).
const ALONE: Duration = Duration::from_millis(100);

/// The side of a target the cursor stays on: its middle, or where it is along a long one.
fn hold(at: f64, start: f64, length: f64) -> f64 {
    if length <= SHORT {
        return start + length / 2.0;
    }
    at.clamp(start + 4.0, start + length - 4.0)
}

fn spot(target: &Target, at: (f64, f64)) -> (f64, f64) {
    (
        hold(at.0, target.x, target.w),
        hold(at.1, target.y, target.h),
    )
}

/// The button or link that pulls from `at`, if one is `near`. What holds others (a row, a card)
/// does not pull: its middle is none of them. The one that already holds the cursor is a little
/// harder to leave.
fn pull(targets: &[Target], at: (f64, f64), near: f64, held: Option<Target>) -> Option<Target> {
    let outside = |v: f64, start: f64, length: f64| (start - v).max(v - start - length).max(0.0);
    let score = |t: &Target| {
        let (wide, tall) = (t.w > SHORT, t.h > SHORT);
        // A page of text, a canvas: the cursor is free there.
        if wide && tall {
            return None;
        }
        let away = outside(at.0, t.x, t.w).hypot(outside(at.1, t.y, t.h));
        if away > near + 4.0 {
            return None;
        }
        if targets.iter().any(|o| o != t && t.covers(o)) {
            return None;
        }
        let kept = if held == Some(*t) { 4.0 } else { 0.0 };
        let score = away - kept;
        // Between two that hold it, the smaller one.
        (score <= near).then_some(score + t.w * t.h * 1e-6)
    };
    let mut best: Option<(Target, f64)> = None;
    for target in targets {
        if let Some(score) = score(target)
            && best.is_none_or(|(_, least)| score < least)
        {
            best = Some((*target, score));
        }
    }
    best.map(|(target, _)| target)
}

#[derive(Default)]
pub struct Pointer {
    /// How long the stick has been at its edge, in seconds.
    pushed: f32,
    heading: (f32, f32),
    /// Where the stick alone would have it.
    free: (f64, f64),
    /// Where it was left.
    shown: (f64, f64),
    /// What is still to go to where it should be, so that it glides there.
    offset: (f64, f64),
    held: Option<Target>,
    moved: Option<Instant>,
    /// The stick was let go and the cursor has not stopped yet.
    settling: bool,
}

impl Pointer {
    /// Points per second to the right and down for this push of the stick.
    pub fn speed(&mut self, stick: (f32, f32), chosen: f32, dt: f32) -> (f32, f32) {
        let push = stick.0.hypot(stick.1);
        if push <= DEADZONE {
            self.pushed = 0.0;
            return (0.0, 0.0);
        }
        let heading = (stick.0 / push, -stick.1 / push);
        let turned = heading.0 * self.heading.0 + heading.1 * self.heading.1 < 0.3;
        self.heading = heading;
        self.pushed = if push < EDGE || turned {
            0.0
        } else {
            self.pushed + dt
        };
        let push = ((push - DEADZONE) / (EDGE - DEADZONE)).min(1.0);
        let top = (chosen * BOOST).min(FASTEST).max(chosen);
        let rise = ((self.pushed - BEFORE) / RISE).clamp(0.0, 1.0);
        let speed = chosen * push * push + (top - chosen) * rise * rise;
        (heading.0 * speed, heading.1 * speed)
    }

    /// Where the cursor goes now, if it moves. `here` is where it is.
    pub fn step(
        &mut self,
        speed: (f32, f32),
        dt: f32,
        now: Instant,
        here: impl FnOnce() -> (f64, f64),
        targets: &[Target],
    ) -> Option<(f64, f64)> {
        let moving = speed != (0.0, 0.0);
        if !moving && !self.settling {
            return None;
        }
        let alone = self.moved.is_none_or(|at| now.duration_since(at) > ALONE);
        if moving && alone {
            self.shown = here();
            self.free = self.shown;
            self.offset = (0.0, 0.0);
            self.held = None;
        }
        self.moved = Some(now);
        let dt64 = f64::from(dt);
        self.free.0 += f64::from(speed.0) * dt64;
        self.free.1 += f64::from(speed.1) * dt64;

        let calm = speed.0.hypot(speed.1) <= CALM;
        let held = if moving {
            let targets = if calm { targets } else { &[] };
            pull(targets, self.free, NEAR, self.held)
        } else if self.held.is_none() {
            pull(targets, self.free, NEAR_AT_REST, None)
        } else {
            self.held
        };
        let goal = held.map_or(self.free, |t| spot(&t, self.free));
        if held != self.held {
            self.held = held;
            self.offset = (self.shown.0 - goal.0, self.shown.1 - goal.1);
        }
        let left = (-dt64 / GLIDE).exp();
        self.offset = (self.offset.0 * left, self.offset.1 * left);
        self.settling = moving || self.offset.0.hypot(self.offset.1) > 0.5;
        if !self.settling {
            self.offset = (0.0, 0.0);
            // From here on it is where you see it.
            self.free = goal;
        }
        self.shown = (goal.0 + self.offset.0, goal.1 + self.offset.1);
        Some(self.shown)
    }

    /// Where it could really go: the screen has edges.
    pub fn stopped_at(&mut self, at: (f64, f64)) {
        if at != self.shown {
            self.shown = at;
            self.free = at;
            self.offset = (0.0, 0.0);
            self.held = None;
        }
    }

    /// The cursor was moved in another way.
    pub fn forget(&mut self) {
        self.moved = None;
        self.settling = false;
        self.held = None;
    }
}

/// What can be clicked in the window in front, read apart while the cursor moves: an app may take
/// a while to say it.
pub struct Buttons {
    known: Arc<Mutex<Known>>,
    /// Goes up when what is on screen may have changed: what was being read is no longer true.
    turn: Arc<AtomicU64>,
    ask: Option<SyncSender<()>>,
}

/// After scrolling, the page still moves for this long.
const STILL: Duration = Duration::from_millis(120);

#[derive(Default)]
struct Known {
    targets: Arc<Vec<Target>>,
    until: Option<Instant>,
}

impl Buttons {
    pub fn new() -> Self {
        Self::reading(crate::jump::in_sight)
    }

    fn reading(read: impl Fn() -> Vec<Target> + Send + 'static) -> Self {
        let known = Arc::new(Mutex::new(Known::default()));
        let turn = Arc::new(AtomicU64::new(0));
        let (ask, asked) = sync_channel::<()>(1);
        let (kept, turns) = (Arc::clone(&known), Arc::clone(&turn));
        let reader = move || {
            let mut read_at = 0;
            while asked.recv().is_ok() {
                // While it scrolls, where things are is not worth reading.
                let mut turn = turns.load(Ordering::Relaxed);
                while turn != read_at {
                    std::thread::sleep(STILL);
                    read_at = turn;
                    turn = turns.load(Ordering::Relaxed);
                }
                let began = Instant::now();
                let targets = Arc::new(read());
                let took = began.elapsed();
                if let Ok(mut known) = kept.lock()
                    && turn == turns.load(Ordering::Relaxed)
                {
                    known.targets = targets;
                    known.until = Some(Instant::now() + Duration::from_millis(1500) + took);
                }
                // A page that takes long to read is read less often.
                let rest =
                    (took * 4).clamp(Duration::from_millis(250), Duration::from_millis(1200));
                // Unless something changes: then what is known is no longer true.
                let until = Instant::now() + rest;
                while Instant::now() < until && turn == turns.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        };
        let started = std::thread::Builder::new()
            .name("buttons".into())
            .spawn(reader);
        Self {
            known,
            turn,
            ask: started.ok().map(|_| ask),
        }
    }

    /// What is known by now; asks for it again.
    pub fn now(&self) -> Arc<Vec<Target>> {
        if let Some(ask) = &self.ask {
            let _ = ask.try_send(());
        }
        let known = self.known.lock().ok();
        known
            .filter(|k| k.until.is_some_and(|until| Instant::now() < until))
            .map(|k| Arc::clone(&k.targets))
            .unwrap_or_default()
    }

    /// The page scrolled: they are read again as soon as it stops, for when the cursor moves.
    pub fn scrolled(&self) {
        self.changed();
        if let Some(ask) = &self.ask {
            let _ = ask.try_send(());
        }
    }

    /// Something was pressed: the buttons may be elsewhere.
    pub fn changed(&self) {
        self.turn.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut known) = self.known.lock() {
            known.until = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.004;

    fn t(x: f64, y: f64, w: f64, h: f64) -> Target {
        Target { x, y, w, h }
    }

    /// A hand on the stick, from `at`.
    struct Hand {
        pointer: Pointer,
        now: Instant,
        at: (f64, f64),
        targets: Vec<Target>,
    }

    impl Hand {
        fn new(at: (f64, f64), targets: &[Target]) -> Self {
            Self {
                pointer: Pointer::default(),
                now: Instant::now(),
                at,
                targets: targets.to_vec(),
            }
        }

        fn push(&mut self, stick: (f32, f32), seconds: f32) -> &mut Self {
            for _ in 0..(seconds / DT).round() as usize {
                self.now += Duration::from_secs_f32(DT);
                let speed = self.pointer.speed(stick, 700.0, DT);
                let at = self.at;
                if let Some(to) = self.pointer.step(speed, DT, self.now, || at, &self.targets) {
                    self.at = to;
                }
            }
            self
        }

        fn rest(&mut self) -> (f64, f64) {
            self.push((0.0, 0.0), 0.4).at
        }
    }

    fn near(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).hypot(a.1 - b.1) < 1.0
    }

    #[test]
    fn a_little_push_is_slow_and_the_edge_speeds_up() {
        let mut p = Pointer::default();
        assert_eq!(p.speed((0.1, 0.0), 700.0, DT), (0.0, 0.0));
        let little = p.speed((0.35, 0.0), 700.0, DT).0;
        assert!(little > 20.0 && little < 100.0, "{little}");
        // The first moment at the edge is the speed you chose, in every direction.
        assert!((p.speed((1.0, 0.0), 700.0, DT).0 - 700.0).abs() < 1.0);
        let down = p.speed((0.0, -1.0), 700.0, DT);
        assert!((down.1 - 700.0).abs() < 1.0 && down.0.abs() < 1.0);
        for _ in 0..200 {
            p.speed((0.0, -1.0), 700.0, DT);
        }
        assert!((p.speed((0.0, -1.0), 700.0, DT).1 - 2800.0).abs() < 1.0);
        // Easing off or turning back calms it at once.
        assert!(p.speed((0.0, -0.8), 700.0, DT).1 < 700.0);
        for _ in 0..200 {
            p.speed((0.0, -1.0), 700.0, DT);
        }
        assert!((p.speed((0.0, 1.0), 700.0, DT).1 + 700.0).abs() < 1.0);
    }

    #[test]
    fn crosses_the_screen_in_less_than_a_second() {
        let mut hand = Hand::new((0.0, 500.0), &[]);
        assert!(hand.push((1.0, 0.0), 0.9).at.0 > 1500.0);
    }

    #[test]
    fn the_button_nearby_takes_the_cursor_and_lets_it_go() {
        let button = t(100.0, 100.0, 30.0, 20.0);
        // Let go a little before it.
        let mut hand = Hand::new((60.0, 108.0), &[button]);
        hand.push((0.5, 0.0), 0.15);
        assert!(hand.at.0 < 95.0, "{:?}", hand.at);
        assert!(near(hand.rest(), (115.0, 110.0)), "{:?}", hand.at);
        // It stays while nobody pushes, and a short push takes it out.
        assert!(near(hand.rest(), (115.0, 110.0)));
        hand.push((0.0, 0.7), 0.35);
        assert!(hand.rest().1 < 80.0, "{:?}", hand.at);
        // Far from it nothing happens.
        let mut far = Hand::new((300.0, 300.0), &[button]);
        let stopped = far.push((0.5, 0.0), 0.2).at;
        assert!(near(far.rest(), stopped));
    }

    #[test]
    fn it_goes_past_the_buttons_when_fast() {
        let row: Vec<Target> = (0..40)
            .map(|i| t(f64::from(i) * 40.0, 100.0, 30.0, 20.0))
            .collect();
        let mut free = Hand::new((0.0, 104.0), &[]);
        let mut hand = Hand::new((0.0, 104.0), &row);
        let (a, b) = (
            free.push((1.0, 0.0), 0.6).at.0,
            hand.push((1.0, 0.0), 0.6).at.0,
        );
        assert!((a - b).abs() < 2.0, "{a} {b}");
    }

    #[test]
    fn a_row_is_held_by_its_height_and_one_with_buttons_lets_them_win() {
        let row = t(0.0, 100.0, 900.0, 30.0);
        let inside = t(800.0, 105.0, 20.0, 20.0);
        let all = [row, inside];
        let at = |x, y| pull(&all, (x, y), NEAR, None);
        assert_eq!(pull(&[row], (400.0, 104.0), NEAR, None), Some(row));
        assert_eq!(at(400.0, 104.0), None);
        assert_eq!(spot(&row, (400.0, 104.0)), (400.0, 115.0));
        assert_eq!(at(796.0, 110.0), Some(inside));
        // A page of text holds nothing.
        let page = [t(0.0, 0.0, 900.0, 700.0)];
        assert_eq!(pull(&page, (400.0, 104.0), NEAR, None), None);
    }

    #[test]
    fn a_long_link_pulls_like_a_button() {
        let link = t(100.0, 100.0, 245.0, 19.0);
        assert_eq!(pull(&[link], (200.0, 91.0), NEAR, None), Some(link));
        // Let go above it, the cursor ends on its line.
        let mut hand = Hand::new((200.0, 60.0), &[link]);
        hand.push((0.0, -0.5), 0.15);
        assert!(hand.at.1 < 90.0, "{:?}", hand.at);
        assert!(near(hand.rest(), (200.0, 109.5)), "{:?}", hand.at);
        // One in a row wins over the row.
        let row = t(0.0, 90.0, 900.0, 40.0);
        let all = [row, link];
        assert_eq!(pull(&all, (92.0, 110.0), NEAR, None), Some(link));
        assert_eq!(pull(&all, (600.0, 110.0), NEAR, None), None);
        // A cell of a table does not take the cursor below the link at its top.
        let cell = t(100.0, 90.0, 110.0, 83.0);
        let title = t(104.0, 94.0, 88.0, 18.0);
        assert_eq!(pull(&[cell, title], (140.0, 135.0), NEAR, None), None);
        assert_eq!(
            pull(&[cell, title], (140.0, 118.0), NEAR, None),
            Some(title)
        );
    }

    #[test]
    fn after_a_scroll_they_are_read_without_moving_the_cursor() {
        let buttons = Buttons::reading(|| vec![t(0.0, 0.0, 10.0, 10.0)]);
        buttons.scrolled();
        let known = || buttons.known.lock().is_ok_and(|k| k.until.is_some());
        let end = Instant::now() + Duration::from_secs(5);
        while !known() {
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(buttons.now().len(), 1);
    }

    #[test]
    fn the_edge_of_the_screen_stops_it() {
        let mut p = Pointer::default();
        let now = Instant::now();
        assert!(
            p.step((700.0, 0.0), DT, now, || (10.0, 10.0), &[])
                .is_some()
        );
        p.stopped_at((11.0, 10.0));
        let next = p.step((-700.0, 0.0), DT, now, || (0.0, 0.0), &[]);
        assert!(next.is_some_and(|(x, _)| x < 11.0));
    }

    #[test]
    fn what_was_read_before_a_change_is_dropped() {
        let buttons = Buttons::reading(|| {
            std::thread::sleep(Duration::from_millis(60));
            vec![t(0.0, 0.0, 10.0, 10.0)]
        });
        assert!(buttons.now().is_empty());
        std::thread::sleep(Duration::from_millis(20));
        buttons.changed();
        std::thread::sleep(Duration::from_millis(100));
        assert!(buttons.now().is_empty());
        let end = Instant::now() + Duration::from_secs(5);
        while buttons.now().is_empty() {
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(5));
        }
        buttons.changed();
        assert!(buttons.now().is_empty());
    }
}
