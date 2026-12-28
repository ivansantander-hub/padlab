//! When PadLab draws. Nothing on the screen changes most of the time, so it draws at the speed of
//! the screen only while something moves or the pad is in use, and looks now and then otherwise.
//! Other threads say here that there is something new.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, OnceLock};
use std::time::{Duration, Instant};

use eframe::egui;

const SMOOTH: Duration = Duration::from_millis(16);
/// The pad is in use with nothing on the screen: it may open something.
const READY: Duration = Duration::from_millis(50);
/// The mark of something at work turns in steps, as the system's own.
pub const TURNING: Duration = Duration::from_millis(100);
/// With a panel over the other apps: its sessions and conversations change by themselves.
const PANEL: Duration = Duration::from_millis(100);
/// With only the main window.
const WINDOW: Duration = Duration::from_millis(250);
/// With nothing on the screen. What must be seen at once wakes it up.
const HIDDEN: Duration = Duration::from_millis(500);
/// How long the hidden main window goes without being painted, at most.
const PAINTED: Duration = Duration::from_secs(1);
/// How often it gives back the memory it no longer uses, at a quiet moment.
const GIVING: Duration = Duration::from_secs(30);
/// How long after the screens change (one is added, or its size does) what is given to the graphics
/// card may be lost: macOS takes it, says nothing, and forgets it.
const SETTLING: u64 = 3000;
/// How often the letters are given again meanwhile.
const AGAIN: Duration = Duration::from_millis(100);
/// How long after using the pad things may still be moving.
const AFTERWARDS: u64 = 1500;
/// How long after the pad last said anything its measures still change.
const MEASURING: u64 = 500;

static UI: OnceLock<egui::Context> = OnceLock::new();
static START: LazyLock<Instant> = LazyLock::new(Instant::now);
/// Milliseconds since `START`; 0 is never.
static TOUCHED: AtomicU64 = AtomicU64::new(0);
static HEARD: AtomicU64 = AtomicU64::new(0);
/// The window that measures the pad is on the screen, so every reading matters.
static MEASURES: AtomicBool = AtomicBool::new(false);
/// Someone asked for a frame that a hidden window would not draw by itself.
static DUE: AtomicBool = AtomicBool::new(false);
/// Something was given to the graphics card outside a frame. Only the main window's frame may have
/// it, and it stays there until that window is painted, hidden or not.
static LOADED: AtomicBool = AtomicBool::new(false);
/// When the screens last changed, as `TOUCHED`.
static SCREENS: AtomicU64 = AtomicU64::new(0);
/// Some panel was drawn in this frame.
static PANELS: AtomicBool = AtomicBool::new(false);
/// The last one drawn does not change by itself.
static STILL: AtomicBool = AtomicBool::new(false);
/// What is being drawn moves: the next frame, in milliseconds. `u64::MAX` when nothing does.
static SOON: AtomicU64 = AtomicU64::new(u64::MAX);

fn millis() -> u64 {
    u64::try_from(START.elapsed().as_millis())
        .unwrap_or(u64::MAX)
        .max(1)
}

/// The window to wake up.
pub fn start(ctx: &egui::Context) {
    let _ = UI.set(ctx.clone());
    #[cfg(target_os = "macos")]
    watch_screens();
}

/// macOS says it when the screens are about to change and when they have.
#[cfg(target_os = "macos")]
fn watch_screens() {
    use std::ffi::c_void;
    type Changed = extern "C" fn(u32, u32, *mut c_void);
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGDisplayRegisterReconfigurationCallback(changed: Changed, info: *mut c_void) -> i32;
    }
    extern "C" fn changed(_screen: u32, _what: u32, _info: *mut c_void) {
        SCREENS.store(millis(), Ordering::Relaxed);
        wake();
    }
    // SAFETY: a documented call; the function lives as long as the program and uses no info.
    unsafe {
        CGDisplayRegisterReconfigurationCallback(changed, std::ptr::null_mut());
    }
}

/// Something changed that has to be seen now.
pub fn wake() {
    DUE.store(true, Ordering::Relaxed);
    if let Some(ctx) = UI.get() {
        ctx.request_repaint();
    }
}

/// A picture was loaded in another thread.
pub fn loaded() {
    LOADED.store(true, Ordering::Relaxed);
    wake();
}

/// A panel is drawn in this frame, in its own window.
pub fn panel_drawn() {
    PANELS.store(true, Ordering::Relaxed);
    STILL.store(false, Ordering::Relaxed);
}

/// That panel can be there for long, and whoever changes it says so.
pub fn panel_still() {
    STILL.store(true, Ordering::Relaxed);
}

fn whole_letters(ctx: &egui::Context) {
    let whole = ctx.fonts(|f| f.image());
    let options = egui::epaint::TextureAtlas::texture_options();
    let whole = egui::epaint::ImageDelta::full(whole, options);
    let textures = ctx.tex_manager();
    textures.write().set(egui::TextureId::default(), whole);
}

/// The pad is being used.
pub fn touched() {
    let now = millis();
    let before = TOUCHED.swap(now, Ordering::Relaxed);
    // While it is in use the window already draws one frame after another.
    if before == 0 || now - before.min(now) > AFTERWARDS / 2 {
        wake();
    }
}

/// The pad said something, even if only that a stick at rest trembles.
pub fn heard() {
    let now = millis();
    let before = HEARD.swap(now, Ordering::Relaxed);
    let quiet = before == 0 || now - before.min(now) > MEASURING / 2;
    if quiet && MEASURES.load(Ordering::Relaxed) {
        wake();
    }
}

/// What is being drawn moves: draw again after `wait` at most.
pub fn soon(wait: Duration) {
    let wait = u64::try_from(wait.as_millis()).unwrap_or(u64::MAX);
    SOON.fetch_min(wait, Ordering::Relaxed);
}

/// What is on the screen after drawing a frame.
#[derive(Clone, Copy, Default)]
pub struct Shown {
    pub window: bool,
    /// The main window is painted in this frame, seen or not.
    pub painted: bool,
    /// Something over the other apps.
    pub panel: bool,
    /// Nothing changes in it by itself.
    pub still: bool,
    /// The section in the window shows what the pad says as it says it.
    pub measures: bool,
    /// A demo, a vibration or a notice on its way.
    pub moving: bool,
}

/// How long until the next frame.
fn wait(shown: Shown, touched: Option<u64>, heard: Option<u64>, soon: u64) -> Duration {
    let recent = |ago: Option<u64>, limit: u64| ago.is_some_and(|ago| ago < limit);
    let seen = shown.window || shown.panel;
    if shown.moving
        || seen && recent(touched, AFTERWARDS)
        || shown.window && shown.measures && recent(heard, MEASURING)
    {
        return SMOOTH;
    }
    let calm = if recent(touched, AFTERWARDS) {
        READY
    } else if shown.panel && !shown.still {
        PANEL
    } else if shown.window || shown.panel {
        WINDOW
    } else {
        HIDDEN
    };
    calm.min(Duration::from_millis(soon)).max(SMOOTH)
}

/// Whether the main window, hidden, has to be painted.
fn asks(panel: bool, loaded: bool, painted: Option<Duration>) -> bool {
    !panel || loaded || painted.is_none_or(|ago| ago > PAINTED)
}

/// Gives the system back the memory that pictures and closed panels left free: macOS counts it as
/// used until then.
#[cfg(target_os = "macos")]
fn give_back() {
    unsafe extern "C" {
        fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
    }
    // SAFETY: a documented libc call, safe from any thread; no zone means all of them, and no goal,
    // as much as there is.
    unsafe {
        malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
    }
}

#[cfg(not(target_os = "macos"))]
const fn give_back() {}

/// Decides when the next frame is.
#[derive(Default)]
pub struct Pace {
    next: Option<Instant>,
    /// When something over the other apps was last drawn.
    panel: Option<Instant>,
    /// When the main window was last painted, seen or not.
    painted: Option<Instant>,
    /// When it last gave memory back.
    gave: Option<Instant>,
    /// Asked in this frame to paint the hidden window; the next one is.
    asking: bool,
    /// Asked in one before: this frame is painted.
    asked: bool,
    /// The main window may have letters that it did not paint, old by the time it does.
    kept: bool,
    /// Letters that only it got: the panels do not have them.
    missing: bool,
    /// When the letters were last given again because the screens changed.
    again: Option<Instant>,
}

impl Pace {
    /// Before each frame. egui draws no hidden window unless it is asked to, each time, and
    /// asking brings another frame at once: so only when its time has come.
    pub fn before(&mut self, ctx: &egui::Context) {
        self.asked |= std::mem::take(&mut self.asking);
        let now = Instant::now();
        let left = self.next.map_or(Duration::ZERO, |at| at - now.min(at));
        if DUE.swap(false, Ordering::Relaxed) || left.is_zero() {
            self.next = Some(now + HIDDEN);
            let seen = ctx.input(|i| i.viewport().visible()) == Some(true);
            // With a panel on the screen egui draws by itself: asking too would draw it twice.
            let panel = self.panel.is_some_and(|at| at.elapsed() < HIDDEN);
            let loaded = LOADED.swap(false, Ordering::Relaxed);
            if !seen && asks(panel, loaded, self.painted.map(|at| now - at)) {
                self.painted = Some(now);
                self.asking = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            }
        } else {
            ctx.request_repaint_after(left);
        }
    }

    /// Before drawing the panels, with the letters of the main window already chosen.
    ///
    /// All windows share one picture with every letter, and egui gives its changes to the first
    /// one that ends its frame. The main window keeps them until it is painted, which a hidden one
    /// may not be, and then puts them over newer ones: letters would be missing in every window
    /// until the picture grows. So whoever comes after that gets the whole picture.
    pub fn panels(&mut self, ctx: &egui::Context) {
        PANELS.store(false, Ordering::Relaxed);
        let changed = SCREENS.load(Ordering::Relaxed);
        let settling = changed > 0 && millis().saturating_sub(changed) < SETTLING;
        if settling {
            soon(AGAIN);
        }
        let again = settling && self.again.is_none_or(|at| at.elapsed() >= AGAIN);
        if again {
            self.again = Some(Instant::now());
        }
        if self.missing || again {
            whole_letters(ctx);
        }
    }

    /// After each frame.
    pub fn after(&mut self, ctx: &egui::Context, shown: Shown) {
        MEASURES.store(shown.window && shown.measures, Ordering::Relaxed);
        let painted = shown.painted || self.asked;
        self.asked = false;
        self.missing |= !painted && !PANELS.load(Ordering::Relaxed);
        if self.kept || self.missing {
            if painted || self.asking {
                whole_letters(ctx);
            }
            if self.missing {
                // Soon, to be done with it.
                LOADED.store(true, Ordering::Relaxed);
            }
        }
        self.kept = !painted;
        self.missing &= !painted;
        let ago = |at: &AtomicU64| {
            let at = at.load(Ordering::Relaxed);
            (at > 0).then(|| millis().saturating_sub(at))
        };
        let soon = SOON.swap(u64::MAX, Ordering::Relaxed);
        let still = STILL.swap(false, Ordering::Relaxed);
        let shown = Shown { still, ..shown };
        let wait = wait(shown, ago(&TOUCHED), ago(&HEARD), soon);
        if wait >= PANEL && self.gave.is_none_or(|at| at.elapsed() > GIVING) {
            give_back();
            self.gave = Some(Instant::now());
        }
        self.panel = shown.panel.then(Instant::now);
        self.next = Some(Instant::now() + wait);
        ctx.request_repaint_after(wait);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTHING: u64 = u64::MAX;

    #[test]
    fn draws_little_when_nothing_happens() {
        let hidden = Shown::default();
        let window = Shown {
            window: true,
            ..hidden
        };
        let panel = Shown {
            panel: true,
            ..hidden
        };
        assert_eq!(wait(hidden, None, None, NOTHING), HIDDEN);
        assert_eq!(wait(window, Some(9000), None, NOTHING), WINDOW);
        assert_eq!(wait(panel, Some(9000), Some(10), NOTHING), PANEL);
        let still = Shown {
            still: true,
            ..panel
        };
        assert_eq!(wait(still, Some(9000), None, NOTHING), WINDOW);
        assert_eq!(wait(still, Some(10), None, NOTHING), SMOOTH);
        assert_eq!(wait(window, None, None, 100), TURNING);
        // Never faster than the screen.
        assert_eq!(wait(window, None, None, 0), SMOOTH);
    }

    #[test]
    fn a_picture_loaded_apart_reaches_the_screen_with_a_panel_open() {
        let lately = Some(Duration::from_millis(100));
        assert!(!asks(true, false, lately));
        assert!(asks(true, true, lately));
        assert!(asks(true, false, Some(Duration::from_secs(2))));
        assert!(asks(false, false, lately));
    }

    #[test]
    fn letters_a_hidden_window_kept_never_spoil_the_others() {
        // What the panels get, and what the main window keeps or paints.
        let frame = |pace: &mut Pace, asks: bool, painted: bool, panel: bool| {
            let ctx = egui::Context::default();
            // The first frame gives the whole picture anyway.
            let mut first = ctx.run_ui(egui::RawInput::default(), |_| {});
            first.textures_delta.clear();
            let mut seen = [false; 2];
            for (at, seen) in seen.iter_mut().enumerate() {
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                    if at == 0 {
                        pace.asked |= std::mem::take(&mut pace.asking);
                        pace.asking = asks;
                        pace.panels(ui.ctx());
                    } else {
                        if panel {
                            panel_drawn();
                        }
                        let shown = Shown {
                            painted,
                            panel: true,
                            ..Shown::default()
                        };
                        pace.after(ui.ctx(), shown);
                    }
                });
                let letters = out.textures_delta.set.get(&egui::TextureId::default());
                *seen = letters.is_some_and(|l| l.iter().any(egui::epaint::ImageDelta::is_whole));
                out.textures_delta.clear();
            }
            seen
        };
        let mut pace = Pace::default();
        assert_eq!(frame(&mut pace, false, true, true), [false, false]);
        // Hidden, with a panel that gets everything: nothing to repair until it is painted.
        assert_eq!(frame(&mut pace, false, false, true), [false, false]);
        // The panel is about to open, but nothing is drawn: the letters stay in the hidden one.
        assert_eq!(frame(&mut pace, false, false, false), [false, false]);
        assert_eq!(frame(&mut pace, false, false, true), [true, false]);
        // Seen again: it paints the right ones, not those it kept.
        assert_eq!(frame(&mut pace, false, true, true), [true, true]);
        assert_eq!(frame(&mut pace, false, true, true), [false, false]);
        // The same when it is painted hidden: in the frame after asking, and only in that one.
        assert_eq!(frame(&mut pace, true, false, true), [false, false]);
        assert_eq!(frame(&mut pace, false, false, true), [false, true]);
        assert_eq!(frame(&mut pace, false, false, false), [false, false]);
        assert_eq!(frame(&mut pace, false, false, true), [true, false]);
    }

    #[test]
    fn follows_the_pad_smoothly_while_it_is_used() {
        let window = Shown {
            window: true,
            ..Shown::default()
        };
        assert_eq!(wait(window, Some(20), None, NOTHING), SMOOTH);
        // With nothing on the screen it only gets ready.
        assert_eq!(wait(Shown::default(), Some(20), None, NOTHING), READY);
        // A stick that trembles counts only where it is measured.
        assert_eq!(wait(window, None, Some(20), NOTHING), WINDOW);
        let measures = Shown {
            measures: true,
            ..window
        };
        assert_eq!(wait(measures, None, Some(20), NOTHING), SMOOTH);
        let moving = Shown {
            moving: true,
            ..Shown::default()
        };
        assert_eq!(wait(moving, None, None, NOTHING), SMOOTH);
    }
}
