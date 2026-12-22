//! "controller mode": the pad drives the computer. Buttons become keys (with LT as a second layer), the
//! right stick moves the mouse, the left stick scrolls and RT clicks. It runs on its own thread
//! with its own gilrs, so it keeps working while another app (a terminal, Orca) is in front.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use enigo::{
    Axis as ScrollAxis, Button as MouseButton, Direction, Enigo, Key, Keyboard, Mouse, Settings,
};
use gilrs::{Axis, Button, EventType};

use crate::input::{Control, raw_gilrs};
use crate::keymap::{Act, Click, Mod, Profile};

/// Controls whose action fires on release, so that pressing both together can toggle the mode.
const TOGGLE_PAIR: [Control; 2] = [Control::View, Control::Menu];

#[derive(Clone)]
pub struct Config {
    pub enabled: bool,
    pub profile: usize,
    /// Pixels per second at full stick.
    pub mouse_speed: f32,
    /// Scroll lines per second at full stick.
    pub scroll_speed: f32,
    /// Show what each button did in a small label at the top right of the screen.
    pub hud: bool,
    /// Pause what is playing while Claude's voice (Y) listens.
    pub pause_media: bool,
    /// Vibrate when Claude Code finishes or needs an answer (sent by its hooks).
    pub claude_haptics: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            profile: 0,
            mouse_speed: 1400.0,
            scroll_speed: 18.0,
            hud: true,
            pause_media: true,
            claude_haptics: true,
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
            if let Some(on) = v["hud"].as_bool() {
                config.hud = on;
            }
            if let Some(on) = v["pause_media"].as_bool() {
                config.pause_media = on;
            }
            if let Some(on) = v["claude_haptics"].as_bool() {
                config.claude_haptics = on;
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
            "mouse_speed": self.mouse_speed,
            "scroll_speed": self.scroll_speed,
            "hud": self.hud,
            "pause_media": self.pause_media,
            "claude_haptics": self.claude_haptics,
        });
        let _ = std::fs::write(path, value.to_string());
    }
}

#[derive(Clone, Default)]
pub struct Status {
    pub last: Option<(String, Instant)>,
    pub error: Option<String>,
    pub layer: bool,
    /// Claude voice is listening (Space is being held by the pad).
    pub voice: bool,
    /// Voice just started or stopped; the UI confirms it with a rumble.
    pub voice_changed: Option<bool>,
    /// The toggle combo changed `enabled`; the UI shows a toast.
    pub toggled: Option<bool>,
    /// A game is the frontmost app, so the pad is left to the game and sends nothing.
    pub game: bool,
    /// The LB switcher panel, while it is open.
    pub picker: Option<crate::switcher::Picker>,
    /// Jump mode is on.
    pub jump: bool,
    /// Claude Code just finished or needs an answer; the app vibrates the pad for it.
    pub claude: Option<crate::claude_hooks::Event>,
    /// Claude sessions that finished or need you and have not been answered yet; the switcher
    /// marks their app (and their Orca terminal).
    pub waiting: Vec<crate::claude_hooks::Waiting>,
    /// The last button pressed and what it did, for the on-screen label (button, action, when).
    pub hud: Option<(&'static str, String, Instant)>,
    /// The element the cursor last jumped to (drawn as a frame until the cursor leaves it).
    pub jump_target: Option<crate::jump::Target>,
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
    pub fn start() -> Self {
        let config = Arc::new(Mutex::new(Config::load()));
        let status = Arc::new(Mutex::new(Status::default()));
        let profiles: SharedProfiles = Arc::new(Mutex::new(Arc::new(crate::keymap::load())));
        let (c, s, p) = (
            Arc::clone(&config),
            Arc::clone(&status),
            Arc::clone(&profiles),
        );
        thread::Builder::new()
            .name("controller".into())
            .spawn(move || run(&c, &s, &p))
            .ok();
        crate::activity::start();
        // Reading the installed apps (and their icons) takes a moment: do it before LB needs them.
        thread::spawn(|| drop(crate::switcher::installed()));
        let hooks_status = Arc::clone(&status);
        crate::claude_hooks::listen(move |event, origin| {
            report(&hooks_status, |s| on_claude(s, event, origin));
        });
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
                            p.move_index(9);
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

/// Bundle identifiers of apps that read the pad themselves (games). While one of them is in front,
/// controller mode stays quiet so a button does not act twice (in the game and as a key).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const GAME_BUNDLES: &[&str] = &[
    "com.epicgames.UnrealEditor",
    "com.epicgames.",
    "com.valvesoftware.",
    "com.feralinteractive.",
];

/// Whether the frontmost app is a game that reads the pad on its own.
fn game_in_front() -> bool {
    #[cfg(target_os = "macos")]
    {
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};
        use objc2_foundation::NSString;
        // SAFETY: read-only NSWorkspace queries; every pointer is checked before use. This runs on a
        // background thread, so the autoreleased objects get their own pool (no slow leak).
        objc2::rc::autoreleasepool(|_| unsafe {
            let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
            if workspace.is_null() {
                return false;
            }
            let app: *mut AnyObject = msg_send![workspace, frontmostApplication];
            if app.is_null() {
                return false;
            }
            let id: *mut NSString = msg_send![app, bundleIdentifier];
            let Some(id) = id.as_ref() else { return false };
            let id = id.to_string();
            GAME_BUNDLES.iter().any(|prefix| id.starts_with(prefix))
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Moves the cursor by a relative amount. On macOS it reads and writes the position in the same
/// coordinate space (Quartz global, top-left origin): enigo converts from AppKit's bottom-left space
/// with the display's height, and after a full-screen game changed the display mode that height and
/// the cursor's space disagreed, which pinned the cursor to the top edge (it only moved sideways).
fn move_cursor(e: &mut Enigo, dx: i32, dy: i32, dragging: bool) -> enigo::InputResult<()> {
    #[cfg(target_os = "macos")]
    {
        let _ = e;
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
                return Err(enigo::InputError::Simulate(t!(
                    "controller.mouse_position_failed"
                )));
            }
            let here = CGEventGetLocation(probe);
            CFRelease(probe);
            let target = CGPoint {
                x: here.x + f64::from(dx),
                y: here.y + f64::from(dy),
            };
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
                return Err(enigo::InputError::Simulate(t!(
                    "controller.mouse_move_failed"
                )));
            }
            CGEventSetIntegerValueField(event, DELTA_X, i64::from(dx));
            CGEventSetIntegerValueField(event, DELTA_Y, i64::from(dy));
            CGEventPost(HID_TAP, event);
            CFRelease(event);
        }
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = dragging;
        e.move_mouse(dx, dy, enigo::Coordinate::Rel)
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

/// How long the first X waits for a second one in Orca.
const DOUBLE_X: Duration = Duration::from_millis(350);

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
        Act::JumpMode => Ok(()),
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

/// How long LB must be held to open the switcher instead of sending its tap action.
const PICKER_HOLD: Duration = Duration::from_millis(250);

/// How long a Claude mark lasts when nobody answers it.
const WAITING_FOR: Duration = Duration::from_secs(12 * 3600);

fn on_claude(
    s: &mut Status,
    event: crate::claude_hooks::Event,
    origin: crate::claude_hooks::Origin,
) {
    use crate::claude_hooks::{Event, Waiting};
    // One mark per session (or per terminal, for hooks that do not say their session).
    s.waiting.retain(|w| {
        let same_session = !origin.session.is_empty() && w.origin.session == origin.session;
        let same_terminal = origin.terminal.is_some() && w.origin.terminal == origin.terminal;
        !(same_session || same_terminal)
    });
    s.waiting.retain(|w| w.at.elapsed() < WAITING_FOR);
    if event != Event::Resumed {
        s.waiting.push(Waiting {
            event,
            origin,
            at: Instant::now(),
        });
        s.claude = Some(event);
    }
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

/// Loads an app's entries on a worker thread (AppleScript and the Orca CLI are slow).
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
        let mut list = crate::switcher::entries(&app);
        report(&status, |s| {
            mark_claude(&mut list, &s.waiting);
            if let Some(p) = s.picker.as_mut() {
                p.set_entries(app.pid, list);
            }
        });
    });
}

/// Closes what X picked in the switcher and updates the list, which stays open to close more.
fn close_item(status: &Arc<Mutex<Status>>, choice: crate::switcher::Choice) {
    crate::activity::action("close", crate::activity::SWITCHER_SAVING);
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

/// Marks the Orca terminals where Claude finished or needs you and puts them first (the rest
/// keep their order).
fn mark_claude(list: &mut [crate::switcher::Entry], waiting: &[crate::claude_hooks::Waiting]) {
    for entry in list.iter_mut() {
        if let crate::switcher::Target::OrcaTerminal { handle, .. } = &entry.target {
            entry.claude = waiting
                .iter()
                .find(|w| w.origin.terminal.as_deref() == Some(handle.as_str()))
                .map(|w| w.event);
        }
    }
    list.sort_by_key(|e| e.claude.is_none());
}

fn go_to(status: &Arc<Mutex<Status>>, choice: crate::switcher::Choice) {
    if let crate::switcher::Choice::Entry(crate::switcher::Target::OrcaTerminal {
        handle, ..
    }) = &choice
    {
        // Going to the terminal counts as having seen it.
        report(status, |s| {
            s.waiting
                .retain(|w| w.origin.terminal.as_deref() != Some(handle.as_str()));
        });
    }
    crate::activity::action("switcher", crate::activity::SWITCHER_SAVING);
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

fn report(status: &Mutex<Status>, update: impl FnOnce(&mut Status)) {
    if let Ok(mut s) = status.lock() {
        update(&mut s);
    }
}

fn run(config: &Mutex<Config>, status: &Arc<Mutex<Status>>, profiles: &SharedProfiles) {
    let mut gilrs = raw_gilrs();
    let mut enigo: Option<Enigo> = None;
    let mut held: HashSet<Control> = HashSet::new();
    let mut held_since: HashMap<Control, Instant> = HashMap::new();
    let mut next_repeat: HashMap<Control, Instant> = HashMap::new();
    let mut combo_used = false;
    let (mut lt, mut rt) = (0.0_f32, 0.0_f32);
    let mut rt_down = false; // RT is holding a mouse button
    let mut rt_held = false; // RT is past half
    let mut right = (0.0_f32, 0.0_f32);
    let mut left_y = 0.0_f32;
    let mut left_x = 0.0_f32;
    let (mut carry_x, mut carry_y, mut carry_scroll) = (0.0_f32, 0.0_f32, 0.0_f32);
    let mut last = Instant::now();
    let mut asked_permission = false;
    let mut voice_next: Option<Instant> = None; // next Space repeat while voice is on
    // The app in front (bundle id), read once a second.
    let mut front_bundle = String::new();
    // In Orca, the first X waits a moment: a second X removes the session instead of dictating.
    let mut x_pending: Option<Instant> = None;
    let mut game = false;
    let mut next_front_check = Instant::now();
    let mut next_usage_check = Instant::now();
    // LB: a tap fires its binding on release; holding it opens the switcher.
    let mut lb_down: Option<Instant> = None;
    let mut picker_open = false;
    // LT / RT past half while the switcher is open (to jump once per pull).
    let (mut picker_lt, mut picker_rt) = (false, false);
    // The left stick as a d-pad while the switcher is open: the direction it is pushed, since
    // when, and when it repeats next.
    let mut stick_dir: Option<Control> = None;
    let mut stick_next = Instant::now();
    let mut jump_mode = false;

    loop {
        thread::sleep(Duration::from_millis(4));
        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f32().min(0.05);
        last = now;
        let cfg = config.lock().map(|c| c.clone()).unwrap_or_default();

        let mut pressed: Vec<Control> = Vec::new();
        let mut released: Vec<Control> = Vec::new();
        while let Some(event) = gilrs.next_event() {
            match event.event {
                EventType::ButtonPressed(button, _) => {
                    if let Some(control) = Control::from_button(button)
                        && held.insert(control)
                    {
                        held_since.insert(control, now);
                        pressed.push(control);
                    }
                }
                EventType::ButtonReleased(button, _) => {
                    if let Some(control) = Control::from_button(button) {
                        held.remove(&control);
                        released.push(control);
                    }
                }
                EventType::ButtonChanged(Button::LeftTrigger2, value, _) => lt = value,
                EventType::ButtonChanged(Button::RightTrigger2, value, _) => rt = value,
                EventType::AxisChanged(axis, value, _) => match axis {
                    Axis::RightStickX => right.0 = value,
                    Axis::RightStickY => right.1 = value,
                    Axis::LeftStickY => left_y = value,
                    Axis::LeftStickX => left_x = value,
                    Axis::LeftZ => lt = (value + 1.0) / 2.0,
                    Axis::RightZ => rt = (value + 1.0) / 2.0,
                    _ => {}
                },
                _ => {}
            }
        }

        // View + Menu together toggles the mode (their own actions fire on release instead).
        if TOGGLE_PAIR.iter().all(|c| held.contains(c))
            && TOGGLE_PAIR.iter().any(|c| pressed.contains(c))
        {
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
                front_bundle = bundle;
            }
        }
        if now >= next_front_check {
            next_front_check = now + Duration::from_millis(300);
            let in_front = game_in_front();
            if in_front != game {
                game = in_front;
                report(status, |s| s.game = in_front);
                if !in_front {
                    // A full-screen game may have changed the display mode; a fresh Enigo reads the
                    // screen size again, so the cursor is not left stuck along one edge.
                    enigo = None;
                }
            }
        }
        if !cfg.enabled || game {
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
            }
            rt_held = false;
            combo_used = combo_used && TOGGLE_PAIR.iter().any(|c| held.contains(c));
            if picker_open {
                picker_open = false;
                report(status, |s| s.picker = None);
            }
            lb_down = None;
            if jump_mode {
                jump_mode = false;
                report(status, |s| {
                    s.jump = false;
                    s.jump_target = None;
                });
            }
            continue;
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
        let moving = [right.0, right.1, left_x, left_y]
            .iter()
            .any(|v| v.abs() > 0.2)
            || lt > 0.2
            || rt > 0.2;
        if !pressed.is_empty() || !released.is_empty() || moving {
            crate::activity::hit(crate::activity::Device::Pad);
        }
        let map = profiles.lock().map(|p| Arc::clone(&p)).unwrap_or_default();
        let Some(profile) = map.get(cfg.profile).or_else(|| map.first()) else {
            continue;
        };
        let layer = lt > 0.5;
        report(status, |s| s.layer = layer);

        if pressed.contains(&Control::Lb) && !layer {
            lb_down = Some(now);
        }
        if !picker_open
            && held.contains(&Control::Lb)
            && lb_down.is_some_and(|since| now.duration_since(since) >= PICKER_HOLD)
        {
            lb_down = None;
            picker_open = true;
            (picker_lt, picker_rt) = (lt > 0.5, rt > 0.5);
            open_picker(status);
        }
        if picker_open {
            // Left stick: one step per push, repeating while held (hysteresis so it doesn't flicker).
            let stick = (left_x, left_y);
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
            // The panel stays open once shown: A enters an app (or goes, inside it), B goes back
            // (or closes at the top), Y goes straight to the selected app, LB closes it.
            let a_pressed = pressed.contains(&Control::A);
            let b_pressed = pressed.contains(&Control::B);
            let x_pressed = pressed.contains(&Control::X);
            // LT and RT jump by zone, and by letter among the apps that are not open.
            let mut jump = 0;
            let (lt_on, rt_on) = (lt > 0.5, rt > 0.5);
            if lt_on && !picker_lt {
                jump -= 1;
            }
            if rt_on && !picker_rt {
                jump += 1;
            }
            (picker_lt, picker_rt) = (lt_on, rt_on);
            let mut to_close: Option<crate::switcher::Choice> = None;
            let mut close = pressed.contains(&Control::Lb);
            let mut chosen: Option<crate::switcher::Choice> = None;
            report(status, |s| {
                let Some(p) = s.picker.as_mut() else { return };
                // The letter grid takes the controls while open: move, A picks, B closes it.
                if p.index.is_some() {
                    let cols = crate::switcher::INDEX_COLUMNS;
                    p.move_index(moved * cols);
                    if pressed.contains(&Control::Right) {
                        p.move_index(1);
                    }
                    if pressed.contains(&Control::Left) {
                        p.move_index(-1);
                    }
                    if a_pressed {
                        p.pick_index();
                    } else if b_pressed {
                        p.index = None;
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
                if jump != 0 {
                    p.closing = None;
                    p.jump(jump);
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

        // Claude voice toggle: starts or stops "holding" Space, then keeps the auto-repeat going.
        for control in &pressed {
            if profile
                .action(*control, layer)
                .is_some_and(|b| b.act == Act::VoiceToggle)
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
                    crate::activity::action("claude_voice", 0.0);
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
                    s.hud = Some((control.label(), label.to_string(), now));
                    s.error = result.err().map(|e| e.to_string());
                });
            }
        }
        if let Some(next) = voice_next.filter(|next| now >= *next) {
            let _ = e.key(Key::Space, Direction::Press);
            voice_next =
                Some(next.max(now - Duration::from_millis(30)) + Duration::from_millis(30));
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
                crate::activity::action("jump_click", 0.0);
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
                let result = perform(e, &act, direction);
                if result.is_ok() && direction == Direction::Press {
                    crate::activity::action(&counted_as, crate::activity::saving(&act));
                    if act == Act::Dictation {
                        crate::activity::dictation();
                    }
                }
                report(status, |s| match result {
                    Ok(()) if direction == Direction::Press => {
                        s.last = Some((label.clone(), now));
                        s.hud = Some((control.label(), label, now));
                        s.error = None;
                    }
                    Ok(()) => {}
                    Err(error) => s.error = Some(error),
                });
            };

        // A single X in Orca dictates once the double-press window has passed.
        if x_pending.is_some_and(|at| now.duration_since(at) >= DOUBLE_X) {
            x_pending = None;
            run(Control::X, Direction::Press, None);
        }
        for control in &pressed {
            let dictates = profile
                .action(*control, layer)
                .is_some_and(|b| b.act == Act::Dictation);
            if dictates && front_bundle == crate::switcher::ORCA {
                if x_pending.take().is_some() {
                    // Claude Code's session list removes the selected session with Ctrl+X.
                    let remove = Act::Key {
                        key: "x".into(),
                        mods: vec![crate::keymap::Mod::Ctrl],
                    };
                    run(
                        *control,
                        Direction::Press,
                        Some((
                            remove,
                            t!("controller.remove_session").into(),
                            "remove_session".into(),
                        )),
                    );
                } else {
                    x_pending = Some(now);
                }
                continue;
            }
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
                run(*control, Direction::Press, None);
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
        // Hold-to-repeat on the d-pad.
        for control in [Control::Up, Control::Down, Control::Left, Control::Right] {
            let Some(since) = held_since.get(&control).filter(|_| held.contains(&control)) else {
                continue;
            };
            if now.duration_since(*since) < Duration::from_millis(380) {
                continue;
            }
            let due = next_repeat.get(&control).is_none_or(|t| now >= *t);
            if due {
                run(control, Direction::Press, None);
                next_repeat.insert(control, now + Duration::from_millis(65));
            }
        }
        // RT is analog: it fires when pressed past half (and a click is held, so it can drag).
        let rt_now = rt > 0.5;
        if rt_now != rt_held {
            let is_click = profile
                .action(Control::Rt, layer)
                .is_some_and(|b| matches!(b.act, Act::Click { .. }));
            if rt_now || is_click {
                run(
                    Control::Rt,
                    if rt_now {
                        Direction::Press
                    } else {
                        Direction::Release
                    },
                    None,
                );
            }
            rt_down = rt_now && is_click;
            rt_held = rt_now;
        }
        // Right stick moves the mouse, left stick scrolls.
        carry_x += curve(right.0, 0.14) * cfg.mouse_speed * dt;
        carry_y -= curve(right.1, 0.14) * cfg.mouse_speed * dt;
        let (mx, my) = (carry_x.trunc() as i32, carry_y.trunc() as i32);
        if mx != 0 || my != 0 {
            let _ = move_cursor(e, mx, my, rt_down);
            carry_x -= mx as f32;
            carry_y -= my as f32;
        }
        carry_scroll -= curve(left_y, 0.22) * cfg.scroll_speed * dt;
        let lines = carry_scroll.trunc() as i32;
        if lines != 0 {
            let _ = e.scroll(lines, ScrollAxis::Vertical);
            carry_scroll -= lines as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_has_a_deadzone_and_reaches_full_speed() {
        assert!(curve(0.1, 0.14).abs() < f32::EPSILON);
        assert!((curve(1.0, 0.14) - 1.0).abs() < 1e-6);
        assert!((curve(-1.0, 0.14) + 1.0).abs() < 1e-6);
        assert!(curve(0.5, 0.14) < 0.5);
    }
}
