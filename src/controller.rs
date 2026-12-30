//! "controller mode": the pad drives the computer. Buttons become keys (with LT as a second layer), the
//! right stick moves the mouse, the left stick scrolls and RT clicks. It runs on its own thread
//! with its own gilrs, so it keeps working while another app (a terminal, a browser) is in front.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use enigo::{
    Axis as ScrollAxis, Button as MouseButton, Direction, Enigo, Key, Keyboard, Mouse, Settings,
};
use gilrs::ev::filter::{Filter, axis_dpad_to_button};
use gilrs::{Axis, Button, EventType};

use crate::floating::{self, Dock};
use crate::input::{Control, raw_gilrs};
use crate::keymap::{Act, Click, Mod, Profile};
use crate::typing::{Event, Shortcut, Stroke};

/// Controls whose action fires on release, so that pressing both together can toggle the mode.
const TOGGLE_PAIR: [Control; 2] = [Control::View, Control::Menu];

#[derive(Clone)]
pub struct Config {
    pub enabled: bool,
    pub profile: usize,
    /// Points per second when the stick gets to its edge; held there it goes faster.
    pub mouse_speed: f32,
    /// The buttons nearby pull the cursor.
    pub magnet: bool,
    /// Scroll lines per second at full stick.
    pub scroll_speed: f32,
    /// Show what each button did in a small label at the top right of the screen.
    pub hud: bool,
    /// Pause what is playing while Claude's voice (Y) listens.
    pub pause_media: bool,
    /// Vibrate when Claude Code finishes or needs an answer (sent by its hooks).
    pub claude_haptics: bool,
    /// Dictate (X) with Claude's voice instead of macOS Dictation.
    pub claude_dictation: bool,
    /// The language to dictate in, as «es»; empty follows the computer's.
    pub dictation_language: String,
    /// The words it writes wrong, as [`crate::words::Words`] reads them.
    pub dictation_words: String,
    /// Control the TV from the panel.
    pub tv: bool,
    /// Orders for the Mac, said with X.
    pub voice_orders: bool,
    /// Claude does the orders that are not understood here; it sees the window in front.
    pub assistant: bool,
    /// When and how it answers out loud.
    pub speech: crate::speech::Choice,
    /// Where the panels go on the screen.
    pub dock: Dock,
    /// Opens the panel ready to write, in any app.
    pub shortcut: Shortcut,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            profile: 0,
            mouse_speed: 1400.0,
            magnet: true,
            scroll_speed: 18.0,
            hud: true,
            pause_media: true,
            claude_haptics: true,
            claude_dictation: true,
            dictation_language: String::new(),
            dictation_words: String::new(),
            tv: false,
            voice_orders: true,
            assistant: false,
            speech: crate::speech::Choice::default(),
            dock: Dock::Center,
            shortcut: Shortcut::default(),
        }
    }
}

/// Where PadLab keeps its settings.
pub fn settings_dir() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    let mut path = std::path::PathBuf::from(home);
    if cfg!(target_os = "macos") {
        path.push("Library/Application Support/PadLab");
    } else {
        path.push(".config/padlab");
    }
    Some(path)
}

impl Config {
    fn path() -> Option<std::path::PathBuf> {
        settings_dir().map(|d| d.join("controller.json"))
    }

    /// The file older versions saved to; read once when `controller.json` does not exist yet.
    fn legacy_path() -> Option<std::path::PathBuf> {
        settings_dir().map(|d| d.join("mando.json"))
    }

    /// The settings saved last time (controller mode on/off, profile, speeds), else the defaults.
    pub fn load() -> Self {
        let mut config = Self::default();
        let saved = Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .or_else(|| Self::legacy_path().and_then(|p| std::fs::read_to_string(p).ok()))
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
        if let Some(v) = saved {
            if let Some(on) = v["enabled"].as_bool() {
                config.enabled = on;
            }
            if let Some(profile) = v["profile"].as_u64().and_then(|p| usize::try_from(p).ok()) {
                config.profile = profile;
            }
            if let Some(on) = v["magnet"].as_bool() {
                config.magnet = on;
            }
            if let Some(on) = v["hud"].as_bool() {
                config.hud = on;
            }
            if let Some(on) = v["pause_media"].as_bool() {
                config.pause_media = on;
            }
            if let Some(on) = v["claude_haptics"].as_bool() {
                config.claude_haptics = on;
            }
            if let Some(on) = v["claude_dictation"].as_bool() {
                config.claude_dictation = on;
            }
            if let Some(language) = v["dictation_language"].as_str() {
                config.dictation_language = language.to_string();
            }
            if let Some(words) = v["dictation_words"].as_str() {
                config.dictation_words = words.to_string();
            }
            if let Some(on) = v["voice_orders"].as_bool() {
                config.voice_orders = on;
            }
            if let Some(on) = v["assistant"].as_bool() {
                config.assistant = on;
            }
            if let Some(when) = v["speech"].as_str().and_then(crate::speech::When::from_id) {
                config.speech.when = when;
            }
            if let Some(voice) = v["speech_voice"].as_str() {
                config.speech.voice = voice.to_string();
            }
            let speed = v["speech_speed"].as_u64();
            if let Some(speed) = speed.and_then(|s| u32::try_from(s).ok()) {
                config.speech.speed = speed.clamp(80, 400);
            }
            if let Some(dock) = v["dock"].as_str().and_then(Dock::from_id) {
                config.dock = dock;
            }
            if let Some(keys) = v["shortcut"].as_str().and_then(Shortcut::from_id) {
                config.shortcut = keys;
            }
            if let Some(on) = v["tv"].as_bool() {
                config.tv = on;
            }
            if let Some(speed) = v["mouse_speed"].as_f64() {
                config.mouse_speed = speed as f32;
            }
            if let Some(speed) = v["scroll_speed"].as_f64() {
                config.scroll_speed = speed as f32;
            }
        }
        config
    }

    /// Remembers the settings for the next launch; failures are ignored (defaults next time).
    pub fn save(&self) {
        let Some(path) = Self::path() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let value = serde_json::json!({
            "enabled": self.enabled,
            "profile": self.profile,
            "tv": self.tv,
            "voice_orders": self.voice_orders,
            "assistant": self.assistant,
            "speech": self.speech.when.id(),
            "speech_voice": self.speech.voice,
            "speech_speed": self.speech.speed,
            "dock": self.dock.id(),
            "shortcut": self.shortcut.id(),
            "mouse_speed": self.mouse_speed,
            "magnet": self.magnet,
            "scroll_speed": self.scroll_speed,
            "hud": self.hud,
            "pause_media": self.pause_media,
            "claude_haptics": self.claude_haptics,
            "claude_dictation": self.claude_dictation,
            "dictation_language": self.dictation_language,
            "dictation_words": self.dictation_words,
        });
        let _ = std::fs::write(path, value.to_string());
    }
}

#[derive(Clone, Default)]
pub struct Status {
    pub last: Option<(String, Instant)>,
    pub error: Option<String>,
    pub layer: bool,
    /// Since when LT is held, to say what it does.
    pub layer_since: Option<Instant>,
    /// The part of the screen being chosen for a screenshot, outside the panel.
    pub capture: Option<crate::panel::Selection>,
    /// What Claude hears while you dictate in any app.
    pub dictation: Option<crate::talk::View>,
    /// The button that started it, which also ends it.
    pub dictation_button: &'static str,
    /// It is an order for the Mac, not a text.
    pub ordering: bool,
    /// Claude voice is listening (Space is being held by the pad).
    pub voice: bool,
    /// Voice just started or stopped; the UI confirms it with a rumble.
    pub voice_changed: Option<bool>,
    /// What you sent holding the button will be answered out loud; the pad says that it knows.
    pub will_say: bool,
    /// The toggle combo changed `enabled`; the UI shows a toast.
    pub toggled: Option<bool>,
    /// The game in front, if there is one: the pad is left to it and does nothing else.
    pub game: Option<String>,
    /// The LB switcher panel, while it is open.
    pub picker: Option<crate::switcher::Picker>,
    /// Jump mode is on.
    pub jump: bool,
    /// Claude Code just finished or needs an answer; the app vibrates the pad for it.
    pub claude: Option<crate::claude_hooks::Event>,
    /// Claude sessions that finished or need you and have not been answered yet; the switcher
    /// marks their app.
    pub waiting: Vec<crate::claude_hooks::Waiting>,
    /// The last button pressed and what it did, for the on-screen label (button, action, when).
    pub hud: Option<(&'static str, String, Instant)>,
    /// Every Claude Code session open, and the panel that answers them while it is open.
    pub board: crate::sessions::Board,
    pub panel: Option<crate::panel::Screen>,
    /// The panel put aside with a menu open, since when, and whether it waits for the browser.
    pub aside: Option<(crate::panel::Screen, Instant, bool)>,
    /// The board holds samples (`--panel`): do not mix in the real sessions.
    pub sample_board: bool,
    /// A session just started waiting for you: what the on-screen notice says.
    pub notice: Option<(&'static str, String, Instant)>,
    /// A session's terminal is in front to answer it by voice.
    speak: Option<Speak>,
    /// The element the cursor last jumped to (drawn as a frame until the cursor leaves it).
    pub jump_target: Option<crate::jump::Target>,
}

/// Answering a session by voice from the panel.
#[derive(Clone, Copy)]
struct Speak {
    /// When its terminal is ready to listen.
    at: Instant,
    /// The app to come back to once the answer is sent.
    back: Option<i32>,
}

/// The button map shared with the engine; the app swaps in a new one after every edit.
pub type SharedProfiles = Arc<Mutex<Arc<Vec<Profile>>>>;

pub struct Controller {
    pub config: Arc<Mutex<Config>>,
    pub status: Arc<Mutex<Status>>,
    pub profiles: SharedProfiles,
    /// When `profiles.json` was last read or written, and when to look at it again.
    profiles_seen: Mutex<(Option<std::time::SystemTime>, Instant)>,
}

impl Controller {
    /// `--still`, for looking at the interface while the Mac is in use: this PadLab leaves the pad,
    /// the keyboard and Claude to the one that is already running, and never comes to the front.
    pub fn still() -> bool {
        std::env::args().any(|a| a == "--still")
    }

    pub fn start() -> Self {
        let config = Config::load();
        crate::tv::set_on(config.tv);
        let config = Arc::new(Mutex::new(config));
        let status = Arc::new(Mutex::new(Status::default()));
        let profiles: SharedProfiles = Arc::new(Mutex::new(Arc::new(crate::keymap::load())));
        let (c, s, p) = (
            Arc::clone(&config),
            Arc::clone(&status),
            Arc::clone(&profiles),
        );
        if !Self::still() {
            thread::Builder::new()
                .name("controller".into())
                .spawn(move || run(&c, &s, &p))
                .ok();
            crate::activity::start();
            watch_claude(&status);
        }
        // Reading the installed apps (and their icons) takes a moment: do it before LB needs them.
        thread::spawn(|| drop(crate::switcher::installed()));
        Self {
            config,
            status,
            profiles,
            profiles_seen: Mutex::new((profiles_mtime(), Instant::now())),
        }
    }

    /// Picks up edits made to `profiles.json` by hand (checked at most once a second).
    pub fn reload_if_changed(&self) {
        let Ok(mut seen) = self.profiles_seen.lock() else {
            return;
        };
        if seen.1.elapsed() < Duration::from_secs(1) {
            return;
        }
        seen.1 = Instant::now();
        let mtime = profiles_mtime();
        if mtime == seen.0 {
            return;
        }
        seen.0 = mtime;
        let text = crate::keymap::file().and_then(|p| std::fs::read_to_string(p).ok());
        if let Some(profiles) = text.as_deref().and_then(crate::keymap::parse)
            && let Ok(mut shared) = self.profiles.lock()
        {
            *shared = Arc::new(profiles);
        }
    }

    /// The current map (cheap: shares the list).
    pub fn profiles(&self) -> Arc<Vec<Profile>> {
        self.profiles
            .lock()
            .map(|p| Arc::clone(&p))
            .unwrap_or_default()
    }

    /// Replaces the map, saves it and hands it to the engine.
    pub fn set_profiles(&self, profiles: Vec<Profile>) {
        crate::keymap::save(&profiles);
        if let Ok(mut seen) = self.profiles_seen.lock() {
            seen.0 = profiles_mtime();
        }
        if let Ok(mut shared) = self.profiles.lock() {
            *shared = Arc::new(profiles);
        }
    }

    /// Turns jump mode on without the pad (`--jump`, to look at it) and jumps left, then down.
    pub fn preview_jump(&self) {
        report(&self.status, |s| s.jump = true);
        let status = Arc::clone(&self.status);
        thread::spawn(move || {
            for dir in [crate::jump::Dir::Left, crate::jump::Dir::Down] {
                thread::sleep(Duration::from_millis(1500));
                let from = crate::jump::cursor();
                let found = crate::jump::next(&crate::jump::targets(), from, dir);
                if let Some(target) = found {
                    let (x, y) = target.center();
                    crate::jump::warp(x, y);
                }
                report(&status, |s| s.jump_target = found);
            }
        });
    }

    /// Opens the Claude panel with sample sessions (`--panel`, to look at it): `--panel=risky`,
    /// `question`, `done`, `many`, `empty`, `chat`, `talk`, `history`, `past`, `new`, `dictate`,
    /// `trust`, `browse`, `terminal`, `commands`, `letters`, `models`, `shots`, `shot` or `zone`
    /// choose what it shows; `menu`, one of Claude's own.
    pub fn preview_panel(&self, flag: &str) {
        let kind = flag.split_once('=').map_or("", |(_, k)| k);
        report(&self.status, |s| {
            s.sample_board = true;
            s.board = crate::sessions::samples(kind);
            let panel = crate::panel::sample(kind, &mut s.board, Instant::now());
            s.panel = Some(panel);
        });
    }

    /// Shows a dictation without the pad (`--dictation`, to look at it).
    pub fn preview_dictation(&self) {
        let view = crate::talk::View {
            phase: crate::talk::Phase::Listening,
            text: t!("controller.preview_dictation").into(),
        };
        report(&self.status, |s| {
            s.dictation = Some(view);
            s.dictation_button = "Y";
        });
    }

    /// Shows the bar of the orders without the pad (`--order=listening|asks|needs|talk|done|failed`),
    /// and with `--keys` as when it is the keyboard's.
    pub fn preview_order(&self, bar: &str) {
        if let Some(kind) = bar.strip_prefix("agent-") {
            crate::brain::sample(kind);
            return;
        }
        crate::orders::sample(Some(bar));
        let keys = std::env::args().any(|a| a == "--keys");
        crate::typing::called(&Shortcut::default());
        crate::typing::holds(keys, false);
        if bar == "listening" {
            let view = crate::talk::View {
                phase: crate::talk::Phase::Listening,
                text: t!("orders.example_many").into(),
            };
            report(&self.status, |s| {
                s.dictation = Some(view);
                s.dictation_button = if keys { "keys" } else { "X" };
                s.ordering = true;
            });
        }
    }

    /// Shows the choice of what to capture, or what LT does, without the pad (`--capture` and
    /// `--layer`, to look at them).
    pub fn preview_capture(&self, capture: bool) {
        let zone = crate::shot::Zone::default();
        let now = Instant::now();
        report(&self.status, |s| {
            s.capture = capture.then(|| crate::panel::Selection::new(zone, now));
            s.layer_since = (!capture).then_some(now);
        });
    }

    /// Shows the action label without the pad (`--hud`, to look at it).
    pub fn preview_hud(&self) {
        let status = Arc::clone(&self.status);
        thread::spawn(move || {
            for (button, action) in [
                ("A", t!("controller.preview_hud_enter")),
                ("Y", t!("controller.claude_voice_listening")),
                ("RB", t!("controller.preview_hud_tab")),
            ] {
                thread::sleep(Duration::from_millis(1500));
                report(&status, |s| {
                    s.hud = Some((button, action.into(), Instant::now()))
                });
            }
        });
    }

    /// Opens the switcher panel without the pad (`--picker`, to look at it), selecting an entry.
    /// It opens after two seconds, so hook events sent right after launch are already in.
    pub fn preview_picker(&self) {
        let status = Arc::clone(&self.status);
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(2));
            open_picker(&status);
            thread::sleep(Duration::from_millis(1500));
            // `--picker-open` shows the apps that are not open, jumped to a letter.
            let letters = std::env::args().any(|a| a == "--picker-letters");
            let closed = letters || std::env::args().any(|a| a == "--picker-open");
            report(&status, |s| {
                if let Some(p) = s.picker.as_mut() {
                    if closed {
                        p.app = p.closed;
                        for _ in 0..4 {
                            p.jump(1);
                        }
                        if letters {
                            p.open_index();
                            p.move_index(12);
                        }
                    } else {
                        p.step(-1);
                        p.enter();
                        p.step(1);
                    }
                }
            });
        });
    }
}

fn profiles_mtime() -> Option<std::time::SystemTime> {
    let path = crate::keymap::file()?;
    std::fs::metadata(path).ok()?.modified().ok()
}

/// Moves the mouse with the right stick. `buttons` pull the cursor, when there are any.
#[cfg(target_os = "macos")]
fn aim(
    _e: &mut Enigo,
    hand: &mut Hand,
    stick: (f32, f32),
    chosen: f32,
    buttons: Option<&crate::pointer::Buttons>,
    dragging: bool,
) {
    let speed = hand.pointer.speed(stick, chosen, hand.dt);
    let targets = buttons
        .filter(|_| speed != (0.0, 0.0) || hand.moving)
        .map(crate::pointer::Buttons::now)
        .unwrap_or_default();
    let goes = hand
        .pointer
        .step(speed, hand.dt, hand.now, crate::jump::cursor, &targets);
    hand.moving = goes.is_some();
    if let Some(to) = goes
        && let Some(at) = place_cursor(to, dragging)
    {
        hand.pointer.stopped_at(at);
    }
}

/// Moves the mouse with the right stick; what does not reach a whole point is kept.
#[cfg(not(target_os = "macos"))]
fn aim(
    e: &mut Enigo,
    hand: &mut Hand,
    stick: (f32, f32),
    chosen: f32,
    _buttons: Option<&crate::pointer::Buttons>,
    _dragging: bool,
) {
    let speed = hand.pointer.speed(stick, chosen, hand.dt);
    hand.carry.0 += speed.0 * hand.dt;
    hand.carry.1 += speed.1 * hand.dt;
    let (x, y) = (hand.carry.0.trunc(), hand.carry.1.trunc());
    if x != 0.0 || y != 0.0 {
        let _ = e.move_mouse(x as i32, y as i32, enigo::Coordinate::Rel);
        hand.carry.0 -= x;
        hand.carry.1 -= y;
    }
}

/// The right stick from one look at the pad to the next.
struct Hand {
    pointer: crate::pointer::Pointer,
    now: Instant,
    dt: f32,
    #[cfg(target_os = "macos")]
    moving: bool,
    #[cfg(not(target_os = "macos"))]
    carry: (f32, f32),
}

/// Puts the cursor somewhere, or at the nearest point on a screen, and says where. It uses one
/// coordinate space for all (Quartz global, top-left origin): enigo converts from AppKit's bottom-left space
/// with the display's height, and after a full-screen game changed the display mode that height and
/// the cursor's space disagreed, which pinned the cursor to the top edge (it only moved sideways).
#[cfg(target_os = "macos")]
fn place_cursor(to: (f64, f64), dragging: bool) -> Option<(f64, f64)> {
    {
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct CGPoint {
            x: f64,
            y: f64,
        }
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct CGSize {
            width: f64,
            height: f64,
        }
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct CGRect {
            origin: CGPoint,
            size: CGSize,
        }
        type CGEventRef = *mut std::ffi::c_void;
        #[link(name = "ApplicationServices", kind = "framework")]
        unsafe extern "C" {
            fn CGEventCreate(source: *const std::ffi::c_void) -> CGEventRef;
            fn CGEventGetLocation(event: CGEventRef) -> CGPoint;
            fn CGEventCreateMouseEvent(
                source: *const std::ffi::c_void,
                kind: u32,
                position: CGPoint,
                button: u32,
            ) -> CGEventRef;
            fn CGEventSetIntegerValueField(event: CGEventRef, field: u32, value: i64);
            fn CGEventPost(tap: u32, event: CGEventRef);
            fn CGMainDisplayID() -> u32;
            fn CGGetDisplaysWithPoint(
                point: CGPoint,
                max: u32,
                displays: *mut u32,
                count: *mut u32,
            ) -> i32;
            fn CGDisplayBounds(display: u32) -> CGRect;
        }
        #[link(name = "CoreFoundation", kind = "framework")]
        unsafe extern "C" {
            fn CFRelease(cf: *const std::ffi::c_void);
        }
        const MOUSE_MOVED: u32 = 5;
        const LEFT_DRAGGED: u32 = 6;
        const DELTA_X: u32 = 4;
        const DELTA_Y: u32 = 5;
        const HID_TAP: u32 = 0;
        // SAFETY: plain Quartz calls; every created event is released after use.
        unsafe {
            let probe = CGEventCreate(std::ptr::null());
            if probe.is_null() {
                return None;
            }
            let here = CGEventGetLocation(probe);
            CFRelease(probe);
            let target = CGPoint { x: to.0, y: to.1 };
            // Keep the cursor on a screen: the one under the target, else the one it is on.
            let (mut display, mut count) = (0_u32, 0_u32);
            CGGetDisplaysWithPoint(target, 1, &mut display, &mut count);
            if count == 0 {
                CGGetDisplaysWithPoint(here, 1, &mut display, &mut count);
            }
            if count == 0 {
                display = CGMainDisplayID();
            }
            let b = CGDisplayBounds(display);
            let dest = CGPoint {
                x: target.x.clamp(b.origin.x, b.origin.x + b.size.width - 1.0),
                y: target.y.clamp(b.origin.y, b.origin.y + b.size.height - 1.0),
            };
            let kind = if dragging { LEFT_DRAGGED } else { MOUSE_MOVED };
            let event = CGEventCreateMouseEvent(std::ptr::null(), kind, dest, 0);
            if event.is_null() {
                return None;
            }
            CGEventSetIntegerValueField(event, DELTA_X, (dest.x - here.x).round() as i64);
            CGEventSetIntegerValueField(event, DELTA_Y, (dest.y - here.y).round() as i64);
            CGEventPost(HID_TAP, event);
            CFRelease(event);
            Some((dest.x, dest.y))
        }
    }
}

/// Whether macOS lets this app post keyboard and mouse events (Accessibility).
pub fn accessibility_granted() -> bool {
    #[cfg(target_os = "macos")]
    {
        #[link(name = "ApplicationServices", kind = "framework")]
        unsafe extern "C" {
            fn AXIsProcessTrusted() -> bool;
        }
        // SAFETY: a plain query with no arguments.
        unsafe { AXIsProcessTrusted() }
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

/// Shows macOS' own Accessibility prompt for this app (once; the system remembers the answer).
fn request_accessibility() {
    #[cfg(target_os = "macos")]
    {
        use objc2_foundation::{NSDictionary, NSNumber, NSString};
        #[link(name = "ApplicationServices", kind = "framework")]
        unsafe extern "C" {
            fn AXIsProcessTrustedWithOptions(options: *const std::ffi::c_void) -> bool;
        }
        let key = NSString::from_str("AXTrustedCheckOptionPrompt");
        let yes = NSNumber::new_bool(true);
        let options = NSDictionary::from_slices(&[&*key], &[&*yes]);
        // SAFETY: a valid CFDictionary (toll-free bridged NSDictionary) that outlives the call.
        unsafe { AXIsProcessTrustedWithOptions(objc2::rc::Retained::as_ptr(&options).cast()) };
    }
}

pub fn open_accessibility_settings() {
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
            .spawn();
    }
}

fn primary() -> Key {
    if cfg!(target_os = "macos") {
        Key::Meta
    } else {
        Key::Control
    }
}

fn modifier(m: Mod) -> Key {
    match m {
        Mod::Primary => primary(),
        Mod::Shift => Key::Shift,
        Mod::Ctrl => Key::Control,
        Mod::Alt => Key::Alt,
    }
}

/// How long after writing what you said Enter follows: the app has to paste it first.
const SENDING: Duration = Duration::from_millis(250);
fn chord(enigo: &mut Enigo, key: Key, mods: &[Key]) -> enigo::InputResult<()> {
    for m in mods {
        enigo.key(*m, Direction::Press)?;
    }
    let result = enigo.key(key, Direction::Click);
    for m in mods.iter().rev() {
        enigo.key(*m, Direction::Release)?;
    }
    result
}

fn named(name: &str) -> Result<Key, String> {
    crate::keymap::to_key(name).ok_or_else(|| t!("controller.unknown_key", name = name))
}

fn mouse_button(button: Click) -> MouseButton {
    match button {
        Click::Left => MouseButton::Left,
        Click::Right => MouseButton::Right,
        Click::Middle => MouseButton::Middle,
    }
}

/// Presses keys without the pad, for the tests that do it for real.
#[cfg(all(test, target_os = "macos"))]
pub fn test_keys() -> impl FnMut(&Act) {
    let mut enigo = Enigo::new(&Settings::default()).expect("keys can be pressed");
    move |act| {
        for direction in [Direction::Press, Direction::Release] {
            perform(&mut enigo, act, direction).expect("it is pressed");
        }
    }
}

fn perform(enigo: &mut Enigo, act: &Act, direction: Direction) -> Result<(), String> {
    let result = match act {
        Act::Click { button } => enigo.button(mouse_button(*button), direction),
        _ if direction == Direction::Release => Ok(()),
        Act::Key { key, mods } => {
            let mods: Vec<Key> = mods.iter().map(|m| modifier(*m)).collect();
            chord(enigo, named(key)?, &mods)
        }
        Act::Seq { keys } => {
            for k in keys {
                enigo
                    .key(named(k)?, Direction::Click)
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        }
        Act::Text { text, enter } => {
            let typed = if text.is_empty() {
                Ok(())
            } else {
                enigo.text(text)
            };
            typed.and_then(|()| {
                if *enter {
                    enigo.key(named("return").unwrap_or(Key::Return), Direction::Click)
                } else {
                    Ok(())
                }
            })
        }
        Act::JumpMode | Act::Screenshot => Ok(()),
        Act::AppSwitch => chord(
            enigo,
            Key::Tab,
            &[if cfg!(target_os = "macos") {
                Key::Meta
            } else {
                Key::Alt
            }],
        ),
        Act::WindowCycle => {
            if cfg!(target_os = "macos") {
                chord(enigo, named("`")?, &[Key::Meta])
            } else {
                chord(enigo, Key::Escape, &[Key::Alt])
            }
        }
        Act::Dictation => return dictation(enigo),
        Act::VoiceControl => return voice_control(enigo),
        // Handled by the run loop too.
        Act::Order => Ok(()),
        Act::VoiceToggle => Ok(()), // handled by the run loop, which owns the held state
    };
    result.map_err(|e| e.to_string())
}

/// Turns macOS Voice Control on or off with the Accessibility shortcut (⌥⌘F5), which macOS
/// handles itself in every app once Voice Control is ticked in Accessibility → Shortcut.
fn voice_control(enigo: &mut Enigo) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let _ = enigo;
        crate::dictation_mac::voice_control()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = enigo;
        Ok(())
    }
}

/// macOS starts dictation with its custom shortcut (Control + Option + D); Windows uses Win+H.
fn dictation(enigo: &mut Enigo) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        // macOS ignores a synthetic Fn double tap; the custom Dictation shortcut works everywhere.
        let _ = enigo;
        crate::dictation_mac::toggle()
    }
    #[cfg(target_os = "windows")]
    {
        chord(enigo, named("h")?, &[Key::Meta]).map_err(|e| e.to_string())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = enigo;
        Ok(())
    }
}

/// How long an app may take to read what is pasted before the clipboard is put back.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const PASTING: Duration = Duration::from_millis(1200);

/// Whether this is what pastes in any app.
fn pastes(act: &Act) -> bool {
    matches!(act, Act::Key { key, mods } if key == "v" && mods[..] == [crate::keymap::Mod::Primary])
}

/// Pastes. Terminals only take text, so a picture or files copied go in as their paths.
fn paste(enigo: &mut Enigo, act: &Act) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let front = crate::switcher::frontmost();
        if front.is_some_and(|(_, bundle)| crate::switcher::only_terminal(&bundle))
            && let Some(paths) = crate::clipboard::for_terminal()
        {
            return insert(enigo, &paths);
        }
    }
    perform(enigo, act, Direction::Press)
}

/// Writes a text where the cursor is, in any app, and leaves the clipboard as it was.
fn insert(enigo: &mut Enigo, text: &str) -> Result<(), String> {
    // Apart from what comes next.
    let text = format!("{text} ");
    #[cfg(target_os = "macos")]
    let kept = crate::clipboard::lend(&text);
    #[cfg(target_os = "macos")]
    let lent = kept.is_some();
    #[cfg(not(target_os = "macos"))]
    let lent = crate::clipboard::copy(&text);
    if !lent {
        return Err(t!("controller.not_copied").into());
    }
    let paste = Act::Key {
        key: "v".into(),
        mods: vec![crate::keymap::Mod::Primary],
    };
    // Its text stays in the clipboard if it could not be pasted.
    perform(enigo, &paste, Direction::Press)?;
    #[cfg(target_os = "macos")]
    if let Some(kept) = kept {
        thread::spawn(move || {
            thread::sleep(PASTING);
            crate::clipboard::give_back(&kept, &text);
        });
    }
    Ok(())
}

/// Claude no longer listens for a dictation.
fn dictation_over(status: &Mutex<Status>, pause_media: bool) {
    if pause_media {
        crate::media::voice(false);
    }
    crate::activity::voice(false);
    report(status, |s| {
        s.dictation = None;
        s.voice_changed = Some(false);
    });
}

/// How long the button that sends is held to be answered out loud.
const SAY_HOLD: Duration = Duration::from_millis(500);

/// How long LB must be held to open the switcher instead of sending its tap action.
const PICKER_HOLD: Duration = Duration::from_millis(250);

/// How long a Claude mark lasts when nobody answers it.
const WAITING_FOR: Duration = Duration::from_secs(12 * 3600);

/// How soon a second tap on LB must come to open the Claude panel.
const DOUBLE_LB: Duration = Duration::from_millis(280);

/// How long the panel remembers where to go back to while you speak.
const SPEAKING_FOR: Duration = Duration::from_secs(180);

/// Reads which Claude sessions are open and brings the board (and the marks) up to date.
fn sync_sessions(status: &Mutex<Status>) {
    let listed = crate::sessions::registry();
    report(status, |s| {
        if s.sample_board {
            return;
        }
        let now = crate::sessions::unix_ms();
        let answered = s.board.sync(&listed, crate::claude_hooks::alive, now);
        s.waiting.retain(|w| {
            w.event != crate::claude_hooks::Event::NeedsInput
                || !answered.contains(&w.origin.session)
        });
        if let Some(panel) = s.panel.as_mut() {
            panel.refresh(&s.board, Instant::now());
        }
    });
}

/// How long a new agent has to show up.
const STARTING: Duration = Duration::from_secs(30);

/// Follows a new agent until its conversation shows up: if it asks something first, the panel
/// shows it.
fn see_it_start(status: &Arc<Mutex<Status>>, start: &crate::agents::Start, id: String) {
    let job = crate::sessions::Job {
        id,
        config: start.config.clone(),
        cwd: start.folder.to_string_lossy().into_owned(),
    };
    let mut end = Instant::now() + STARTING;
    let mut asked = false;
    loop {
        thread::sleep(Duration::from_millis(300));
        sync_sessions(status);
        // It showed up, or you left it or the panel.
        let waits = with_panel(status, |p| p.started.as_ref() == Some(&job.id));
        if waits != Some(true) {
            return;
        }
        if with_panel(status, |p| p.menu.is_some()) == Some(true) {
            end = Instant::now() + STARTING;
        } else if !asked && crate::agents::asks_first(&job) {
            let place = crate::talk::Place {
                size: crate::menu::SIZE,
                ..job.place()
            };
            let menu = crate::talk::question(&place, None).ok().flatten();
            asked = menu.is_some();
            with_panel(status, |p| p.ask_first(&job.id, menu));
        }
        if Instant::now() > end {
            report(status, |s| {
                s.error = Some(t!("controller.never_started").into());
                if let Some(panel) = s.panel.as_mut() {
                    panel.forget_started();
                }
            });
            return;
        }
    }
}

/// This account has not used this folder: Claude asks whether to trust it, and you answer in the
/// panel. Returns whether you did.
fn ask_trust(status: &Arc<Mutex<Status>>, start: &crate::agents::Start) -> bool {
    let place = crate::talk::Place {
        command: crate::agents::prompt_in(&start.config, &start.folder),
        size: crate::menu::SIZE,
        write_only: true,
        before: String::new(),
        first: crate::talk::First::Listen,
        back: None,
    };
    let Some(menu) = crate::talk::question(&place, None).ok().flatten() else {
        return false;
    };
    let shown = with_panel(status, |p| p.ask_trust(menu.clone()));
    let end = Instant::now() + ASIDE;
    while shown == Some(true) && Instant::now() < end {
        thread::sleep(Duration::from_millis(100));
        if menu.view().closed {
            return with_panel(status, |p| p.starting) == Some(true);
        }
        if with_panel(status, |p| p.menu.is_some() && p.starting) != Some(true) {
            break;
        }
    }
    false
}

/// Saves what is chosen now: what is asked last may be saved first.
fn save_choices(status: &Mutex<Status>, asked: crate::folders::Choices) {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock();
    let now = with_panel(status, |p| p.choices.clone());
    now.unwrap_or(asked).save();
}

/// Takes a conversation to another account: it is closed, copied there and archived here.
fn move_chat(
    status: &Arc<Mutex<Status>>,
    moving: &crate::panel::Moving,
    space: &crate::spaces::Space,
) {
    let open = status.lock().ok();
    let open = open.and_then(|s| s.board.get(&moving.id).cloned());
    let take = || {
        if let Some(session) = &open {
            crate::agents::close(session)?;
        }
        let file = moving.file.clone();
        let file = file.or_else(|| crate::history::find(&moving.config, &moving.id));
        let file = file.ok_or_else(|| t!("spaces.not_found").to_string())?;
        if let Some(agent) = moving.agent {
            // It may have gone on meanwhile.
            let leaving = crate::brain::leaving(agent)?;
            crate::history::adopt(&file, &leaving.title)
                .map_err(|e| t!("spaces.not_copied", error = e))?;
        }
        if moving.config != space.config {
            crate::spaces::copy(&file, &moving.folder, &space.config)?;
        }
        // It has one owner: otherwise both would go on with it.
        moving.agent.into_iter().for_each(crate::brain::dismiss);
        Ok(())
    };
    let taken: Result<(), String> = take();
    if taken.is_ok() {
        let configs = with_panel(status, |p| p.configs()).unwrap_or_default();
        let past = crate::history::list(&configs);
        let known: Vec<_> = past.iter().map(|p| p.folder.clone()).collect();
        let known: Vec<_> = known.into_iter().filter(|f| f.is_dir()).collect();
        let shown = with_panel(status, |p| {
            p.set_past(past, |f| known.iter().any(|k| k == f));
            p.moved(moving, space);
        });
        if shown.is_none() {
            // The panel was closed meanwhile.
            let mut choices = crate::folders::Choices::load();
            choices.move_to(&moving.id, &moving.config, space);
            choices.save();
        }
    }
    report(status, |s| {
        if let Some(panel) = s.panel.as_mut() {
            panel.sending = false;
        }
        s.error = taken.err();
    });
    sync_sessions(status);
}

/// Opens Claude Code with a new account's folder, where it asks to sign in.
fn sign_in(config: &Path) -> Result<(), String> {
    let error = |e: std::io::Error| t!("spaces.not_made", error = e);
    std::fs::create_dir_all(config.join("projects")).map_err(error)?;
    // So its conversations show up too, as the ones of the other accounts.
    if crate::claude_hooks::status().0 > 0 {
        crate::claude_hooks::install()?;
    }
    let command = crate::agents::command(config, "");
    crate::switcher::open_terminal(command.trim()).map(|_| ())
}

/// How long a menu stays open with the panel aside: enough to sign in somewhere.
const ASIDE: Duration = Duration::from_secs(15 * 60);

/// Puts the panel out of the way with its menu open, and says how to come back.
fn put_aside(s: &mut Status, now: Instant) {
    let Some(panel) = s.panel.take() else { return };
    let browser = panel.menu.as_ref().is_some_and(|m| m.view().asks_browser());
    let text = if browser {
        t!("controller.aside_browser")
    } else {
        t!("controller.aside")
    };
    s.notice = Some(("LB", text.into(), now));
    s.aside = Some((panel, now, browser));
}

/// Follows the menu that was put aside: says when the browser is done, and closes it if nobody
/// comes back.
fn follow_aside(s: &mut Status, now: Instant) {
    let Some((panel, since, browser)) = &mut s.aside else {
        return;
    };
    let view = panel.menu.as_ref().map(crate::menu::Menu::view);
    let asks = view.as_ref().is_some_and(crate::menu::View::asks_browser);
    if std::mem::replace(browser, asks) && !asks {
        s.notice = Some(("LB", t!("controller.aside_done").into(), now));
    }
    if now.duration_since(*since) > ASIDE {
        s.aside = None;
    }
}

fn open_panel(status: &Mutex<Status>, brain: bool, orders: bool) {
    // So Y listens at once.
    thread::spawn(|| {
        let place = crate::dictation::place(&Config::load().dictation_language);
        if let Some(place) = place.filter(|_| !cfg!(test)) {
            crate::talk::keep_ready(&place);
        }
    });
    sync_sessions(status);
    let back = status.lock().is_ok_and(|mut s| {
        let Some((panel, ..)) = s.aside.take() else {
            return false;
        };
        (s.notice, s.error, s.panel) = (None, None, Some(panel));
        true
    });
    if back {
        return;
    }
    let choices = crate::folders::Choices::load();
    let accounts = crate::agents::accounts(&choices.names);
    report(status, |s| {
        s.notice = None;
        s.error = None;
        let now = Instant::now();
        let mut panel = crate::panel::Screen::open(&s.board, accounts, choices, now);
        let owners = panel.accounts.iter().map(|a| a.config.clone());
        let owners = owners.filter_map(|c| Some((c.clone(), crate::spaces::owner(&c)?)));
        panel.owners = owners.collect();
        panel.tv = crate::tv::is_on();
        panel.brain = brain;
        panel.orders = orders;
        // What the bar said is in there.
        crate::orders::close();
        // An agent waits for you, and no conversation does.
        if brain && s.board.waiting() == 0 {
            panel.see_asking();
        }
        s.panel = Some(panel);
    });
}

/// Does what the panel asked for, away from the pad's loop.
fn run_task(status: &Arc<Mutex<Status>>, task: crate::panel::Task) {
    use crate::panel::Task;
    let status = Arc::clone(status);
    let session = |status: &Mutex<Status>, id: &str| {
        let s = status.lock().ok()?;
        s.board.get(id).cloned()
    };
    // Its error stays in the panel until something else is asked.
    report(&status, |s| s.error = None);
    thread::spawn(move || match task {
        Task::History => {
            let configs = with_panel(&status, |p| p.configs());
            let past = crate::history::list(&configs.unwrap_or_default());
            // Looked up without holding the panel: a disk may take its time.
            let mut known: Vec<_> = past.iter().map(|p| p.folder.clone()).collect();
            known.extend(crate::folders::Choices::load().added);
            known.retain(|f| f.is_dir());
            with_panel(&status, |p| {
                p.set_past(past, |f| known.iter().any(|k| k == f))
            });
        }
        Task::Question(id) => {
            let job = session(&status, &id).and_then(|s| s.job);
            let asked = job.map(|j| {
                let place = crate::talk::Place {
                    size: crate::menu::SIZE,
                    ..j.place()
                };
                crate::talk::question(&place, j.shown_size())
            });
            with_panel(&status, |p| {
                if !p.chat.as_ref().is_some_and(|c| c.id == id) {
                    return;
                }
                p.looking = false;
                p.menu = asked.and_then(Result::ok).flatten();
                if p.menu.is_none() {
                    // It was not asking, or could not be read: not at every moment.
                    p.look_at = Some(Instant::now() + crate::panel::LOOK * 5);
                }
            });
            sync_sessions(&status);
        }
        Task::PutAside(file, archived) => {
            if let Err(error) = crate::history::put_aside(&file, archived) {
                let error = t!("controller.not_put_aside", error = error);
                report(&status, |s| s.error = Some(error));
                // As it really is.
                with_panel(&status, crate::panel::Screen::read_past);
            }
        }
        Task::Read => read_chat(&status),
        Task::Browse(path, focus) => {
            let names = crate::folders::inside(&path);
            if let Err(error) = &names {
                let error = t!("controller.folder_closed", error = error);
                report(&status, |s| s.error = Some(error));
            }
            with_panel(&status, |p| {
                p.set_names(&path, names.unwrap_or_default(), &focus);
            });
        }
        Task::Save(choices) => save_choices(&status, choices),
        Task::Move(moving, space) => move_chat(&status, &moving, &space),
        Task::SignIn(config) => {
            if let Err(error) = sign_in(&config) {
                report(&status, |s| s.error = Some(error));
            }
        }
        Task::Start(start, prompt) => {
            let choices = with_panel(&status, |p| p.choices.clone());
            let choices = choices.unwrap_or_else(crate::folders::Choices::load);
            let foreign = start
                .resume
                .as_ref()
                .filter(|id| choices.is_foreign(id, &start.config));
            let mut started = start.run(&prompt, foreign.is_some());
            if started == Err(t!("agents.not_trusted").into()) && ask_trust(&status, &start) {
                started = start.run(&prompt, foreign.is_some());
            }
            // The new one takes its place in the list.
            if let (Some(id), Ok(_)) = (foreign, &started)
                && let Some(file) = crate::history::find(&start.config, id)
            {
                let _ = crate::history::put_aside(&file, true);
            }
            let id = started.as_ref().ok().cloned();
            report(&status, |s| {
                let Some(panel) = s.panel.as_mut() else {
                    return;
                };
                match started {
                    Ok(id) => {
                        panel.started = Some(id);
                        crate::activity::action("claude_agent");
                    }
                    Err(error) => {
                        panel.starting = false;
                        crate::typing::came_back(&crate::panel::Aim::Start(start.clone()).key());
                        s.error = Some(error);
                    }
                }
            });
            sync_sessions(&status);
            if let Some(id) = id {
                see_it_start(&status, &start, id);
            }
        }
        Task::Close(id) => {
            let Some(session) = session(&status, &id) else {
                return;
            };
            if let Err(error) = crate::agents::close(&session) {
                report(&status, |s| s.error = Some(error));
            }
            sync_sessions(&status);
        }
        Task::Interrupt(id) => {
            let job = session(&status, &id).and_then(|s| s.job);
            let Some(job) = job else { return };
            if crate::talk::press(&job.place(), b"\x1b").is_err() {
                let error = t!("controller.not_stopped").to_string();
                report(&status, |s| s.error = Some(error));
            }
            sync_sessions(&status);
        }
        Task::Commands(config, folder) => {
            let configs = with_panel(&status, |p| p.configs());
            let configs: Vec<_> = configs.unwrap_or_default();
            let commands = crate::commands::load(&config, &folder, &configs);
            report(&status, |s| match commands {
                Ok(commands) => {
                    if let Some(panel) = s.panel.as_mut().filter(|p| p.chat.is_some()) {
                        panel.commands = Some(commands);
                    }
                }
                Err(error) => {
                    s.error = Some(error);
                    if let Some(panel) = s.panel.as_mut() {
                        panel.sheet = None;
                    }
                }
            });
        }
        Task::Order(words, assistant) => {
            // It is about the app that was in front.
            let own = i32::try_from(std::process::id()).ok();
            let front = || crate::switcher::frontmost().map(|(pid, _)| pid);
            let since = Instant::now();
            while front() == own && since.elapsed() < Duration::from_secs(2) {
                thread::sleep(Duration::from_millis(50));
            }
            crate::orders::written(words, assistant);
        }
        Task::Type(id, text) => {
            use crate::talk::Typed;
            let job = session(&status, &id).and_then(|s| s.job);
            let typed = job.map(|j| {
                // Its menu is read here, so it is drawn for here.
                let place = crate::talk::Place {
                    size: crate::menu::SIZE,
                    ..j.place()
                };
                crate::talk::type_in(&place, &text, j.shown_size())
            });
            if !matches!(typed, Some(Ok(Typed::Sent | Typed::Menu(_)))) {
                crate::typing::came_back(&id);
            }
            let mut menu = None;
            let note = match typed {
                Some(Ok(Typed::Sent)) => None,
                Some(Ok(Typed::Menu(opened))) => {
                    menu = Some(opened);
                    None
                }
                Some(Ok(Typed::Draft)) => Some(t!("controller.draft_in_terminal")),
                _ => Some(t!("controller.not_typed")),
            };
            with_panel(&status, |p| {
                p.sending = false;
                p.note = note.map(Into::into);
                // Closed at once if you are already elsewhere.
                let here = p.chat.as_ref().is_some_and(|c| c.id == id);
                p.menu = menu.filter(|_| here);
            });
            sync_sessions(&status);
        }
        Task::Back(id, back) => {
            use crate::talk::Went;
            let job = session(&status, &id).and_then(|s| s.job);
            let went = job.map(|j| crate::talk::back(&j.place(), &back));
            let note = match went {
                Some(Ok(Went::Back)) => t!("controller.went_back"),
                Some(Ok(Went::Lost)) => t!("controller.message_lost"),
                Some(Err(e)) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    t!("controller.draft_in_terminal")
                }
                _ => t!("controller.not_back"),
            };
            with_panel(&status, |p| {
                p.sending = false;
                p.note = Some(note.into());
            });
            sync_sessions(&status);
        }
        Task::Written(config, folder) => {
            let before = crate::history::written(&config, &folder);
            with_panel(&status, |p| p.set_written(before));
        }
        Task::Copy(text) => {
            let note = if crate::clipboard::copy(&text) {
                t!("controller.copied")
            } else {
                t!("controller.not_copied")
            };
            with_panel(&status, |p| p.note = Some(note.into()));
        }
        Task::CopyPicture(file) => {
            let note = if crate::clipboard::copy_image(&file) {
                t!("controller.picture_copied")
            } else {
                t!("controller.not_copied")
            };
            with_panel(&status, |p| p.note = Some(note.into()));
        }
        Task::Visit(thing) => {
            leave_for(&status, &thing);
        }
        Task::Agent(file) => {
            let page = crate::history::read(&file);
            let agents = crate::subagents::list(&file);
            let name = agents.into_iter().find(|a| a.file == file).map(|a| a.name);
            with_panel(&status, |p| {
                if let Some(chat) = p.showing_mut() {
                    let name = name.unwrap_or_default();
                    let agent = crate::panel::Chat::of_agent(file, name, page);
                    chat.reader = Some(Box::new(agent));
                }
            });
        }
        Task::Listen(file, config) => {
            if !crate::recap::listen(&file, config) {
                with_panel(&status, |p| {
                    p.note = Some(t!("panel.nothing_to_say").into())
                });
            }
        }
        Task::CopyAnswer(file) => {
            let page = crate::history::read(&file);
            let copied = page.answer().is_some_and(crate::clipboard::copy);
            let note = if copied {
                t!("controller.copied")
            } else {
                t!("controller.not_copied")
            };
            with_panel(&status, |p| p.note = Some(note.into()));
        }
        Task::Look(file) => match crate::page::text_of(&file) {
            Ok(Some((text, whole))) => {
                let page = crate::page::Page::of_file(&file, &text);
                with_panel(&status, |p| {
                    if let Some(chat) = p.showing_mut() {
                        let read = crate::panel::Chat::of_file(file, page);
                        chat.reader = Some(Box::new(read));
                        p.note = (!whole).then(|| t!("controller.file_cut").into());
                    }
                });
            }
            // A folder, or something that is not text.
            Ok(None) => leave_for(&status, &crate::page::Thing::File(file)),
            Err(error) => {
                let error = t!("controller.not_opened", error = error);
                report(&status, |s| s.error = Some(error));
            }
        },
        Task::Paste => {
            let menu = with_panel(&status, |p| p.menu.clone()).flatten();
            if let Some(menu) = menu {
                menu.paste(&crate::clipboard::text());
                return;
            }
            let text = !crate::clipboard::text().trim().is_empty()
                || !crate::clipboard::files().is_empty();
            let shot = if text { None } else { crate::shot::copied() };
            report(&status, |s| {
                let Some(panel) = s.panel.as_mut() else {
                    return;
                };
                if text {
                    panel.paste_text(&mut s.board);
                } else if shot.is_some() {
                    panel.set_shot(shot);
                } else {
                    panel.note = Some(t!("controller.nothing_copied").into());
                }
            });
        }
        Task::Mode(id, wanted) => {
            let job = session(&status, &id).and_then(|s| s.job);
            let now = job.map(|j| crate::talk::set_mode(&j.place(), wanted));
            with_panel(&status, |p| {
                p.sending = false;
                p.note = Some(match now {
                    Some(Ok(mode)) if mode == wanted => {
                        p.set_mode(&id, mode);
                        t!("controller.mode_set", mode = mode.name())
                    }
                    Some(Ok(mode)) => {
                        p.set_mode(&id, mode);
                        t!("controller.mode_not_offered", mode = wanted.name())
                    }
                    _ => t!("controller.not_typed").into(),
                });
            });
        }
        Task::Changes(folder) => {
            with_panel(&status, |p| {
                p.note = Some(t!("controller.reading_changes").into());
            });
            let changes = crate::changes::of(&folder);
            report(&status, |s| {
                let Some(panel) = s.panel.as_mut() else {
                    return;
                };
                panel.note = None;
                match changes {
                    Ok(changes) if changes.files.is_empty() => {
                        panel.note = Some(t!("controller.no_changes").into());
                    }
                    Ok(changes) => {
                        let page = crate::page::Page::of_changes(&changes);
                        if let Some(chat) = &mut panel.chat {
                            let about = crate::panel::About::Changes;
                            chat.reader = Some(Box::new(crate::panel::Chat::about(about, page)));
                        }
                    }
                    Err(error) => s.error = Some(error),
                }
            });
        }
        Task::Run(command, folder) => match crate::console::Run::start(&command, &folder) {
            Ok(run) => {
                crate::console::remember(&run);
                with_panel(&status, |p| p.show_run(&run));
                follow_run(&status, &run);
            }
            Err(error) => {
                let error = t!("controller.not_run", error = error);
                report(&status, |s| s.error = Some(error));
            }
        },
        Task::Fork(id) => {
            use crate::talk::Typed;
            let job = session(&status, &id).and_then(|s| s.job);
            let made = job.and_then(|j| {
                let before = crate::agents::forks(&j.config, &id);
                let typed = crate::talk::type_in(&j.place(), "/fork", j.shown_size());
                if !matches!(typed, Ok(Typed::Sent | Typed::Menu(_))) {
                    return None;
                }
                (0..60).find_map(|_| {
                    thread::sleep(Duration::from_millis(250));
                    let now = crate::agents::forks(&j.config, &id);
                    now.into_iter().find(|f| !before.contains(f))
                })
            });
            sync_sessions(&status);
            with_panel(&status, |p| {
                p.sending = false;
                match made {
                    Some(job) => {
                        p.started = Some(job);
                        p.note = Some(t!("controller.copied_chat").into());
                    }
                    None => p.note = Some(t!("controller.not_copied_chat").into()),
                }
            });
            sync_sessions(&status);
        }
        Task::Pin(config, job, on) => {
            if let Err(error) = crate::status::pin(&config, &job, on) {
                let error = t!("controller.not_pinned", error = error);
                report(&status, |s| s.error = Some(error));
            }
            sync_sessions(&status);
        }
        Task::Checks(pulls) => {
            for pull in pulls {
                if let Some(checks) = pull.look() {
                    with_panel(&status, |p| p.set_checks(pull.url, checks));
                }
            }
        }
        Task::Scheduled => {
            let open = status.lock().map(|s| {
                let of = |s: &crate::sessions::Session| (s.id.clone(), s.title(), s.config.clone());
                s.board.sessions.iter().map(of).collect::<Vec<_>>()
            });
            let find = |(id, title, config): (String, String, PathBuf)| {
                let file = crate::history::find(&config, &id)?;
                Some((id, title, file))
            };
            let open: Vec<_> = open
                .unwrap_or_default()
                .into_iter()
                .filter_map(find)
                .collect();
            let configs = with_panel(&status, |p| p.configs());
            let configs: Vec<PathBuf> = configs.unwrap_or_default();
            let list = crate::schedule::list(&open, &configs, crate::sessions::unix_ms());
            with_panel(&status, |p| p.scheduled = Some(list));
        }
        Task::Tv(command) => crate::tv::run(command),
        Task::Brain(command) => command.run(),
        Task::Search(words) => {
            let configs = with_panel(&status, |p| p.configs());
            let configs: Vec<PathBuf> = configs.unwrap_or_default();
            let found = crate::search::find(&configs, &words);
            with_panel(&status, |p| p.set_found(&words, found));
        }
        Task::Shoot(source) => {
            if source != crate::shot::Source::Window {
                // Time for the panel to leave the screen.
                thread::sleep(Duration::from_millis(350));
            }
            let shot = crate::shot::take(source);
            if let Ok(shot) = &shot {
                crate::clipboard::copy_image(&shot.file);
            }
            report(&status, |s| {
                let (shot, error) = match shot {
                    Ok(shot) => (Some(shot), None),
                    Err(error) => (None, Some(error)),
                };
                if let Some(panel) = s.panel.as_mut() {
                    panel.set_shot(shot);
                }
                s.error = error;
            });
        }
    });
}

/// Shows what a command answers while it runs, and says when it ends if the panel is closed.
fn follow_run(status: &Mutex<Status>, run: &crate::console::Run) {
    use crate::console::End;
    let mut shown = String::new();
    loop {
        thread::sleep(Duration::from_millis(250));
        let end = run.end();
        let text = run.text();
        let seen = with_panel(status, |p| {
            let reader = p.chat.as_mut().and_then(|c| c.reader.as_mut());
            let Some(reader) = reader.filter(|r| r.run() == Some(run)) else {
                return false;
            };
            if text != shown {
                reader.set_page(crate::page::Page::of_run(&run.command, &text));
            }
            true
        });
        shown = text;
        if end == End::Running {
            continue;
        }
        if seen != Some(true) {
            let command = elided(&run.command);
            let text = match end {
                End::Passed => t!("controller.run_passed", command = command),
                End::Failed(_) => t!("controller.run_failed", command = command),
                _ => return,
            };
            report(status, |s| {
                if s.panel.is_none() {
                    s.notice = Some(("LB", text, Instant::now()));
                } else if let Some(panel) = &mut s.panel {
                    panel.note = Some(text);
                }
            });
        }
        return;
    }
}

/// Opens something outside and closes the panel, which would cover it.
fn leave_for(status: &Mutex<Status>, thing: &crate::page::Thing) {
    match visit(thing) {
        Ok(()) => report(status, |s| s.panel = None),
        Err(error) => {
            let error = t!("controller.not_opened", error = error);
            report(status, |s| s.error = Some(error));
        }
    }
}

/// Opens a link in the browser. A file is only shown in its folder: opening it could run it.
fn visit(thing: &crate::page::Thing) -> Result<(), String> {
    use crate::page::Thing;
    use std::process::Command;
    let to: std::ffi::OsString = match thing {
        Thing::Link(to) | Thing::Code(to) => to.into(),
        Thing::File(file) | Thing::Picture(file) | Thing::Agent(file) => file.into(),
        // Read in the panel.
        Thing::Steps(_) => return Ok(()),
    };
    let link = matches!(thing, Thing::Link(_));
    let mut command = if cfg!(target_os = "macos") {
        let mut open = Command::new("/usr/bin/open");
        if !link {
            open.arg("-R");
        }
        open.arg(to);
        open
    } else if cfg!(windows) {
        let mut open = Command::new("explorer");
        open.arg(to);
        open
    } else {
        let mut open = Command::new("xdg-open");
        let folder = Path::new(&to).parent().map(|p| p.as_os_str().to_owned());
        open.arg(folder.filter(|_| !link).unwrap_or(to));
        open
    };
    // Windows' explorer says it failed even when it did not.
    let out = command.output().map_err(|e| e.to_string())?;
    if out.status.success() || cfg!(windows) {
        return Ok(());
    }
    Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
}

/// Takes a screenshot outside the panel and copies it, to paste it in any app.
fn capture(status: &Arc<Mutex<Status>>, source: crate::shot::Source) {
    let status = Arc::clone(status);
    thread::spawn(move || {
        // Time for what is drawn over the screen to leave it.
        thread::sleep(Duration::from_millis(350));
        let copied = crate::shot::take(source).and_then(|shot| {
            crate::clipboard::copy_image(&shot.file)
                .then_some(())
                .ok_or_else(|| t!("controller.not_copied").into())
        });
        report(&status, |s| {
            let (button, text) = match copied {
                Ok(()) => ("LT A", t!("controller.shot_copied").into()),
                Err(error) => ("!", error),
            };
            s.notice = Some((button, text, Instant::now()));
        });
    });
}

fn with_panel<T>(
    status: &Mutex<Status>,
    act: impl FnOnce(&mut crate::panel::Screen) -> T,
) -> Option<T> {
    let mut s = status.lock().ok()?;
    s.panel.as_mut().map(act)
}

/// Reads the conversation on screen again if it grew.
fn read_chat(status: &Mutex<Status>) {
    let chat = with_panel(status, |p| {
        let chat = p.chat.as_ref()?;
        let known = chat.page.is_some();
        Some((
            chat.id.clone(),
            chat.config.clone(),
            chat.file.clone(),
            chat.read,
            known,
        ))
    });
    let Some(Some((id, config, file, read, known))) = chat else {
        return;
    };
    let file = file.or_else(|| crate::history::find(&config, &id));
    let size = file.as_ref().and_then(|f| f.metadata().ok()).map(|m| {
        // Its subagents go on while it says nothing.
        let agents = file.as_deref().map_or(0, crate::subagents::trace);
        m.len() + agents
    });
    if known && size.is_none_or(|n| n == read) {
        return;
    }
    let page = file
        .as_deref()
        .map(crate::history::read)
        .unwrap_or_default();
    with_panel(status, |p| {
        if let Some(chat) = p.chat.as_mut().filter(|c| c.id == id) {
            chat.file = file;
            chat.read = size.unwrap_or_default();
            chat.set_page(page);
        }
    });
}

/// Reads the conversation of the brain's agent on screen again if it grew.
fn read_brain(status: &Mutex<Status>) {
    let open = with_panel(status, |p| {
        let chat = p.agents.chat.as_ref()?;
        Some((p.agents.id?, chat.id.clone(), chat.file.clone(), chat.read))
    });
    let Some((agent, id, known, read)) = open.flatten() else {
        return;
    };
    let Some(file) = known.clone().or_else(|| crate::brain::transcript(agent)) else {
        return;
    };
    let size = file.metadata().map_or(0, |m| m.len()) + crate::subagents::trace(&file);
    if known.is_some() && size == read {
        return;
    }
    let page = crate::history::read(&file);
    with_panel(status, |p| {
        if let Some(chat) = p.agents.chat.as_mut().filter(|c| c.id == id) {
            (chat.file, chat.read) = (Some(file), size);
            chat.set_page(page);
        }
    });
    crate::pace::wake();
}

/// Reads the subagent on screen again if it said more.
fn read_agent(status: &Mutex<Status>) {
    let size = |f: &Path| f.metadata().map_or(0, |m| m.len());
    let open = with_panel(status, |p| {
        let agent = p.showing_mut()?.reader.as_mut()?;
        agent.agent.as_ref()?;
        let file = agent.file.clone()?;
        let now = size(&file);
        (std::mem::replace(&mut agent.read, now) != now).then_some(file)
    });
    let Some(file) = open.flatten() else { return };
    let page = crate::history::read(&file);
    with_panel(status, |p| {
        let agent = p.showing_mut().and_then(|c| c.reader.as_mut());
        if let Some(agent) = agent.filter(|a| a.file.as_ref() == Some(&file)) {
            agent.set_page(page);
        }
    });
}

/// Listens to Claude Code's hooks and keeps the board of sessions up to date.
fn watch_claude(status: &Arc<Mutex<Status>>) {
    let hooks_status = Arc::clone(status);
    let gone_status = Arc::clone(status);
    crate::claude_hooks::listen(
        move |message| {
            let mut s = hooks_status.lock().ok()?;
            crate::pace::wake();
            on_claude(&mut s, message)
        },
        move |request| {
            report(&gone_status, |s| {
                if !s.sample_board {
                    s.board.gone(request);
                }
            });
        },
    );
    let sync_status = Arc::clone(status);
    thread::Builder::new()
        .name("claude-sessions".into())
        .spawn(move || {
            sync_sessions(&sync_status);
            loop {
                thread::sleep(Duration::from_millis(700));
                let watching = sync_status
                    .lock()
                    .is_ok_and(|s| s.panel.is_some() || s.board.waiting() > 0);
                if watching {
                    sync_sessions(&sync_status);
                    read_chat(&sync_status);
                    read_brain(&sync_status);
                    read_agent(&sync_status);
                }
            }
        })
        .ok();
}

/// A session's title short enough for the on-screen notice.
fn elided(title: &str) -> String {
    if title.chars().count() <= 30 {
        return title.to_string();
    }
    let start: String = title.chars().take(29).collect();
    format!("{}…", start.trim_end())
}

/// The computer's keyboard, which the panel takes to write in it and gives back afterwards.
#[derive(Default)]
struct Borrowed {
    on: bool,
    /// The app that was in front last, unless it is PadLab.
    front: Option<i32>,
    seen: Option<Instant>,
    /// Another app took it: there is nothing to give back.
    lost: bool,
}

impl Borrowed {
    /// Call every tick.
    fn follow(&mut self, status: &Mutex<Status>, now: Instant) {
        const LOOK: Duration = Duration::from_millis(300);
        let on = status
            .lock()
            .is_ok_and(|s| s.panel.as_ref().is_some_and(|p| p.keyboard));
        let changed = on != self.on;
        if !on && (changed || self.seen.is_none_or(|at| now.duration_since(at) >= LOOK)) {
            self.seen = Some(now);
            let own = i32::try_from(std::process::id()).ok();
            let front = crate::switcher::frontmost().map(|(pid, _)| pid);
            if !changed {
                // Written from PadLab's own window, there is nowhere to go back to.
                self.front = front.filter(|_| front != own);
            } else if front == own
                && !self.lost
                && let Some(back) = self.front
            {
                thread::spawn(move || crate::switcher::activate(back));
            }
        }
        if changed {
            (self.on, self.lost) = (on, false);
        }
    }

    /// Whether there is something to write in.
    fn takes(&self, status: &Mutex<Status>) -> bool {
        status.lock().is_ok_and(|s| {
            let panel = s.panel.as_ref();
            panel.is_some_and(|p| p.aim(&s.board).is_some())
        })
    }
}

/// What the pad did while the Claude panel is open. Returns how to leave it, if so.
fn panel_input(
    status: &Arc<Mutex<Status>>,
    keys: crate::panel::Keys,
    typed: &[Event],
) -> Option<crate::sessions::Leave> {
    let mut guard = status.lock().ok()?;
    let s = &mut *guard;
    let panel = s.panel.as_mut()?;
    let waiting = s.board.waiting();
    let talking = panel.voice.is_some();
    let mut leave = panel.input(&mut s.board, keys, Instant::now());
    if !talking && panel.voice.is_some() {
        crate::activity::action("claude_voice");
    }
    for event in typed {
        leave = leave.or(panel.typed(*event, &mut s.board));
    }
    let tasks = panel.take_tasks();
    match leave {
        Some(crate::sessions::Leave::Aside) => put_aside(s, Instant::now()),
        Some(_) => s.panel = None,
        None => {}
    }
    if s.board.waiting() < waiting {
        crate::activity::action("claude_answer");
        // What was answered here no longer needs a mark in the switcher.
        let board = &s.board;
        s.waiting.retain(|w| {
            w.event != crate::claude_hooks::Event::NeedsInput
                || board
                    .get(&w.origin.session)
                    .is_none_or(|b| b.state() == crate::sessions::State::Waiting)
        });
    }
    drop(guard);
    for task in tasks {
        run_task(status, task);
    }
    leave
}

/// Shows a session's terminal, opening one for a background session that has none. Returns its
/// app and how long Claude takes there to listen to the keys.
fn show_session(session: &crate::sessions::Session) -> (Result<i32, String>, Duration) {
    let soon = Duration::from_millis(450);
    let mut origin = crate::claude_hooks::origin_of(session.pid);
    if let Some(job) = &session.job {
        let Some(pid) = crate::claude_hooks::showing(&job.arguments()) else {
            return (
                crate::switcher::open_session(job),
                Duration::from_millis(3000),
            );
        };
        origin = crate::claude_hooks::origin_of(pid);
    }
    (
        crate::switcher::go_to_session(&origin, &session.folder),
        soon,
    )
}

/// Shows the session with this process id (`padlab show-session`).
pub fn show_listed(pid: i32) -> Result<i32, String> {
    let mut board = crate::sessions::Board::default();
    let alive = crate::claude_hooks::alive;
    board.sync(
        &crate::sessions::registry(),
        alive,
        crate::sessions::unix_ms(),
    );
    let session = board.sessions.iter().find(|s| s.pid == pid);
    session.map_or_else(
        || Err(t!("switcher.session_without_window").into()),
        |s| show_session(s).0,
    )
}

/// Brings a session's terminal to the front, to look at it or (`speak`) to answer by voice.
fn go_to_session(status: &Arc<Mutex<Status>>, id: &str, speak: bool) {
    let back = crate::switcher::frontmost().map(|(pid, _)| pid);
    let session = status.lock().ok().and_then(|s| s.board.get(id).cloned());
    let Some(session) = session else { return };
    crate::activity::action("switcher");
    let status = Arc::clone(status);
    thread::spawn(move || {
        let (result, ready) = show_session(&session);
        report(&status, |s| match result {
            Ok(pid) => {
                s.waiting.retain(|w| w.origin.session != session.id);
                s.last = Some((t!("controller.switched").into(), Instant::now()));
                s.error = None;
                if speak {
                    let text = t!("controller.speak_to_claude").to_string();
                    s.notice = Some(("Y", text, Instant::now()));
                    s.speak = Some(Speak {
                        // The terminal takes a moment to take the keys (and Claude to close the
                        // dialog that was set aside).
                        at: Instant::now() + ready,
                        back: back.filter(|b| *b != pid),
                    });
                }
            }
            Err(error) => {
                s.notice = Some(("!", error.clone(), Instant::now()));
                s.error = Some(error);
            }
        });
    });
}

fn on_claude(s: &mut Status, message: crate::claude_hooks::Message) -> Option<u64> {
    use crate::claude_hooks::{Event, Waiting};
    if s.sample_board {
        return None;
    }
    let request = s.board.on_message(&message, crate::sessions::unix_ms());
    if let Some(panel) = s.panel.as_mut() {
        panel.refresh(&s.board, Instant::now());
    }
    if let Some(what) = crate::recap::on_message(&message) {
        let id = &message.origin.session;
        let chat = s.panel.as_ref().and_then(|p| p.chat.as_ref());
        let in_sight = chat.is_some_and(|c| c.id == *id);
        let session = s.board.get(id);
        let title = session.filter(|_| !in_sight).map(|s| elided(&s.title()));
        let config = session.map(|s| s.config.clone()).unwrap_or_default();
        crate::recap::tell(what, title.filter(|t| !t.is_empty()), config);
    }
    let (event, origin) = (message.event, message.origin);
    if matches!(
        event,
        Event::Permission | Event::AgentStarted | Event::AgentStopped
    ) {
        // `Notification` follows if nobody answers in a few seconds: that one vibrates.
        return request;
    }
    // One mark per session.
    s.waiting
        .retain(|w| origin.session.is_empty() || w.origin.session != origin.session);
    s.waiting.retain(|w| w.at.elapsed() < WAITING_FOR);
    if event != Event::Resumed {
        if let Some(session) = s.board.get(&origin.session) {
            let session = elided(&session.title());
            // In a game the pad does not vibrate for it, so this also says when it finishes.
            let (button, text) = match (s.game.is_some(), event) {
                (true, Event::NeedsInput) => (
                    "View + Menu",
                    t!("controller.claude_waits_game", session = session),
                ),
                (true, _) => (
                    "Claude",
                    t!("controller.claude_done_game", session = session),
                ),
                (false, Event::NeedsInput) => {
                    ("LB LB", t!("controller.claude_waits", session = session))
                }
                (false, _) => ("", String::new()),
            };
            if !text.is_empty() {
                s.notice = Some((button, text, Instant::now()));
            }
        }
        s.waiting.push(Waiting {
            event,
            origin,
            at: Instant::now(),
        });
        s.claude = Some(event);
    }
    None
}

fn open_picker(status: &Arc<Mutex<Status>>) {
    let front = crate::switcher::frontmost().map(|(pid, _)| pid);
    let (apps, zones) = crate::usage::arrange(crate::switcher::apps(), front);
    let open: std::collections::HashSet<String> = apps.iter().map(|a| a.bundle.clone()).collect();
    let closed: Vec<_> = crate::switcher::installed()
        .into_iter()
        .filter(|a| !open.contains(&a.bundle))
        .collect();
    let (used, rest) = crate::usage::split_closed(closed);
    let mut picker = crate::switcher::Picker::new(apps);
    picker.zones = zones;
    picker.add_closed(used, rest);
    if let Ok(s) = status.lock() {
        for app in &picker.apps {
            // The most urgent mark wins: needing you over having finished.
            let event = s
                .waiting
                .iter()
                .filter(|w| w.origin.in_app(app.pid, &app.path))
                .map(|w| w.event)
                .max_by_key(|e| *e == crate::claude_hooks::Event::NeedsInput);
            if let Some(event) = event {
                picker.claude.insert(app.pid, event);
            }
        }
    }
    let apps: Vec<_> = picker
        .apps
        .iter()
        .filter(|a| !a.is_closed())
        .cloned()
        .collect();
    report(status, |s| s.picker = Some(picker));
    // Everything is read at once (each app on its own thread) so the list can show what each
    // app holds, and entering is instant.
    for app in apps {
        fetch(status, app);
    }
}

/// Loads the selected app's entries if they are not loaded or loading yet.
fn fetch_selected(status: &Arc<Mutex<Status>>) {
    let app = status
        .lock()
        .ok()
        .and_then(|s| s.picker.as_ref()?.selected_app().cloned());
    if let Some(app) = app {
        fetch(status, app);
    }
}

/// Loads an app's entries on a worker thread (AppleScript is slow).
fn fetch(status: &Arc<Mutex<Status>>, app: crate::switcher::AppInfo) {
    if app.is_closed() {
        return; // nothing inside an app that is not open
    }
    let claimed = status.lock().ok().is_some_and(|mut s| {
        s.picker
            .as_mut()
            .is_some_and(|p| !p.entries.contains_key(&app.pid) && p.loading.insert(app.pid))
    });
    if !claimed {
        return;
    }
    let status = Arc::clone(status);
    thread::spawn(move || {
        let list = crate::switcher::entries(&app);
        report(&status, |s| {
            if let Some(p) = s.picker.as_mut() {
                p.set_entries(app.pid, list);
            }
        });
    });
}

/// Closes what X picked in the switcher and updates the list, which stays open to close more.
fn close_item(status: &Arc<Mutex<Status>>, choice: crate::switcher::Choice) {
    crate::activity::action("close");
    let status = Arc::clone(status);
    thread::spawn(move || {
        let mut result = crate::switcher::close(&choice);
        let mut gone_app = None;
        match (&result, &choice) {
            (Ok(()), crate::switcher::Choice::App(pid)) => {
                // Quitting is a request: an app with unsaved work asks first.
                let deadline = Instant::now() + Duration::from_millis(1500);
                while crate::switcher::running(*pid) && Instant::now() < deadline {
                    thread::sleep(Duration::from_millis(100));
                }
                if crate::switcher::running(*pid) {
                    result = Err(t!("controller.app_asks_before_closing").into());
                } else {
                    gone_app = Some(*pid);
                }
            }
            // Let the app update its windows and tabs before reading them again.
            (Ok(()), _) => thread::sleep(Duration::from_millis(500)),
            _ => {}
        }
        report(&status, |s| {
            match &result {
                Ok(()) => {
                    s.last = Some((t!("controller.closed").into(), Instant::now()));
                    s.error = None;
                }
                Err(error) => s.error = Some(error.clone()),
            }
            let Some(p) = s.picker.as_mut() else { return };
            if let Some(pid) = gone_app {
                p.remove_app(pid);
            } else if let (Ok(()), crate::switcher::Choice::Entry(target)) = (&result, &choice) {
                p.entries.remove(&target.pid());
            }
        });
        fetch_selected(&status);
    });
}

fn go_to(status: &Arc<Mutex<Status>>, choice: crate::switcher::Choice) {
    crate::activity::action("switcher");
    let status = Arc::clone(status);
    thread::spawn(move || {
        let result = match &choice {
            crate::switcher::Choice::App(pid) => crate::switcher::activate(*pid),
            crate::switcher::Choice::Entry(target) => crate::switcher::go(target),
            crate::switcher::Choice::Open(path) => crate::switcher::open(path),
        };
        report(&status, |s| match result {
            Ok(()) => {
                s.last = Some((t!("controller.switched").into(), Instant::now()));
                s.error = None;
            }
            Err(error) => s.error = Some(error),
        });
    });
}

/// Deadzone + squared curve: precise near the center, fast at the edge.
fn curve(value: f32, deadzone: f32) -> f32 {
    let magnitude = ((value.abs() - deadzone) / (1.0 - deadzone)).clamp(0.0, 1.0);
    magnitude * magnitude * value.signum()
}

/// How much the left stick scrolls to the right and down. One way at a time, the one it leans to
/// more: a thumb never goes quite straight, and reading down must not shift the page sideways.
fn scrolls(x: f32, y: f32) -> (f32, f32) {
    if x.abs() > y.abs() {
        (curve(x, 0.22), 0.0)
    } else {
        (0.0, -curve(y, 0.22))
    }
}

fn report(status: &Mutex<Status>, update: impl FnOnce(&mut Status)) {
    if let Ok(mut s) = status.lock() {
        update(&mut s);
    }
}

fn run(config: &Mutex<Config>, status: &Arc<Mutex<Status>>, profiles: &SharedProfiles) {
    let mut gilrs = raw_gilrs();
    let first = gilrs
        .gamepads()
        .next()
        .map(|(id, pad)| (id, crate::input::device(&pad)));
    let mut in_hand = first.as_ref().map(|(id, _)| *id);
    if let Some((_, device)) = first {
        crate::pads::connected(device);
    }
    let mut stand_in = crate::standin::StandIn::default();
    let mut analog = crate::standin::Analog::default();
    let (mut face, mut face_of) = (crate::pads::active(), crate::pads::generation());
    let mut enigo: Option<Enigo> = None;
    let mut held: HashSet<Control> = HashSet::new();
    let mut held_since: HashMap<Control, Instant> = HashMap::new();
    let mut next_repeat: HashMap<Control, Instant> = HashMap::new();
    let mut combo_used = false;
    let (mut lt, mut rt);
    let mut rt_down = false; // RT is holding a mouse button
    let mut rt_held = false; // RT is past half
    let mut rt_click: Option<Act> = None; // the click it holds
    let mut right;
    let (mut left_x, mut left_y);
    let mut carry_scroll = (0.0_f32, 0.0_f32);
    let mut hand = Hand {
        pointer: crate::pointer::Pointer::default(),
        now: Instant::now(),
        dt: 0.0,
        #[cfg(target_os = "macos")]
        moving: false,
        #[cfg(not(target_os = "macos"))]
        carry: (0.0, 0.0),
    };
    let buttons = crate::pointer::Buttons::new();
    // The panel was opened with the keyboard: it works with the pad off.
    let mut by_shortcut = false;
    let mut keyboard = Borrowed::default();
    let mut next_watch = Instant::now();
    let mut last = Instant::now();
    let mut asked_permission = false;
    let mut voice_next: Option<Instant> = None; // next Space repeat while voice is on
    // A pressed while dictating: Enter goes after the text is written.
    let (mut sends, mut send_at) = (false, None::<Instant>);
    // Over a game the pad is the game's: only holding View + Menu does something here.
    let mut game = false;
    let mut watch = crate::games::Watch::default();
    let mut hold = crate::games::Hold::default();
    let mut next_front_check = Instant::now();
    let mut next_usage_check = Instant::now();
    // LB: a tap fires its binding on release; holding it opens the switcher.
    let mut lb_down: Option<Instant> = None;
    // A first tap waits a moment for a second one, which opens the Claude panel.
    let mut lb_tap: Option<Instant> = None;
    let mut picker_open = false;
    let mut panel_open = false;
    let mut talk_on = false;
    // Answering a session by voice: the app to come back to, since when, and when to go back.
    let mut speaking: Option<(Option<i32>, Instant)> = None;
    let mut go_back: Option<(i32, Instant)> = None;
    // LT / RT past half while the switcher is open (to jump once per pull).
    let mut picker_lt = false;
    let mut lt_alone = false;
    let mut reach = floating::Reach::open();
    // Buttons of the panel pressed with the mouse, one at a time, and whether A stays down with RT.
    let mut clicks: VecDeque<floating::Button> = VecDeque::new();
    let mut a_clicked = false;
    // The left stick as a d-pad while the switcher is open: the direction it is pushed, since
    // when, and when it repeats next.
    let mut stick_dir: Option<Control> = None;
    let mut stick_next = Instant::now();
    let mut jump_mode = false;
    // The part of the screen being chosen, and whether RT was let go since then.
    let mut capturing: Option<crate::panel::Selection> = None;
    let mut rt_armed = false;
    let mut dictating: Option<crate::dictation::Dictation> = None;
    // The agent whose question is being answered by voice.
    let mut answering: Option<u64> = None;
    // What is being said is an order for the Mac.
    let mut ordering = false;
    let mut voice = crate::measure::Voice::now();
    // The order that is being said was ended holding the button, and which press was already heard.
    let mut aloud = false;
    let mut held_for = None::<Instant>;
    // The shortcut held is X without the pad: what its key does, and what it asked for.
    let mut key = crate::typing::Held::default();
    let (mut by_keys, mut key_starts, mut key_ends) = (false, false, false);
    // Which way the conversation over the bar scrolls, and when again.
    let (mut reads, mut read_next) = (0, Instant::now());

    loop {
        thread::sleep(Duration::from_millis(4));
        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f32().min(0.05);
        last = now;
        (hand.now, hand.dt) = (now, dt);
        let cfg = config.lock().map(|c| c.clone()).unwrap_or_default();

        crate::speech::prefer(&cfg.speech);
        crate::typing::called(&cfg.shortcut);

        // Talking to a session from the panel: the same cues as the voice in its terminal.
        let listening = status.lock().is_ok_and(|s| {
            let voice = s.panel.as_ref().and_then(|p| p.voice.as_ref());
            voice.is_some_and(|v| v.talk.view().phase == crate::talk::Phase::Listening)
        });
        crate::speech::ear(listening || dictating.is_some());
        if listening != talk_on {
            talk_on = listening;
            if listening {
                crate::speech::hush();
            }
            if cfg.pause_media {
                crate::media::voice(listening);
            }
            crate::activity::voice(listening);
            report(status, |s| s.voice_changed = Some(listening));
        }

        let mut pressed: Vec<Control> = Vec::new();
        let mut released: Vec<Control> = Vec::new();
        let mut changes: Vec<crate::standin::Change> = Vec::new();
        while let Some(raw) = gilrs.next_event() {
            crate::pace::heard();
            // A d-pad that is an axis gives its buttons.
            let Some(event) = Some(raw).filter_ev(&axis_dpad_to_button, &mut gilrs) else {
                continue;
            };
            if in_hand != Some(event.id) && !matches!(event.event, EventType::Disconnected) {
                // The last one touched is the one in the hand; one only leaning a little is not.
                let touched = matches!(
                    event.event,
                    EventType::ButtonPressed(..) | EventType::Connected
                );
                if in_hand.is_none() || touched {
                    in_hand = Some(event.id);
                    crate::pads::connected(crate::input::device(&gilrs.gamepad(event.id)));
                }
            }
            match event.event {
                EventType::Disconnected if in_hand == Some(event.id) => in_hand = None,
                EventType::ButtonPressed(button, _) => {
                    changes.extend(Control::from_button(button).map(|c| (c, true)));
                }
                EventType::ButtonReleased(button, _) => {
                    changes.extend(Control::from_button(button).map(|c| (c, false)));
                }
                EventType::ButtonChanged(Button::LeftTrigger2, value, _) => analog.lt = value,
                EventType::ButtonChanged(Button::RightTrigger2, value, _) => analog.rt = value,
                EventType::AxisChanged(axis, value, _) => match axis {
                    Axis::RightStickX => analog.right.0 = value,
                    Axis::RightStickY => analog.right.1 = value,
                    Axis::LeftStickY => analog.left.1 = value,
                    Axis::LeftStickX => analog.left.0 = value,
                    Axis::LeftZ => analog.lt = (value + 1.0) / 2.0,
                    Axis::RightZ => analog.rt = (value + 1.0) / 2.0,
                    _ => {}
                },
                _ => {}
            }
        }
        // From here on every pad is the same one.
        let mut given = Vec::new();
        if face_of != crate::pads::generation() {
            face_of = crate::pads::generation();
            face = crate::pads::active();
            given = stand_in.reset();
        }
        let (changed, now_at) = stand_in.step(&face, &changes, analog, now);
        given.extend(changed);
        (lt, rt, right) = (now_at.lt, now_at.rt, now_at.right);
        (left_x, left_y) = now_at.left;
        for (control, down) in given {
            if !down {
                held.remove(&control);
                released.push(control);
            } else if held.insert(control) {
                held_since.insert(control, now);
                pressed.push(control);
            }
        }
        let leans = [right.0, right.1, left_x, left_y]
            .iter()
            .any(|v| v.abs() > 0.2);
        if !held.is_empty() || !released.is_empty() || leans || lt > 0.2 || rt > 0.2 {
            crate::pace::touched();
        }
        // Without sticks the d-pad moves what is captured.
        let steer = if face.sticks() > 0 {
            (left_x, left_y)
        } else {
            let on = |c: Control| f32::from(u8::from(held.contains(&c)));
            (
                on(Control::Right) - on(Control::Left),
                on(Control::Up) - on(Control::Down),
            )
        };

        let mut typed = crate::typing::take();
        // Held, the shortcut talks to the Mac; a tap opens the panel. With it open, it closes at once.
        key_ends &= dictating.is_some();
        let mut key_cancels = false;
        let talks = cfg.voice_orders && cfg!(target_os = "macos") && capturing.is_none();
        let talks = talks && !panel_open && (dictating.is_none() || by_keys);
        let up = typed.contains(&Event::Release);
        let down = talks && typed.contains(&Event::Call);
        if down {
            typed.retain(|e| *e != Event::Call);
        }
        match key.step(down, up, now) {
            Some(Stroke::Tap) => typed.push(Event::Call),
            Some(Stroke::Hold) => {
                (by_keys, key_starts) = (true, true);
                if std::mem::take(&mut picker_open) {
                    report(status, |s| s.picker = None);
                }
            }
            Some(Stroke::End) => (key_starts, key_ends) = (false, true),
            None => {}
        }
        if typed.contains(&Event::Escape) {
            if by_keys && dictating.is_some() {
                key_cancels = true;
            } else if by_keys && crate::orders::asks() {
                crate::orders::answer(false);
            } else if by_keys && crate::orders::soon() {
                crate::orders::stop();
            } else if crate::speech::hush() {
                crate::media::voice(false);
            } else if by_keys && !crate::orders::busy() {
                crate::orders::close();
            }
        }
        typed.retain(|e| !matches!(e, Event::Release | Event::Escape));
        keyboard.follow(status, now);
        let has_keyboard = keyboard.on;
        keyboard.lost |= typed.contains(&Event::Lost);
        // Without the pad nothing else would close it.
        if by_shortcut
            && typed
                .iter()
                .any(|e| matches!(e, Event::Lost | Event::Leave))
        {
            typed.push(Event::Press(Control::Lb));
        }
        if typed.contains(&Event::Call) && dictating.is_none() && capturing.is_none() {
            typed.clear();
            if panel_open && has_keyboard {
                typed.push(Event::Press(Control::Lb));
            } else if panel_open {
                typed.push(Event::Start);
            } else {
                if std::mem::take(&mut picker_open) {
                    report(status, |s| s.picker = None);
                }
                // What X waits for is answered in writing too.
                let order = crate::orders::rests() || crate::orders::busy();
                let order = order || crate::orders::asks() || crate::conversation::is_open();
                (panel_open, by_shortcut) = (true, true);
                picker_lt = lt > 0.5;
                (rt_held, reach) = (rt > 0.5, floating::Reach::open());
                open_panel(status, cfg.assistant, cfg.voice_orders);
                report(status, |s| {
                    if let Some(panel) = s.panel.as_mut() {
                        panel.take_keyboard(&s.board, order);
                    }
                });
            }
        }
        by_shortcut &= panel_open;
        // An order of the keyboard is there until nothing of it is on the screen.
        let stays = crate::orders::asks() || crate::orders::rests();
        let stays = stays || crate::conversation::is_open();
        by_keys &= !panel_open
            && (key_starts
                || stays
                || dictating.is_some()
                || crate::orders::busy()
                || crate::orders::bar().is_some()
                || crate::speech::talking());
        // The apps get Esc back while something is done in them.
        let closes = stays && (!crate::orders::busy() || crate::orders::asks());
        let closes = closes || crate::orders::soon();
        let escape = by_keys && !panel_open && (dictating.is_some() || closes);
        crate::typing::holds(by_keys, escape || crate::speech::talking());
        if !panel_open {
            crate::typing::watch(false);
            crate::typing::hover(false);
        }

        // View + Menu together toggles the mode (their own actions fire on release instead). In a
        // game that would happen by accident: held, they open the Claude panel over it.
        let pair = TOGGLE_PAIR.iter().all(|c| held.contains(c));
        if hold.step(pair && game && !panel_open, now) && cfg.enabled {
            combo_used = true;
            panel_open = true;
            picker_lt = lt > 0.5;
            (rt_held, reach) = (rt > 0.5, floating::Reach::open());
            open_panel(status, cfg.assistant, cfg.voice_orders);
            continue;
        }
        if pair && !game && TOGGLE_PAIR.iter().any(|c| pressed.contains(c)) {
            combo_used = true;
            let enabled = config.lock().map(|mut c| {
                c.enabled = !c.enabled;
                c.save();
                c.enabled
            });
            if let Ok(enabled) = enabled {
                report(status, |s| s.toggled = Some(enabled));
            }
            continue;
        }
        if now >= next_usage_check {
            next_usage_check = now + Duration::from_secs(1);
            if let Some((_, bundle)) = crate::switcher::frontmost() {
                crate::usage::seen_in_front(&bundle);
                crate::activity::front(&bundle);
            }
        }
        if now >= next_front_check {
            next_front_check = now + Duration::from_millis(300);
            report(status, |s| follow_aside(s, now));
            let name = watch.game();
            let in_front = name.is_some();
            report(status, |s| s.game = name);
            if in_front != game {
                game = in_front;
                if !in_front {
                    // A full-screen game may have changed the display mode; a fresh Enigo reads the
                    // screen size again, so the cursor is not left stuck along one edge.
                    enigo = None;
                }
            }
        }
        if !by_keys && ((!cfg.enabled && !by_shortcut) || (game && !panel_open)) {
            if voice_next.take().is_some() {
                if let Some(e) = enigo.as_mut() {
                    let _ = e.key(Key::Space, Direction::Release);
                }
                if cfg.pause_media {
                    crate::media::voice(false);
                }
                crate::activity::voice(false);
                report(status, |s| {
                    s.voice = false;
                    s.voice_changed = Some(false);
                });
            }
            if rt_down {
                if let Some(e) = enigo.as_mut() {
                    let _ = e.button(MouseButton::Left, Direction::Release);
                }
                rt_down = false;
                rt_click = None;
            }
            rt_held = false;
            if capturing.take().is_some() {
                report(status, |s| s.capture = None);
            }
            if dictating.take().is_some() {
                dictation_over(status, cfg.pause_media);
            }
            if crate::orders::asks() {
                crate::orders::clear();
            }
            // Without the pad nothing would close it.
            if crate::orders::rests() || crate::conversation::is_open() {
                crate::orders::close();
            }
            send_at = None;
            combo_used = combo_used && TOGGLE_PAIR.iter().any(|c| held.contains(c));
            if picker_open {
                picker_open = false;
                report(status, |s| s.picker = None);
            }
            if panel_open {
                panel_open = false;
                report(status, |s| s.panel = None);
            }
            lb_down = None;
            lb_tap = None;
            speaking = None;
            go_back = None;
            if jump_mode {
                jump_mode = false;
                report(status, |s| {
                    s.jump = false;
                    s.jump_target = None;
                });
            }
            continue;
        }
        // The pad is off, or of the game: this is only for the keyboard.
        if by_keys && (!cfg.enabled || game) {
            pressed.clear();
            released.clear();
            held.clear();
            (lt, rt, right) = (0.0, 0.0, (0.0, 0.0));
            (left_x, left_y) = (0.0, 0.0);
        }
        if enigo.is_none() {
            // Ask macOS at most once per session; after that wait quietly until it is granted
            // (asking on every retry kept the system dialog coming back).
            if !accessibility_granted() {
                if !asked_permission {
                    asked_permission = true;
                    request_accessibility();
                }
                report(status, |s| {
                    s.error = Some(t!("controller.accessibility_missing").into());
                });
                thread::sleep(Duration::from_secs(1));
                continue;
            }
            match Enigo::new(&Settings {
                open_prompt_to_get_permissions: false,
                ..Settings::default()
            }) {
                Ok(e) => {
                    enigo = Some(e);
                    report(status, |s| s.error = None);
                }
                Err(error) => {
                    report(status, |s| {
                        s.error = Some(t!("controller.keyboard_failed", error = error))
                    });
                    thread::sleep(Duration::from_secs(1));
                    continue;
                }
            }
        }
        let Some(e) = enigo.as_mut() else { continue };
        let moving = leans || lt > 0.2 || rt > 0.2;
        if !pressed.is_empty() || !released.is_empty() || moving {
            crate::activity::hit(crate::activity::Device::Pad);
        }
        let map = profiles.lock().map(|p| Arc::clone(&p)).unwrap_or_default();
        let Some(profile) = map.get(cfg.profile).or_else(|| map.first()) else {
            continue;
        };
        let layer = lt > 0.5;
        report(status, |s| {
            if layer != s.layer {
                s.layer_since = layer.then_some(now);
            }
            s.layer = layer;
        });

        if send_at.is_some_and(|at| now >= at) {
            send_at = None;
            let sent = e.key(Key::Return, Direction::Click);
            if let Err(error) = sent {
                report(status, |s| s.error = Some(error.to_string()));
            }
        }

        // B silences it. What it asks, and what it does, also hear that B.
        if pressed.contains(&Control::B) && dictating.is_none() && crate::speech::hush() {
            crate::media::voice(false);
            if !crate::orders::asks() && !crate::orders::busy() {
                pressed.retain(|c| *c != Control::B);
            }
        }
        // The button that sends something, held: it is answered out loud.
        if crate::speech::by_holding() && !by_keys {
            for control in [Control::A, Control::X] {
                let since = held_since.get(&control).copied();
                let since = since.filter(|s| held.contains(&control) && held_for != Some(*s));
                let Some(since) = since.filter(|s| now.duration_since(*s) >= SAY_HOLD) else {
                    continue;
                };
                let a = control == Control::A;
                let hears = if dictating.is_some() && ordering {
                    // Not the press that began it.
                    let ends = voice.ended.is_some_and(|at| since >= at);
                    aloud |= ends;
                    ends
                } else if dictating.is_some() {
                    let coming = a && sends;
                    if coming {
                        crate::recap::hold_next();
                    }
                    coming
                } else if panel_open {
                    let coming = status.lock().is_ok_and(|s| {
                        let panel = s.panel.as_ref();
                        panel.is_some_and(crate::panel::Screen::sends_what_you_say)
                    });
                    if a && coming {
                        crate::recap::hold_next();
                    }
                    a && (coming || crate::recap::hold(since, false))
                } else {
                    crate::orders::hold(since) || (a && crate::recap::hold(since, true))
                };
                if hears {
                    held_for = Some(since);
                    report(status, |s| s.will_say = true);
                }
            }
        }
        // An order that closes several things waits for a yes.
        if !panel_open && !picker_open && dictating.is_none() && crate::orders::asks() {
            let on = |control: Control| pressed.contains(&control);
            if on(Control::A) || on(Control::B) {
                crate::orders::answer(on(Control::A));
                pressed.retain(|c| !matches!(c, Control::A | Control::B));
            }
        }
        // B stops what an order is doing.
        if !panel_open
            && !picker_open
            && dictating.is_none()
            && pressed.contains(&Control::B)
            && crate::orders::busy()
        {
            crate::orders::stop();
            pressed.retain(|c| *c != Control::B);
        }
        // What waits for you stays until B, and up opens the conversation.
        let talks = !panel_open && !picker_open && !layer && !jump_mode;
        if talks && dictating.is_none() {
            let on = |control: Control| pressed.contains(&control);
            let open = crate::conversation::is_open();
            if on(Control::B) && !crate::orders::busy() && (open || crate::orders::rests()) {
                crate::orders::close();
                pressed.retain(|c| *c != Control::B);
            } else if on(Control::Up)
                && !open
                && crate::orders::bar().is_some()
                && crate::conversation::last().is_some()
            {
                crate::conversation::open();
                (reads, read_next) = (-1, now + Duration::from_millis(380));
            }
        }
        // While it is open, the left stick and the d-pad go through it.
        let reading = talks && crate::conversation::is_open();
        if reading {
            let way = match (held.contains(&Control::Up), held.contains(&Control::Down)) {
                (true, false) => -1,
                (false, true) => 1,
                _ if left_y.abs() > 0.4 => -left_y.signum() as i32,
                _ => 0,
            };
            if way != 0 && (way != reads || now >= read_next) {
                let wait = if way == reads { 80 } else { 300 };
                read_next = now + Duration::from_millis(wait);
                crate::conversation::scroll(way);
            }
            reads = way;
            pressed.retain(|c| !matches!(c, Control::Up | Control::Down));
        }
        // The mouse in your hand: Claude lets go of it.
        let by_hand = right.0.hypot(right.1) > 0.35;
        if by_hand && crate::orders::helps() {
            crate::orders::by_hand();
        }
        // What an agent asks, over everything, has the buttons for a moment.
        if !panel_open
            && !picker_open
            && dictating.is_none()
            && !crate::orders::busy()
            // It is not on the screen while the bar is.
            && crate::orders::bar().is_none()
            && !crate::conversation::is_open()
            && let Some(crate::brain::Card::Ask { id, ask, ready, .. }) = crate::brain::card()
        {
            let on = |control: Control| pressed.contains(&control);
            if !ready {
                if !pressed.is_empty() {
                    crate::brain::touched();
                }
            } else if on(Control::A) {
                crate::brain::answer(id, ask.at);
                pressed.retain(|c| *c != Control::A);
            } else if on(Control::B) {
                crate::brain::refuse(id);
                pressed.retain(|c| *c != Control::B);
            } else if on(Control::Left) || on(Control::Right) {
                crate::brain::step(id, if on(Control::Left) { -1 } else { 1 });
                pressed.retain(|c| !matches!(c, Control::Left | Control::Right));
            }
        }
        let acts = crate::orders::keys();
        for act in &acts {
            let done = perform(e, act, Direction::Press);
            // A click has to be let go.
            let done = done.and_then(|()| perform(e, act, Direction::Release));
            if let Err(error) = done {
                report(status, |s| s.error = Some(error));
            }
        }
        if !acts.is_empty() {
            crate::orders::pressed(acts.len());
        }

        // While Claude writes down what you say, its buttons are taken; the rest works as always.
        if let Some(d) = &mut dictating {
            use crate::dictation::{Outcome, Wish};
            let mut wish = Wish::None;
            if !panel_open && !picker_open {
                let ends = |c: &Control| {
                    let action = profile.action(*c, layer);
                    action.is_some_and(|b| {
                        if ordering {
                            b.act == Act::Order
                        } else {
                            b.act == Act::Dictation
                        }
                    })
                };
                let enters = |c: &Control| {
                    let action = profile.action(*c, layer);
                    *c == Control::A
                        && action.is_some_and(|b| {
                            matches!(&b.act, Act::Key { key, mods } if key == "return" && mods.is_empty())
                        })
                };
                if pressed.contains(&Control::B) {
                    wish = Wish::Cancel;
                } else if pressed.iter().any(ends) {
                    wish = Wish::Finish;
                } else if pressed.iter().any(enters) {
                    // Like A in the panel: it ends and sends.
                    wish = Wish::Finish;
                    sends = true;
                }
                let speaks = |c: &Control| {
                    let action = profile.action(*c, layer);
                    action.is_some_and(|b| {
                        matches!(b.act, Act::VoiceToggle | Act::Dictation | Act::Order)
                    })
                };
                pressed.retain(|c| *c != Control::B && !ends(c) && !speaks(c) && !enters(c));
            }
            if by_keys && key_cancels {
                wish = Wish::Cancel;
            } else if by_keys && key_ends {
                wish = Wish::Finish;
            }
            if wish == Wish::Finish && voice.ended.is_none() {
                voice.ended = Some(now);
            }
            let listened = d.listened();
            let outcome = d.step(wish);
            let view = d.view();
            let starts = d.listened() && !listened;
            report(status, |s| {
                if starts {
                    voice.listened = Some(now);
                    s.voice_changed = Some(true);
                }
                if s.dictation.as_ref() != Some(&view) {
                    s.dictation = Some(view);
                }
            });
            if outcome != Outcome::Going {
                dictating = None;
                let order = std::mem::take(&mut ordering);
                let heard = order && matches!(outcome, Outcome::Write { .. });
                let agent = answering.take();
                if order {
                    crate::orders::said(std::mem::take(&mut aloud) || by_keys);
                }
                if order && !heard {
                    crate::orders::release();
                }
                // The order itself lets the music go on.
                dictation_over(status, cfg.pause_media && !heard);
                let said = match outcome {
                    // Half an order is not done.
                    Outcome::Write { text, cut: true } if order => {
                        if cfg.pause_media {
                            crate::media::voice(false);
                        }
                        crate::orders::fail(&text, t!("orders.cut").into(), Some(voice));
                        None
                    }
                    Outcome::Write { text, .. } if order && agent.is_some() => {
                        if cfg.pause_media {
                            crate::media::voice(false);
                        }
                        crate::brain::reply(agent.unwrap_or_default(), &text);
                        None
                    }
                    Outcome::Write { text, .. } if order => {
                        let lang = crate::dictation::spoken(&cfg.dictation_language);
                        crate::orders::hear(text, cfg.pause_media, cfg.assistant, voice, lang);
                        None
                    }
                    Outcome::Silent if order => {
                        crate::orders::fail("", t!("orders.silent").into(), Some(voice));
                        None
                    }
                    Outcome::Failed if order => {
                        crate::orders::fail("", t!("orders.no_voice").into(), Some(voice));
                        None
                    }
                    Outcome::Write { text, cut } => match insert(e, &text) {
                        // Half a message is not sent.
                        Ok(()) if cut => Some(t!("controller.dictation_cut").into()),
                        Ok(()) => {
                            crate::recap::sent(&text, true, None);
                            send_at = sends.then(|| now + SENDING);
                            None
                        }
                        Err(error) => Some(error),
                    },
                    Outcome::Silent => Some(t!("controller.dictation_silent").into()),
                    Outcome::Failed => {
                        crate::activity::dictation();
                        let started = dictation(e);
                        started
                            .err()
                            .or_else(|| Some(t!("controller.dictation_with_macos").into()))
                    }
                    // It was let go before it could hear.
                    Outcome::Cancelled if order && key_ends => {
                        crate::orders::fail("", t!("orders.not_ready").into(), Some(voice));
                        None
                    }
                    Outcome::Going | Outcome::Cancelled => None,
                };
                if let Some(text) = said {
                    report(status, |s| s.notice = Some((s.dictation_button, text, now)));
                }
            }
        }

        // Choosing what to capture takes the pad until it is done.
        if let Some(selection) = &mut capturing {
            use crate::shot::Source;
            // The pull of RT that opened it does not draw.
            rt_armed |= rt <= 0.5;
            let keys = crate::panel::Keys {
                stick: steer,
                cursor: right,
                drag: rt_armed && rt > 0.5,
                ..crate::panel::Keys::default()
            };
            selection.follow(keys, now);
            let on = |control: Control| pressed.contains(&control);
            let source = if on(Control::A) {
                Some(Source::Zone(selection.zone))
            } else if on(Control::Y) {
                Some(Source::Window)
            } else if on(Control::X) {
                Some(Source::Screen)
            } else {
                None
            };
            if source.is_some() || on(Control::B) || on(Control::Lb) {
                capturing = None;
            }
            report(status, |s| s.capture = capturing);
            if let Some(source) = source {
                capture(status, source);
            }
            rt_held = rt > 0.5;
            continue;
        }

        if panel_open && status.lock().is_ok_and(|s| s.panel.is_none()) {
            panel_open = false;
        }
        if pressed.contains(&Control::Lb) && !layer && !panel_open && !picker_open {
            let second = lb_tap.take().is_some();
            if second && voice_next.is_none() {
                panel_open = true;
                picker_lt = lt > 0.5;
                reach = floating::Reach::open();
                speaking = None;
                open_panel(status, cfg.assistant, cfg.voice_orders);
                pressed.retain(|c| *c != Control::Lb);
            } else {
                lb_down = Some(now);
            }
        }
        if !picker_open
            && !panel_open
            && held.contains(&Control::Lb)
            && lb_down.is_some_and(|since| now.duration_since(since) >= PICKER_HOLD)
        {
            lb_down = None;
            picker_open = true;
            picker_lt = lt > 0.5;
            reach = floating::Reach::open();
            open_picker(status);
        }
        // It closes by itself when it opens something outside.
        if panel_open && status.lock().is_ok_and(|s| s.panel.is_none()) {
            panel_open = false;
            stick_dir = None;
            continue;
        }
        if picker_open || panel_open {
            // Neither uses the right stick, but to choose a part of the screen.
            let zone = with_panel(status, |p| p.zone.is_some()).unwrap_or_default();
            // Over the panel, the left stick and RT are its own; elsewhere, of what is there.
            let mouse = e.location().ok().map(|(x, y)| (x as f32, y as f32));
            let points = mouse.filter(|_| crate::pads::active().sticks() > 1);
            let rt_now = rt > 0.5;
            let pulled = rt_now && !rt_held;
            if pulled && !layer {
                reach.click();
            }
            let over = zone || reach.has(points);
            floating::light(over);
            floating::point(mouse.filter(|_| reach.used() && !zone));
            if !zone {
                let pulls = (cfg.magnet && !over && !rt_down).then_some(&buttons);
                aim(e, &mut hand, right, cfg.mouse_speed, pulls, rt_down);
            }
            // What went down goes up where it is, even if the panel is under the mouse by then.
            if pulled && !over && !layer {
                let bound = profile.action(Control::Rt, false);
                let bound = bound.filter(|b| matches!(b.act, Act::Click { .. }));
                let left = Act::Click {
                    button: Click::Left,
                };
                let click = bound.map_or(left, |b| b.act.clone());
                rt_down = perform(e, &click, Direction::Press).is_ok();
                rt_click = Some(click);
                if let Some(bound) = bound {
                    crate::activity::action(&bound.activity_key());
                }
            } else if !rt_now && let Some(click) = rt_click.take() {
                let _ = perform(e, &click, Direction::Release);
                rt_down = false;
            }
            if rt_now != rt_held {
                buttons.changed();
            }
            rt_held = rt_now;
            // LT and the arrows put the panel at a side of the screen, or in the middle.
            let arrow = |c: Control| i32::from(pressed.contains(&c));
            let side = arrow(Control::Right) - arrow(Control::Left);
            let moves = layer && side != 0 && !zone;
            if moves {
                pressed.retain(|c| !matches!(c, Control::Left | Control::Right));
                if let Ok(mut c) = config.lock() {
                    c.dock = c.dock.step(side);
                    c.save();
                }
                crate::pace::wake();
            }
            // A click on the panel: on one of its buttons, or on what it shows.
            let mut spot = None;
            crate::typing::hover(panel_open && mouse.is_some_and(floating::inside));
            if panel_open && now >= next_watch {
                next_watch = now + Duration::from_millis(60);
                // Over the panel, what is written is for it, as the pad is.
                let writes = over && !has_keyboard && keyboard.takes(status);
                crate::typing::watch(writes);
            }
            let mut by_key = false;
            for event in &typed {
                match event {
                    Event::Press(control) => {
                        pressed.push(*control);
                        by_key = true;
                    }
                    Event::Click(floating::Spot::Button(button)) => {
                        clicks.push_back(*button);
                        if button.twice {
                            clicks.push_back(*button);
                        }
                    }
                    Event::Click(on) => spot = Some(*on),
                    _ => {}
                }
            }
            if pulled && over && !layer && !zone {
                spot = mouse.and_then(floating::under);
                if let Some(floating::Spot::Button(button)) = spot.take_if(|s| s.is_button()) {
                    clicks.push_back(button);
                    if button.twice {
                        clicks.push_back(button);
                    }
                }
            }
            a_clicked &= rt_now;
            let clicked = clicks.pop_front();
            if let Some(button) = clicked {
                pressed.push(button.control);
                a_clicked |= button.control == Control::A && !button.twice;
            }
            a_clicked |= matches!(spot, Some(floating::Spot::Row(_)));
            let by_click = clicked.is_some_and(|b| b.layer);
            // Left stick: one step per push, repeating while held (hysteresis so it doesn't flicker).
            let stick = if over { (left_x, left_y) } else { (0.0, 0.0) };
            if !over {
                let (across, down) = scrolls(left_x, left_y);
                if across != 0.0 || down != 0.0 {
                    buttons.scrolled();
                }
                let by = cfg.scroll_speed * dt;
                scroll(e, &mut carry_scroll, (across * by, down * by));
            }
            let magnitude = stick.0.abs().max(stick.1.abs());
            let pushed = if magnitude < 0.3 {
                None
            } else if magnitude > 0.55 || stick_dir.is_some() {
                Some(if stick.1.abs() >= stick.0.abs() {
                    if stick.1 > 0.0 {
                        Control::Up
                    } else {
                        Control::Down
                    }
                } else if stick.0 > 0.0 {
                    Control::Right
                } else {
                    Control::Left
                })
            } else {
                None
            };
            if pushed != stick_dir {
                stick_dir = pushed;
                if let Some(control) = pushed {
                    pressed.push(control);
                    stick_next = now + Duration::from_millis(380);
                }
            } else if let Some(control) = pushed.filter(|_| now >= stick_next)
                && matches!(control, Control::Up | Control::Down)
            {
                pressed.push(control);
                stick_next = now + Duration::from_millis(110);
            }
            let mut moved = 0;
            for control in &pressed {
                match control {
                    Control::Up => moved -= 1,
                    Control::Down => moved += 1,
                    _ => {}
                }
            }
            for control in [Control::Up, Control::Down] {
                let Some(since) = held_since.get(&control).filter(|_| held.contains(&control))
                else {
                    continue;
                };
                if now.duration_since(*since) >= Duration::from_millis(380)
                    && next_repeat.get(&control).is_none_or(|t| now >= *t)
                {
                    moved += if control == Control::Up { -1 } else { 1 };
                    next_repeat.insert(control, now + Duration::from_millis(90));
                }
            }
            if panel_open {
                let was_lt = std::mem::replace(&mut picker_lt, lt > 0.5);
                let shoots = clicked.is_some_and(|b| b.layer && b.control == Control::Rt);
                let keys = crate::panel::Keys {
                    pressed: &pressed,
                    a_down: held.contains(&Control::A)
                        || a_clicked
                        || (has_keyboard && crate::typing::enter_is_down()),
                    moved,
                    lt: picker_lt && !was_lt,
                    rt: (pulled && clicked.is_none() && (over || layer)) || shoots,
                    click: spot,
                    busy: moves,
                    layer: layer || by_click,
                    stick: if zone { steer } else { stick },
                    cursor: right,
                    drag: rt > 0.5,
                    mouse: mouse.map(floating::points),
                    keyboard: by_key,
                };
                let leave = panel_input(status, keys, &typed);
                if let Some(leave) = leave {
                    panel_open = false;
                    stick_dir = None;
                    match leave {
                        crate::sessions::Leave::Close | crate::sessions::Leave::Aside => {}
                        crate::sessions::Leave::Go(id) => go_to_session(status, &id, false),
                        crate::sessions::Leave::Speak(id) => go_to_session(status, &id, true),
                    }
                }
                continue;
            }
            // The panel stays open once shown: A enters an app (or goes, inside it), B goes back
            // (or closes at the top), Y goes straight to the selected app, LB closes it.
            let row = spot.and_then(|s| match s {
                floating::Spot::Row(row) => Some(row),
                _ => None,
            });
            let a_pressed = pressed.contains(&Control::A) || row.is_some();
            let b_pressed = pressed.contains(&Control::B);
            let x_pressed = pressed.contains(&Control::X);
            // LT, on its own, jumps by zone, and by letter among the apps that are not open.
            let lt_on = lt > 0.5;
            let other = pulled || moves || moved != 0 || pressed.iter().any(|c| *c != Control::Lt);
            if lt_on && !picker_lt {
                lt_alone = true;
            }
            lt_alone &= !other;
            let jump = (picker_lt && !lt_on && lt_alone)
                || clicked.is_some_and(|b| b.control == Control::Lt);
            picker_lt = lt_on;
            let mut to_close: Option<crate::switcher::Choice> = None;
            let mut close = pressed.contains(&Control::Lb);
            let mut chosen: Option<crate::switcher::Choice> = None;
            report(status, |s| {
                let Some(p) = s.picker.as_mut() else { return };
                if let Some(row) = row {
                    p.index = None;
                    if p.in_entries {
                        p.entry = row;
                    } else {
                        (p.app, p.entry) = (row, 0);
                    }
                }
                // The letters take the controls: up and down, A stays there, B goes back.
                if p.index.is_some() {
                    p.move_index(moved);
                    if a_pressed || b_pressed || pressed.contains(&Control::Right) {
                        p.leave_index(b_pressed);
                    }
                    return;
                }
                if b_pressed && p.armed(now) {
                    p.closing = None; // B only cancels the pending close
                    return;
                }
                // X closes the selection, but only on a second press within a few seconds;
                // anything else in between cancels it.
                let other = moved != 0
                    || a_pressed
                    || b_pressed
                    || pressed
                        .iter()
                        .any(|c| matches!(c, Control::Left | Control::Right | Control::Y));
                if other {
                    p.closing = None;
                }
                if x_pressed {
                    if p.armed(now) {
                        to_close = p.closable().map(|(choice, _)| choice);
                        p.closing = None;
                    } else if p.closable().is_some() {
                        p.closing = Some(now);
                    }
                }
                if moved != 0 {
                    p.step(moved);
                }
                if pressed.contains(&Control::Right) {
                    p.enter();
                }
                if pressed.contains(&Control::Left) && !p.open_index() {
                    p.back();
                }
                if b_pressed {
                    if p.in_entries {
                        p.back();
                    } else {
                        close = true;
                    }
                }
                if jump {
                    p.closing = None;
                    p.jump_on();
                }
                if pressed.contains(&Control::Y) {
                    p.in_entries = false;
                    chosen = p.choice();
                } else if a_pressed {
                    let loading = p.selected_app().is_some_and(|a| p.loading.contains(&a.pid));
                    if p.in_entries {
                        chosen = p.choice();
                    } else if !p.enter() && !loading {
                        // Nothing inside (or nothing to list): go to the app itself.
                        chosen = p.choice();
                    }
                }
            });
            if let Some(choice) = to_close {
                close_item(status, choice);
            }
            fetch_selected(status);
            if close || chosen.is_some() {
                picker_open = false;
                stick_dir = None;
                lb_down = None;
                report(status, |s| s.picker = None);
                if let Some(choice) = chosen {
                    go_to(status, choice);
                }
            }
            continue;
        }

        // Answering from the panel: its terminal is in front, so Claude's voice starts by itself.
        let start = status.lock().ok().and_then(|mut s| {
            let due = s.speak.is_some_and(|p| now >= p.at);
            if due { s.speak.take() } else { None }
        });
        if let Some(start) = start {
            speaking = Some((start.back, now));
        }
        let voice_start = (start.is_some() && voice_next.is_none()).then_some(Control::Y);
        if speaking.is_some_and(|(_, since)| now.duration_since(since) > SPEAKING_FOR)
            || pressed.contains(&Control::B)
        {
            speaking = None;
        }
        // Sent with A: back to where you were.
        if voice_next.is_none()
            && pressed.contains(&Control::A)
            && let Some((Some(back), _)) = speaking.take()
        {
            go_back = Some((back, now + Duration::from_millis(500)));
        }
        if let Some((back, _)) = go_back.filter(|(_, at)| now >= *at) {
            go_back = None;
            thread::spawn(move || drop(crate::switcher::activate(back)));
        }

        // Claude voice toggle: starts or stops "holding" Space, then keeps the auto-repeat going.
        let mut ended = false;
        for control in pressed.iter().chain(voice_start.iter()) {
            if voice_start == Some(*control)
                || profile
                    .action(*control, layer)
                    .is_some_and(|b| match b.act {
                        Act::VoiceToggle => true,
                        // Claude already listens in its terminal: the button that talks ends it.
                        Act::Dictation => voice_next.is_some(),
                        _ => false,
                    })
            {
                let on = voice_next.is_none();
                let result = e.key(
                    Key::Space,
                    if on {
                        Direction::Press
                    } else {
                        Direction::Release
                    },
                );
                voice_next = on.then(|| now + Duration::from_millis(160));
                if cfg.pause_media {
                    crate::media::voice(on);
                }
                crate::activity::voice(on);
                if on {
                    crate::activity::action("claude_voice");
                }
                report(status, |s| {
                    s.voice = on;
                    s.voice_changed = Some(on);
                    let label = if on {
                        t!("controller.claude_voice_listening")
                    } else {
                        t!("controller.claude_voice_stopped")
                    };
                    s.last = Some((label.to_string(), now));
                    s.hud = Some((control.token(), label.to_string(), now));
                    s.error = result.err().map(|e| e.to_string());
                });
                ended = !on;
            }
        }
        if ended {
            // That press is used: it does not start a dictation.
            pressed.retain(|c| {
                let action = profile.action(*c, layer);
                !action.is_some_and(|b| b.act == Act::Dictation)
            });
        }
        if let Some(next) = voice_next.filter(|next| now >= *next) {
            let _ = e.key(Key::Space, Direction::Press);
            voice_next =
                Some(next.max(now - Duration::from_millis(30)) + Duration::from_millis(30));
        }

        let shoots = |c: &Control| {
            let action = profile.action(*c, layer);
            action.is_some_and(|b| b.act == Act::Screenshot)
        };
        let pulled = rt > 0.5 && !rt_held && shoots(&Control::Rt);
        // Not while Claude listens: that holds a key down.
        if (pulled || pressed.iter().any(shoots)) && voice_next.is_none() {
            capturing = Some(crate::panel::Selection::new(
                crate::shot::Zone::default(),
                now,
            ));
            rt_armed = false;
            rt_held = rt > 0.5;
            crate::activity::action("screenshot");
            report(status, |s| {
                s.capture = capturing;
                // They would be in the picture.
                s.notice = None;
                s.hud = None;
                s.layer_since = None;
            });
            continue;
        }

        // Jump mode: R3 toggles it; while on, the d-pad jumps, A clicks and B leaves it.
        let toggles_jump = |c: &Control| {
            profile
                .action(*c, layer)
                .is_some_and(|b| b.act == Act::JumpMode)
        };
        if pressed.iter().any(toggles_jump) {
            jump_mode = !jump_mode;
            let label = if jump_mode {
                t!("controller.jump_mode_on")
            } else {
                t!("controller.jump_mode_off")
            };
            report(status, |s| {
                s.jump = jump_mode;
                s.jump_target = None;
                s.last = Some((label.into(), now));
                s.hud = Some(("R3", label.into(), now));
            });
            pressed.retain(|c| !toggles_jump(c));
        }
        if jump_mode && !layer {
            if pressed.contains(&Control::B) {
                jump_mode = false;
                report(status, |s| {
                    s.jump = false;
                    s.jump_target = None;
                    s.last = Some((t!("controller.jump_mode_off").into(), now));
                });
            }
            if pressed.contains(&Control::A) {
                let result = e.button(MouseButton::Left, Direction::Click);
                crate::activity::action("jump_click");
                report(status, |s| {
                    s.jump_target = None;
                    s.last = Some((t!("controller.click").into(), now));
                    s.error = result.err().map(|e| e.to_string());
                });
            }
            let mut dirs: Vec<Control> = pressed
                .iter()
                .copied()
                .filter(|c| {
                    matches!(
                        c,
                        Control::Up | Control::Down | Control::Left | Control::Right
                    )
                })
                .collect();
            for control in [Control::Up, Control::Down, Control::Left, Control::Right] {
                let repeating = held_since
                    .get(&control)
                    .filter(|_| held.contains(&control))
                    .is_some_and(|since| now.duration_since(*since) >= Duration::from_millis(380));
                if repeating && next_repeat.get(&control).is_none_or(|t| now >= *t) {
                    dirs.push(control);
                    next_repeat.insert(control, now + Duration::from_millis(160));
                }
            }
            if let Some(control) = dirs.first() {
                let dir = match control {
                    Control::Up => crate::jump::Dir::Up,
                    Control::Down => crate::jump::Dir::Down,
                    Control::Left => crate::jump::Dir::Left,
                    _ => crate::jump::Dir::Right,
                };
                let from = crate::jump::cursor();
                let found = crate::jump::next(&crate::jump::targets(), from, dir);
                if let Some(target) = found {
                    let (x, y) = target.center();
                    crate::jump::warp(x, y);
                    hand.pointer.forget();
                }
                report(status, |s| {
                    s.jump_target = found;
                    if found.is_none() {
                        s.last = Some((t!("controller.nothing_that_way").into(), now));
                    }
                });
            }
            let consumed = [
                Control::A,
                Control::B,
                Control::Up,
                Control::Down,
                Control::Left,
                Control::Right,
            ];
            pressed.retain(|c| !consumed.contains(c));
            released.retain(|c| !consumed.contains(c));
            held.retain(|c| !consumed.contains(c));
        }

        let keyed = std::mem::take(&mut key_starts);
        // Runs what a control is bound to, or `custom` (an action, its label and the id its
        // use is counted under) instead.
        let mut run =
            |control: Control, direction: Direction, custom: Option<(Act, String, String)>| {
                let Some((act, label, counted_as)) = custom.or_else(|| {
                    profile
                        .action(control, layer)
                        .map(|b| (b.act.clone(), b.display_label(), b.activity_key()))
                }) else {
                    return;
                };
                let claude = act == Act::Dictation
                    && cfg.claude_dictation
                    && direction == Direction::Press
                    // The same button ends the one macOS is taking instead.
                    && !crate::activity::macos_dictates();
                let order = act == Act::Order && direction == Direction::Press;
                if act == Act::Order && !(order && cfg.voice_orders) {
                    return;
                }
                if order && !cfg!(target_os = "macos") {
                    crate::orders::fail("", t!("orders.only_mac").into(), None);
                    return;
                }
                // Claude is already listening, in its terminal.
                if (claude || order) && voice_next.is_some() {
                    return;
                }
                if (claude || order) && dictating.is_none() {
                    crate::speech::hush();
                    dictating = crate::dictation::Dictation::start(&cfg.dictation_language);
                    ordering = order && dictating.is_some();
                    voice = crate::measure::Voice::now();
                    if order {
                        (by_keys, aloud) = (keyed, false);
                        let bar = crate::orders::bar().is_some() || crate::conversation::is_open();
                        answering = match crate::brain::card().filter(|_| !bar) {
                            Some(crate::brain::Card::Ask { id, .. }) => {
                                crate::brain::later(id);
                                Some(id)
                            }
                            _ => None,
                        }
                        .filter(|_| dictating.is_some());
                        crate::orders::listen();
                        let goes_on = crate::orders::helps() || crate::orders::asks();
                        let new = answering.is_none() && !goes_on;
                        if cfg.assistant && dictating.is_some() && new {
                            thread::spawn(crate::assistant::warm);
                        }
                    }
                }
                if order && dictating.is_none() {
                    crate::orders::fail("", t!("orders.no_voice").into(), None);
                    return;
                }
                let claude = (claude || order) && dictating.is_some();
                if claude {
                    sends = false;
                    report(status, |s| {
                        let button = if keyed { "keys" } else { control.token() };
                        (s.dictation_button, s.ordering) = (button, ordering);
                    });
                    if cfg.pause_media {
                        crate::media::voice(true);
                    }
                    crate::activity::voice(true);
                }
                let result = if claude {
                    Ok(())
                } else if pastes(&act) && direction == Direction::Press {
                    paste(e, &act)
                } else {
                    perform(e, &act, direction)
                };
                if result.is_ok() && direction == Direction::Press {
                    crate::activity::action(&counted_as);
                    if act == Act::Dictation && !claude {
                        crate::activity::dictation();
                    }
                }
                report(status, |s| match result {
                    Ok(()) if direction == Direction::Press => {
                        s.last = Some((label.clone(), now));
                        s.hud = (!keyed).then(|| (control.token(), label, now));
                        s.error = None;
                    }
                    Ok(()) => {}
                    Err(error) => s.error = Some(error),
                });
            };

        if keyed {
            let label = t!("switcher_view.order_talk").to_string();
            let order = (Act::Order, label, "voice_order".to_string());
            run(Control::X, Direction::Press, Some(order));
        }

        // A single LB acts once the double-tap window has passed, or before any other button.
        if lb_tap.is_some_and(|at| {
            now.duration_since(at) >= DOUBLE_LB || pressed.iter().any(|c| *c != Control::Lb)
        }) {
            lb_tap = None;
            run(Control::Lb, Direction::Press, None);
        }
        for control in &pressed {
            let voice = profile
                .action(*control, layer)
                .is_some_and(|b| b.act == Act::VoiceToggle);
            if voice
                || *control == Control::Lt
                || *control == Control::Rt
                || TOGGLE_PAIR.contains(control)
                || (*control == Control::Lb && lb_down.is_some())
            {
                continue;
            }
            run(*control, Direction::Press, None);
        }
        for control in &released {
            if *control == Control::Lb && lb_down.take().is_some() {
                lb_tap = Some(now);
            } else if TOGGLE_PAIR.contains(control) {
                if !combo_used {
                    run(*control, Direction::Press, None);
                }
                if !TOGGLE_PAIR.iter().any(|c| held.contains(c)) {
                    combo_used = false;
                }
            } else if profile
                .action(*control, layer)
                .is_some_and(|b| matches!(b.act, Act::Click { .. }))
            {
                run(*control, Direction::Release, None);
            }
        }
        // Hold-to-repeat on the d-pad, and on what erases.
        let arrows = [Control::Up, Control::Down, Control::Left, Control::Right];
        let erases = |control: &Control| {
            let action = profile.action(*control, layer).map(|b| &b.act);
            matches!(action, Some(Act::Key { key, .. }) if key == "backspace" || key == "delete")
        };
        let others = held.iter().copied().filter(|c| !arrows.contains(c));
        let erasing: Vec<Control> = others.filter(erases).collect();
        for control in arrows.into_iter().chain(erasing) {
            let Some(since) = held_since.get(&control).filter(|_| held.contains(&control)) else {
                continue;
            };
            let read = reading && matches!(control, Control::Up | Control::Down);
            if read || now.duration_since(*since) < Duration::from_millis(380) {
                continue;
            }
            let due = next_repeat.get(&control).is_none_or(|t| now >= *t);
            if due {
                run(control, Direction::Press, None);
                let wait = if arrows.contains(&control) { 65 } else { 130 };
                next_repeat.insert(control, now + Duration::from_millis(wait));
            }
        }
        // RT is analog: it fires when pressed past half (and a click is held, so it can drag).
        let rt_now = rt > 0.5;
        let rt_was = rt_held;
        if rt_now != rt_held {
            let is_click = profile
                .action(Control::Rt, layer)
                .is_some_and(|b| matches!(b.act, Act::Click { .. }));
            if rt_now {
                let action = profile.action(Control::Rt, layer);
                rt_click = action.filter(|_| is_click).map(|b| b.act.clone());
                run(Control::Rt, Direction::Press, None);
            } else if let Some(click) = rt_click.take() {
                // Whatever LT does by now, the button that went down goes up.
                let release = Some((click, String::new(), String::new()));
                run(Control::Rt, Direction::Release, release);
            }
            rt_down = rt_now && is_click;
            rt_held = rt_now;
        }
        // Right stick moves the mouse, left stick scrolls.
        let (across, down) = if reading {
            (0.0, 0.0)
        } else {
            scrolls(left_x, left_y)
        };
        if across != 0.0 || down != 0.0 {
            buttons.scrolled();
        } else if !pressed.is_empty() || rt_held != rt_was {
            buttons.changed();
        }
        // Not while dragging: that chooses text, or puts something in its place.
        let pulls = (cfg.magnet && !rt_down).then_some(&buttons);
        aim(e, &mut hand, right, cfg.mouse_speed, pulls, rt_down);
        let by = cfg.scroll_speed * dt;
        scroll(e, &mut carry_scroll, (across * by, down * by));
    }
}

/// Scrolls what is under the mouse; what does not reach a whole line is kept in `carry`.
fn scroll(e: &mut Enigo, carry: &mut (f32, f32), by: (f32, f32)) {
    for (carry, by, axis) in [
        (&mut carry.0, by.0, ScrollAxis::Horizontal),
        (&mut carry.1, by.1, ScrollAxis::Vertical),
    ] {
        *carry += by;
        let lines = carry.trunc() as i32;
        if lines != 0 {
            let _ = e.scroll(lines, axis);
            *carry -= lines as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_a_game_the_notice_says_how_to_answer_there() {
        use crate::claude_hooks::Event;
        let mut s = Status {
            board: crate::sessions::samples("many"),
            ..Status::default()
        };
        let id = s.board.sessions[0].id.clone();
        let mut hears = |event, game: Option<&str>| {
            s.game = game.map(Into::into);
            s.notice = None;
            let mut message = crate::claude_hooks::Message::new(event);
            message.origin.session.clone_from(&id);
            on_claude(&mut s, message);
            s.notice.as_ref().map(|(button, ..)| *button)
        };
        assert_eq!(hears(Event::NeedsInput, None), Some("LB LB"));
        assert_eq!(hears(Event::Done, None), None);
        assert_eq!(hears(Event::NeedsInput, Some("Hills")), Some("View + Menu"));
        assert_eq!(hears(Event::Done, Some("Hills")), Some("Claude"));
    }

    #[test]
    fn a_menu_put_aside_goes_on_until_you_come_back() {
        let now = Instant::now();
        let mut s = Status {
            sample_board: true,
            ..Status::default()
        };
        s.board = crate::sessions::samples("menu");
        let mut panel = crate::panel::sample("menu", &mut s.board, now);
        let login = "Browser didn't open? Use the URL below\nhttps://claude.ai/oauth";
        let (menu, keys) = crate::menu::Menu::sample(login);
        panel.menu = Some(menu);
        s.panel = Some(panel);
        put_aside(&mut s, now);
        assert!(s.panel.is_none() && s.notice.is_some());
        follow_aside(&mut s, now + Duration::from_secs(60));
        let open = |keys: &std::sync::mpsc::Receiver<_>| {
            keys.try_recv() == Err(std::sync::mpsc::TryRecvError::Empty)
        };
        assert!(open(&keys), "nothing closed it");
        // The browser is done.
        if let Some((panel, ..)) = &mut s.aside {
            panel.menu = Some(crate::menu::Menu::sample("Login successful").0);
        }
        s.notice = None;
        follow_aside(&mut s, now + Duration::from_secs(61));
        assert!(s.notice.is_some());
        let status = Mutex::new(s);
        open_panel(&status, false, true);
        let back = with_panel(&status, |p| p.menu.is_some());
        assert_eq!(back, Some(true));
        // And nobody comes back.
        report(&status, |s| {
            put_aside(s, now);
            follow_aside(s, now + ASIDE + Duration::from_secs(1));
            assert!(s.aside.is_none());
        });
    }

    /// Answers a real Claude Code session with the pad's buttons. It needs a session whose hooks
    /// run this build with the same HOME, so `scripts/test-claude-panel.py` starts both.
    #[test]
    #[ignore = "needs Claude Code: run scripts/test-claude-panel.py"]
    fn answers_a_real_claude_session() {
        let status = Arc::new(Mutex::new(Status::default()));
        watch_claude(&status);
        let wait = |what: &str, ready: &dyn Fn(&Status) -> bool| {
            let end = Instant::now() + Duration::from_secs(50);
            while !status.lock().is_ok_and(|s| ready(&s)) {
                assert!(Instant::now() < end, "timed out: {what}");
                thread::sleep(Duration::from_millis(50));
            }
        };
        let asks = |s: &Status| s.board.sessions.iter().any(|x| x.request().is_some());
        let press = |controls: &[Control]| {
            open_panel(&status, false, true);
            // The registry lists every session on this computer: go to the one that asks here.
            report(&status, |s| {
                let mine = s.board.sessions.iter().find(|x| x.request().is_some());
                let id = mine.map(|x| x.id.clone()).unwrap_or_default();
                if let Some(p) = s.panel.as_mut() {
                    p.list.selected = p.list.order.iter().position(|o| *o == id).unwrap_or(0);
                    p.refresh(&s.board, Instant::now());
                }
            });
            thread::sleep(Duration::from_millis(600));
            for control in controls {
                let keys = |pressed, a_down| crate::panel::Keys {
                    pressed,
                    a_down,
                    ..crate::panel::Keys::default()
                };
                let hold = *control == Control::A;
                panel_input(&status, keys(std::slice::from_ref(control), hold), &[]);
                if hold {
                    thread::sleep(crate::sessions::HOLD);
                    panel_input(&status, keys(&[], true), &[]);
                }
            }
        };
        for step in std::env::var("PADLAB_TEST_STEPS")
            .unwrap_or_default()
            .split(',')
        {
            wait(step, &asks);
            match step {
                "approve" => press(&[Control::A]),
                "reject" => press(&[Control::X]),
                "second_option" => press(&[Control::Right, Control::A]),
                // The script answers in the terminal: the request must leave by itself.
                "terminal" => {
                    println!("ANSWER IN TERMINAL");
                    wait("the request to leave", &|s| !asks(s));
                }
                other => panic!("unknown step {other}"),
            }
            assert!(status.lock().is_ok_and(|s| !asks(&s)), "{step}");
            println!("STEP DONE {step}");
        }
        wait("the turn to finish", &|s| {
            s.board
                .sessions
                .iter()
                .any(|x| x.state() == crate::sessions::State::Done && !x.message.is_empty())
        });
        println!("FINISHED");
    }

    /// Presses what LT + A, Y and X do in the app in front, one per word in `PADLAB_TEST_KEYS`.
    #[test]
    #[ignore = "presses keys in the app in front"]
    fn presses_the_editing_keys() {
        let mut enigo = Enigo::new(&Settings::default()).expect("Accessibility permission");
        let profiles = crate::keymap::default_profiles();
        for name in std::env::var("PADLAB_TEST_KEYS")
            .unwrap_or_default()
            .split_whitespace()
        {
            let of = |b: &&crate::keymap::Binding| b.label_id.as_deref() == Some(name);
            let binding = profiles[0].layer.iter().find(of).expect("a shipped action");
            let done = if pastes(&binding.act) {
                paste(&mut enigo, &binding.act)
            } else {
                perform(&mut enigo, &binding.act, Direction::Press)
            };
            assert_eq!(done, Ok(()));
            assert_eq!(pastes(&binding.act), name == "paste");
            thread::sleep(Duration::from_millis(150));
        }
    }

    /// Dictates for real, for as long as `PADLAB_TEST_SAY` takes to be spoken aloud (a second of
    /// silence without it), and pastes what Claude wrote down in the app in front when
    /// `PADLAB_TEST_PASTE` is set.
    #[test]
    #[ignore = "needs Claude Code with your account, and the microphone"]
    fn dictates_for_real() {
        use crate::dictation::{Dictation, Outcome, Wish};

        let mut dictation = Dictation::start("es").expect("Claude Code is set up");
        let began = Instant::now();
        let mut wish = Wish::None;
        let mut spoken = false;
        let mut asked = began;
        let outcome = loop {
            let outcome = dictation.step(wish);
            wish = Wish::None;
            if outcome != Outcome::Going {
                break outcome;
            }
            if dictation.listened() && !spoken {
                spoken = true;
                println!("listens after {:?}", began.elapsed());
                if let Ok(words) = std::env::var("PADLAB_TEST_SAY") {
                    let said = std::process::Command::new("/usr/bin/say")
                        .args(["-v", "Paulina", &words])
                        .status();
                    assert!(said.is_ok_and(|s| s.success()));
                } else {
                    thread::sleep(Duration::from_secs(1));
                }
                println!("live: {:?}", dictation.view().text);
                wish = Wish::Finish;
                asked = Instant::now();
            }
            assert!(began.elapsed() < Duration::from_secs(50), "{dictation:?}");
            thread::sleep(Duration::from_millis(8));
        };
        println!("{outcome:?} {:?} after asking", asked.elapsed());
        if std::env::var_os("PADLAB_TEST_PASTE").is_some() {
            let Outcome::Write { text, .. } = outcome else {
                panic!("nothing to paste");
            };
            let mut enigo = Enigo::new(&Settings::default()).expect("Accessibility permission");
            assert_eq!(insert(&mut enigo, &text), Ok(()));
            thread::sleep(PASTING * 2);
        }
    }

    /// Writes `PADLAB_TEST_KEYS` in the app in front the way a dictation is, and checks that the
    /// clipboard is left as it was.
    #[test]
    #[ignore = "writes in the app in front"]
    fn inserts_and_leaves_the_clipboard() {
        let text = std::env::var("PADLAB_TEST_KEYS").unwrap_or_default();
        let mut enigo = Enigo::new(&Settings::default()).expect("Accessibility permission");
        let before = crate::clipboard::text();
        assert_eq!(insert(&mut enigo, &text), Ok(()));
        thread::sleep(PASTING * 2);
        assert_eq!(crate::clipboard::text(), before);
    }

    /// Runs a real agent from the panel: trusts a folder, listens, starts, reads, stops, closes
    /// it, finds it in the history and goes on with it. It uses your own account
    /// (`CLAUDE_CONFIG_DIR`, or `~/.claude`), a temporary folder and the microphone for a second:
    /// `cargo test -- --ignored runs_a_real_agent --nocapture`.
    /// Without hooks no request arrives: the panel has to read the question itself.
    #[test]
    #[ignore = "needs Claude Code with your account"]
    fn answers_a_real_question_without_its_terminal() {
        use crate::panel::Task;

        let config = std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| crate::folders::home().join(".claude"));
        // One this account already trusts.
        let folder = std::env::var("PADLAB_TEST_FOLDER")
            .unwrap_or_else(|_| env!("CARGO_MANIFEST_DIR").into());
        let made = format!("/private/tmp/padlab-made-{}", std::process::id());
        let touch = format!("touch {made}");
        let command = crate::agents::command(
            &config,
            &format!(
                "--bg --model haiku --permission-mode default \
                 --settings '{{\"disableAllHooks\":true}}' \
                 'Run exactly this Bash command and nothing else: {touch}'"
            ),
        );
        let out = crate::agents::shell(&format!("cd '{folder}' && {command}")).output();
        let out = out.unwrap_or_else(|e| panic!("{e}"));
        let out = String::from_utf8_lossy(&out.stdout).into_owned();
        let job = out
            .lines()
            .find_map(|l| l.trim().strip_prefix("backgrounded · "));
        let job: String = job
            .unwrap_or_else(|| panic!("{out}"))
            .chars()
            .take(8)
            .collect();

        let status = Arc::new(Mutex::new(Status::default()));
        let wait = |what: &str, ready: &dyn Fn(&Status) -> bool| {
            let end = Instant::now() + Duration::from_secs(40);
            loop {
                sync_sessions(&status);
                if status.lock().is_ok_and(|s| ready(&s)) {
                    break println!("{what}");
                }
                assert!(Instant::now() < end, "timed out: {what}");
                thread::sleep(Duration::from_millis(200));
            }
        };
        let of = |s: &Status| {
            let ours = |x: &&crate::sessions::Session| x.job.as_ref().is_some_and(|j| j.id == job);
            s.board.sessions.iter().find(ours).cloned()
        };
        wait("waits for an answer", &|s| {
            of(s).is_some_and(|x| x.asks_elsewhere())
        });
        let id = status
            .lock()
            .ok()
            .and_then(|s| of(&s))
            .unwrap_or_default()
            .id;
        let ask = || {
            open_panel(&status, false, true);
            with_panel(&status, |p| {
                let mut chat = crate::panel::Chat::default();
                chat.id.clone_from(&id);
                p.chat = Some(chat);
            });
            run_task(&status, Task::Question(id.clone()));
            wait("shows the question", &|s| {
                let menu = s.panel.as_ref().and_then(|p| p.menu.as_ref());
                let rows = menu.map(|m| m.view().rows).unwrap_or_default();
                let text = |r: &Vec<crate::menu::Piece>| {
                    r.iter().map(|p| format!("{} ", p.text)).collect::<String>()
                };
                let text: String = rows.iter().map(|r| text(r) + "\n").collect();
                text.contains(&touch) && text.contains("Yes") && {
                    println!("{text}");
                    true
                }
            });
        };
        ask();
        // Leaving it says neither yes nor no.
        with_panel(&status, |p| p.menu = None);
        thread::sleep(Duration::from_secs(3));
        wait("still waits", &|s| {
            of(s).is_some_and(|x| x.asks_elsewhere())
        });
        assert!(!std::path::Path::new(&made).exists());
        ask();
        with_panel(&status, |p| p.menu.as_ref().map(|m| m.press(b"\r")));
        wait("does it", &|_| std::path::Path::new(&made).exists());
        wait("the question closes", &|s| {
            let menu = s.panel.as_ref().and_then(|p| p.menu.as_ref());
            menu.is_none_or(|m| m.view().closed)
        });
        let remove = crate::agents::command(&config, &format!("rm {job}"));
        let _ = crate::agents::shell(&remove).output();
        let _ = std::fs::remove_file(&made);
    }

    /// Goes back to messages of a real session, corrects one, undoes files, sums up and takes back
    /// what waits: `PADLAB_TEST_FOLDER` is an empty folder this account trusts.
    #[test]
    #[ignore = "needs Claude Code with your account, and an empty folder in PADLAB_TEST_FOLDER"]
    fn goes_back_to_real_messages() {
        use crate::talk::{Back, First, Phase, Place, Talk, Way, Went};

        let config = std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| crate::folders::home().join(".claude"));
        let folder = std::env::var("PADLAB_TEST_FOLDER").unwrap_or_default();
        let made = std::path::Path::new(&folder).join("made.txt");
        let settings = r#"{"disableAllHooks":true,"worktree":{"bgIsolation":"none"}}"#;
        let command = crate::agents::command(
            &config,
            &format!(
                "--bg --model haiku --tools Write,Bash --strict-mcp-config \
                 --permission-mode acceptEdits --settings '{settings}' \
                 'Say only: one'"
            ),
        );
        let out = crate::agents::shell(&format!("cd '{folder}' && {command}")).output();
        let out = out.unwrap_or_else(|e| panic!("{e}"));
        let out = String::from_utf8_lossy(&out.stdout).into_owned();
        let id = out.split("backgrounded · ").nth(1);
        let id: String = id
            .unwrap_or_else(|| panic!("{out}"))
            .chars()
            .take(8)
            .collect();
        let job = crate::sessions::Job {
            id: id.clone(),
            config: config.clone(),
            cwd: folder.clone(),
        };
        let began = Instant::now();
        let page = || {
            let listed = crate::sessions::registry();
            let found = listed
                .iter()
                .find(|l| l.job.as_ref().is_some_and(|j| j.id == id));
            let file = found.and_then(|l| crate::history::find(&config, &l.id));
            file.map(|f| crate::history::read(&f)).unwrap_or_default()
        };
        let texts = || -> Vec<String> { page().sent.iter().map(|s| s.text.clone()).collect() };
        let wait = |what: &str, ready: &dyn Fn() -> bool| {
            let end = Instant::now() + Duration::from_secs(60);
            while !ready() {
                assert!(Instant::now() < end, "timed out: {what}: {:#?}", page());
                thread::sleep(Duration::from_millis(200));
            }
            println!("{:>5.1} s  {what}", began.elapsed().as_secs_f32());
        };
        let answered = |word: &str| page().answer().is_some_and(|a| a.contains(word));
        let say = |first: First, back: Option<Back>| {
            let talk = Talk::start(Place {
                first,
                back,
                ..job.place()
            });
            wait("the text is there", &|| {
                let view = talk.view();
                assert!(
                    !matches!(view.phase, Phase::Failed | Phase::Lost | Phase::Taken),
                    "{view:?}"
                );
                view.phase == Phase::Ready && !view.text.is_empty()
            });
            thread::sleep(Duration::from_secs(1));
            talk.send();
            wait("it is sent", &|| {
                let view = talk.view();
                assert!(
                    !matches!(view.phase, Phase::Failed | Phase::Lost),
                    "{view:?}"
                );
                view.phase == Phase::Sent
            });
        };
        let to = |text: &str, way: Way| {
            let sent = page().sent;
            let at = sent.iter().rposition(|s| s.text == text);
            let at = at.unwrap_or_else(|| panic!("{text}: {sent:?}"));
            Back {
                text: text.into(),
                at: sent[at].at,
                later: sent[at + 1..].iter().map(|s| s.text.clone()).collect(),
                way,
            }
        };
        wait("answers", &|| answered("one"));
        let write = "Use the Write tool to make made.txt with the word hi.\n\nThen say only: two";
        say(First::Text(write.into()), None);
        wait("makes a file", &|| answered("two") && made.exists());
        say(First::Text("Say only: three".into()), None);
        wait("goes on", &|| answered("three"));
        assert!(
            page().sent[1].edits && !page().sent[2].edits,
            "{:?}",
            page().sent
        );

        assert_eq!(
            crate::talk::back(&job.place(), &to(write, Way::Code)).ok(),
            Some(Went::Back)
        );
        wait("undoes the file", &|| !made.exists());
        assert_eq!(texts().len(), 3, "the conversation stays");

        let mut other = to("Say only: three", Way::Talk);
        other.text = "Something else".into();
        assert_eq!(
            crate::talk::back(&job.place(), &other).ok(),
            Some(Went::Lost)
        );

        say(First::Text("Say only: four".into()), None);
        wait("still works", &|| answered("four"));
        let back = to(write, Way::Talk);
        say(First::Text(write.into()), Some(back));
        wait("does it again", &|| answered("two") && made.exists());
        assert_eq!(texts(), ["Say only: one", write], "what came after went");

        say(
            First::Text("Run the Bash command: sleep 9; then say only: five".into()),
            None,
        );
        thread::sleep(Duration::from_secs(2));
        say(First::Text("Say only: six".into()), None);
        wait("waits", &|| page().sent.last().is_some_and(|s| s.waits));
        let talk = Talk::start(Place {
            first: First::Queue,
            ..job.place()
        });
        wait("takes it back", &|| talk.view().text == "Say only: six");
        drop(talk);
        wait("answers without it", &|| answered("five"));
        assert!(!texts().contains(&"Say only: six".to_string()));

        let rests = || {
            let listed = crate::sessions::registry();
            let ours = |l: &&crate::sessions::Listed| l.job.as_ref().is_some_and(|j| j.id == id);
            listed
                .iter()
                .find(ours)
                .is_some_and(|l| l.state != crate::sessions::State::Working)
        };
        wait("rests", &rests);
        let sums = to(write, Way::UpTo);
        assert_eq!(
            crate::talk::back(&job.place(), &sums).ok(),
            Some(Went::Back)
        );
        println!("{:>5.1} s  sums up", began.elapsed().as_secs_f32());
        say(First::Text("Say only: seven".into()), None);
        wait("goes on after it", &|| answered("seven"));
        let left = [
            "Say only: one",
            write,
            "Run the Bash command: sleep 9; then say only: five",
        ];
        assert_eq!(texts()[..3], left, "all of it is still read here");
        let remove = crate::agents::command(&config, &format!("rm {id}"));
        let _ = crate::agents::shell(&remove).output();
        let _ = std::fs::remove_file(&made);
    }

    /// A folder this account trusts, but not the program that runs its background sessions: it
    /// happens when another app started that program with `CLAUDE_CONFIG_DIR` set to `~/.claude`.
    #[test]
    #[ignore = "needs that folder in PADLAB_TEST_FOLDER, and leaves it trusted"]
    fn answers_what_a_real_new_agent_asks_first() {
        use crate::panel::Task;

        let folder = std::env::var("PADLAB_TEST_FOLDER").unwrap_or_default();
        let start = crate::agents::Start {
            config: crate::folders::home().join(".claude"),
            folder: folder.into(),
            resume: None,
        };
        let status = Arc::new(Mutex::new(Status::default()));
        open_panel(&status, false, true);
        with_panel(&status, |p| p.starting = true);
        let ask = "Reply only with the word ONE".to_string();
        run_task(&status, Task::Start(start, ask));
        let wait = |what: &str, ready: &dyn Fn(&crate::panel::Screen) -> bool| {
            let end = Instant::now() + Duration::from_secs(40);
            while with_panel(&status, |p| ready(p)) != Some(true) {
                let error = status.lock().ok().and_then(|s| s.error.clone());
                assert!(error.is_none(), "{what}: {error:?}");
                assert!(Instant::now() < end, "timed out: {what}");
                thread::sleep(Duration::from_millis(100));
            }
            println!("{what}");
        };
        wait("asks", &|p| p.menu.is_some());
        thread::sleep(Duration::from_secs(1));
        for key in [&b"\x1b[B"[..], b"\r"] {
            let rows = with_panel(&status, |p| p.menu.as_ref().map(|m| m.view().rows));
            for row in rows.flatten().unwrap_or_default() {
                println!(
                    "| {}",
                    row.iter()
                        .map(|p| format!("{} ", p.text))
                        .collect::<String>()
                );
            }
            with_panel(&status, |p| p.menu.as_ref().map(|m| m.press(key)));
            thread::sleep(Duration::from_millis(400));
        }
        wait("its conversation shows up", &|p| {
            p.chat.is_some() && !p.starting
        });
    }

    /// Goes to another account, goes on there, and comes back, where Claude asks about the folder.
    #[test]
    #[ignore = "needs two accounts, PADLAB_TEST_FROM and _TO, and a folder only the second trusts"]
    fn a_real_conversation_changes_account() {
        use crate::history::Line;
        use crate::panel::{Moving, Task};
        use crate::sessions::State;
        use crate::spaces::Space;

        let var = |name: &str| std::path::PathBuf::from(std::env::var(name).unwrap_or_default());
        let folder = var("PADLAB_TEST_FOLDER");
        let space = |config: &str| Space {
            id: config.into(),
            name: config.into(),
            icon: "star".into(),
            config: var(config),
        };
        let (from, to) = (space("PADLAB_TEST_FROM"), space("PADLAB_TEST_TO"));
        let ask = "-p --output-format json 'Remember the word BANANA. Say only: ONE' < /dev/null";
        let ask = crate::agents::command(&from.config, ask);
        let mut shell = crate::agents::shell(&ask);
        let out = shell.current_dir(&folder).output().expect("claude runs");
        let out = String::from_utf8_lossy(&out.stdout).into_owned();
        let first = out.split("\"session_id\":\"").nth(1).expect("a session");
        let first: String = first.chars().take_while(|c| *c != '"').collect();
        println!("made {first}");
        // The list leaves out the ones no person started.
        let file = crate::history::find(&from.config, &first).expect("its file");
        let text = std::fs::read_to_string(&file).expect("its text");
        std::fs::write(&file, text.replace("sdk-cli", "cli")).expect("written");

        let status = Arc::new(Mutex::new(Status::default()));
        open_panel(&status, false, true);
        // What the user has is not touched: nothing here saves it.
        with_panel(&status, |p| {
            p.choices.spaces = vec![from.clone(), to.clone()];
            p.spaces = Arc::new(p.choices.spaces(&[]));
        });
        let wait = |what: &str, ready: &dyn Fn(&Status) -> bool| {
            let end = Instant::now() + Duration::from_secs(60);
            loop {
                sync_sessions(&status);
                read_chat(&status);
                if status.lock().is_ok_and(|s| ready(&s)) {
                    break println!("{what}");
                }
                let error = status.lock().ok().and_then(|s| s.error.clone());
                assert!(error.is_none(), "{what}: {error:?}");
                assert!(Instant::now() < end, "timed out: {what}");
                thread::sleep(Duration::from_millis(200));
            }
        };
        let chat = |s: &Status| s.panel.clone().unwrap_or_default().chat.unwrap_or_default();
        let go = |id: &str, from: &Space, to: &Space| {
            let file = crate::history::find(&from.config, id).expect("its file");
            let past = crate::history::Past {
                id: id.into(),
                config: from.config.clone(),
                file: file.clone(),
                folder: folder.clone(),
                title: String::new(),
                you: String::new(),
                claude: String::new(),
                at: 0,
                away: None,
            };
            with_panel(&status, |p| {
                let mut chat = crate::panel::Chat::default();
                chat.id = id.into();
                chat.past = Some(past.clone());
                p.chat = Some(chat);
            });
            run_task(&status, Task::Move(Moving::from(&past), to.clone()));
            wait("moved", &|s| {
                let past = chat(s).past;
                past.is_some_and(|p| p.config == to.config && p.id == id && p.away.is_none())
            });
            assert!(file.is_file(), "it stays where it was, too");
        };
        let go_on = |config: &Path, id: &str| {
            let start = crate::agents::Start {
                config: config.into(),
                folder: folder.clone(),
                resume: Some(id.into()),
            };
            with_panel(&status, |p| (p.starting, p.chat) = (true, None));
            let ask = "Which word did I ask you to remember? Say only that word";
            run_task(&status, Task::Start(start, ask.into()));
        };
        go(&first, &from, &to);
        go_on(&to.config, &first);
        wait("goes on there", &|s| {
            let chat = chat(s);
            let state = s.board.get(&chat.id).map(crate::sessions::Session::state);
            let lines = chat.page.map(|p| p.lines.clone()).unwrap_or_default();
            let said = |l: &Line| matches!(l, Line::Claude(t) if t.contains("BANANA"));
            state.is_some_and(|s| s != State::Working) && lines.iter().any(said)
        });
        let second = with_panel(&status, |p| p.chat.clone().unwrap_or_default().id);
        let second = second.unwrap_or_default();
        println!("made {second}");
        assert_ne!(first, second, "it goes on as a new one");
        go(&second, &to, &from);
        go_on(&from.config, &second);
        wait("asks whether to trust the folder", &|s| {
            let menu = s.panel.clone().unwrap_or_default().menu;
            let rows = menu.map(|m| m.view().rows).unwrap_or_default();
            let mut texts = rows.iter().flatten().map(|p| p.text.to_lowercase());
            texts.any(|t| t.contains("trust"))
        });
        // Left unanswered: that is for the user.
        with_panel(&status, |p| {
            p.forget_started();
            p.menu = None;
        });
        thread::sleep(Duration::from_millis(500));
    }

    #[test]
    #[ignore = "needs Claude Code with your account"]
    fn runs_a_real_agent() {
        use crate::history::Line;
        use crate::panel::Task;
        use crate::sessions::State;
        use crate::talk::{Phase, Place, Talk};

        let config = std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| crate::folders::home().join(".claude"));
        let folder = format!("/private/tmp/padlab-agent-{}", std::process::id());
        std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
        let mut start = crate::agents::Start {
            config: config.clone(),
            folder: folder.clone().into(),
            resume: None,
        };
        let began = Instant::now();
        let done = |what: &str| println!("{:>5.1?} s  {what}", began.elapsed().as_secs_f32());

        let talk = Talk::start(Place {
            command: crate::agents::prompt_in(&config, &start.folder),
            size: crate::talk::SIZE,
            write_only: true,
            before: String::new(),
            first: crate::talk::First::Listen,
            back: None,
        });
        let hear = |phase: Phase| {
            let end = Instant::now() + Duration::from_secs(15);
            while talk.view().phase != phase {
                assert!(Instant::now() < end, "{phase:?}: {:?}", talk.view());
                thread::sleep(Duration::from_millis(20));
            }
        };
        hear(Phase::Trust);
        done("asks to trust the folder");
        talk.send();
        hear(Phase::Listening);
        done("listens for a new agent");
        drop(talk);

        let status = Arc::new(Mutex::new(Status::default()));
        let screen = |s: &Status| s.panel.clone().unwrap_or_default();
        let wait = |what: &str, ready: &dyn Fn(&Status) -> bool| {
            let end = Instant::now() + Duration::from_secs(40);
            loop {
                sync_sessions(&status);
                read_chat(&status);
                if status.lock().is_ok_and(|s| ready(&s)) {
                    break done(what);
                }
                let error = status.lock().ok().and_then(|s| s.error.clone());
                assert!(error.is_none(), "{what}: {error:?}");
                assert!(Instant::now() < end, "timed out: {what}");
                thread::sleep(Duration::from_millis(200));
            }
        };
        let said = |s: &Status, word: &str| {
            let chat = screen(s).chat.unwrap_or_default();
            let lines = chat.page.map(|p| p.lines.clone()).unwrap_or_default();
            lines.iter().any(|l| *l == Line::Claude(word.into()))
        };
        let state = |s: &Status, id: &str| s.board.get(id).map(crate::sessions::Session::state);
        open_panel(&status, false, true);
        let ask = |word: &str| format!("Reply only with the word {word}");
        run_task(&status, Task::Start(start.clone(), ask("ONE")));
        wait("starts and shows its conversation", &|s| said(s, "ONE"));
        let id = with_panel(&status, |p| p.chat.clone().unwrap_or_default().id).unwrap_or_default();
        wait("rests", &|s| state(s, &id) != Some(State::Working));

        let session = status.lock().ok().and_then(|s| s.board.get(&id).cloned());
        let session = session.unwrap_or_default();
        let place = session.job.as_ref().map(crate::sessions::Job::place);
        let place = place.unwrap_or_else(|| panic!("not in the background"));
        run_task(
            &status,
            Task::Commands(config.clone(), folder.clone().into()),
        );
        wait("lists its commands", &|s| {
            let commands = screen(s).commands.unwrap_or_default();
            commands.list.iter().any(|c| c.name == "context") && !commands.models.is_empty()
        });
        let has = |s: &Status, found: &dyn Fn(&Line) -> bool| {
            let chat = screen(s).chat.unwrap_or_default();
            chat.page.is_some_and(|p| p.lines.iter().any(found))
        };
        run_task(&status, Task::Type(id.clone(), "/context".into()));
        wait("runs a command and shows what it says", &|s| {
            has(s, &|l| *l == Line::You("/context".into()))
                && has(s, &|l| matches!(l, Line::Work(t) if t.contains("Context")))
        });
        // A menu of its own, which goes back to the prompt.
        let menu = |s: &Status, word: &str| {
            let rows = screen(s).menu.map(|m| m.view().rows).unwrap_or_default();
            let text = |r: &Vec<crate::menu::Piece>| {
                r.iter().map(|p| format!("{} ", p.text)).collect::<String>()
            };
            rows.iter().any(|r| text(r).contains(word))
        };
        run_task(&status, Task::Type(id.clone(), "/usage".into()));
        wait("shows a menu", &|s| menu(s, "Current session"));
        with_panel(&status, |p| p.menu.as_ref().map(|m| m.press(b"\x1b[D")));
        wait("moves in it", &|s| menu(s, "Auto-compact"));
        // Leaving it closes it in the session.
        with_panel(&status, |p| p.menu = None);
        thread::sleep(Duration::from_secs(2));
        // Voice for a command, canceled: nothing stays written.
        let talk = Talk::start(Place {
            before: "/compact ".into(),
            ..place.clone()
        });
        let end = Instant::now() + Duration::from_secs(15);
        while talk.view().phase != Phase::Listening {
            assert!(Instant::now() < end, "{:?}", talk.view());
            thread::sleep(Duration::from_millis(20));
        }
        drop(talk);
        done("listens for a command");
        thread::sleep(Duration::from_secs(2));
        let picture = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/screenshots/rumble.png");
        run_task(&status, Task::Type(id.clone(), picture.into()));
        wait("gets a picture", &|s| {
            has(s, &|l| matches!(l, Line::Pictures { yours: true, .. }))
        });
        // Only once it answered: a moment before, it still looks at rest.
        wait("rests again", &|s| {
            let page = screen(s).chat.unwrap_or_default().page;
            let lines = page.map(|p| p.lines.clone()).unwrap_or_default();
            let picture = |l: &Line| matches!(l, Line::Pictures { yours: true, .. });
            let after = lines.iter().rposition(picture).unwrap_or(lines.len());
            lines[after..].iter().any(|l| matches!(l, Line::Claude(_)))
                && state(s, &id) != Some(State::Working)
                && !screen(s).sending
        });
        let note = with_panel(&status, |p| p.note.clone()).flatten();
        assert_eq!(note, None);

        let slow = b"Use Bash to run exactly: sleep 50\r";
        crate::talk::press(&place, slow).unwrap_or_else(|e| panic!("{e}"));
        wait("works", &|s| state(s, &id) == Some(State::Working));
        thread::sleep(Duration::from_secs(5));
        run_task(&status, Task::Interrupt(id.clone()));
        wait("stops", &|s| state(s, &id) != Some(State::Working));

        run_task(&status, Task::Close(id.clone()));
        wait("closes", &|s| s.board.get(&id).is_none());
        run_task(&status, Task::History);
        wait("is in the history", &|s| {
            screen(s)
                .past
                .unwrap_or_default()
                .iter()
                .any(|p| p.id == id && p.config == config)
        });
        start.resume = Some(id.clone());
        run_task(&status, Task::Start(start, ask("TWO")));
        wait("goes on where it was", &|s| {
            s.board.get(&id).is_some() && said(s, "ONE") && said(s, "TWO")
        });
        run_task(&status, Task::Close(id.clone()));
        wait("closes again", &|s| s.board.get(&id).is_none());
        if let Some(job) = session.job {
            let remove = crate::agents::command(&config, &format!("rm {}", job.id));
            let _ = crate::agents::shell(&remove).output();
        }
        if let Some(file) = crate::history::find(&config, &id) {
            let _ = std::fs::remove_file(file);
        }
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn the_left_stick_scrolls_one_way_at_a_time() {
        assert_eq!(scrolls(1.0, 0.4), (1.0, 0.0));
        assert_eq!(scrolls(-1.0, -0.4), (-1.0, 0.0));
        assert_eq!(scrolls(0.4, 1.0), (0.0, -1.0), "up");
        assert_eq!(scrolls(-0.4, -1.0), (0.0, 1.0));
        assert_eq!(scrolls(0.2, 0.1), (0.0, 0.0));
    }

    /// Scrolls what is under the cursor five lines to the right.
    #[test]
    #[ignore = "scrolls the app in front"]
    fn scrolls_to_the_right() {
        let mut enigo = Enigo::new(&Settings::default()).expect("Accessibility permission");
        for _ in 0..5 {
            assert!(enigo.scroll(1, ScrollAxis::Horizontal).is_ok());
            thread::sleep(Duration::from_millis(30));
        }
    }

    #[test]
    fn curve_has_a_deadzone_and_reaches_full_speed() {
        assert!(curve(0.1, 0.14).abs() < f32::EPSILON);
        assert!((curve(1.0, 0.14) - 1.0).abs() < 1e-6);
        assert!((curve(-1.0, 0.14) + 1.0).abs() < 1e-6);
        assert!(curve(0.5, 0.14) < 0.5);
    }
}
