//! "Modo mando": the pad drives the computer. Buttons become keys (with LT as a second layer), the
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

/// Modifiers by role, translated per platform (Primary is ⌘ on macOS and Ctrl elsewhere).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mod {
    Primary,
    Shift,
    Ctrl,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    Key(Key, &'static [Mod]),
    /// Keys pressed one after the other.
    Seq(&'static [Key]),
    Dictation,
    /// macOS Voice Control (spoken commands) on or off, through the Accessibility shortcut ⌥⌘F5.
    VoiceControl,
    /// Claude Code voice: one press starts "holding" Space, the next press lets go. Claude detects a
    /// held key by its auto-repeat, so while it is on the key is re-sent at the OS repeat rate.
    VoiceToggle,
    AppSwitch,
    WindowCycle,
    Click(MouseButton),
    /// Jump mode on or off: the d-pad jumps the cursor between clickable elements, A clicks.
    JumpMode,
}

#[derive(Clone, Copy)]
pub struct Binding {
    pub control: Control,
    pub label: &'static str,
    pub act: Act,
}

pub struct Profile {
    pub name: &'static str,
    pub description: &'static str,
    pub base: &'static [Binding],
    pub layer: &'static [Binding],
}

const fn bind(control: Control, label: &'static str, act: Act) -> Binding {
    Binding {
        control,
        label,
        act,
    }
}

const ARROWS: [Binding; 4] = [
    bind(Control::Up, "Flecha arriba", Act::Key(Key::UpArrow, &[])),
    bind(Control::Down, "Flecha abajo", Act::Key(Key::DownArrow, &[])),
    bind(
        Control::Left,
        "Flecha izquierda",
        Act::Key(Key::LeftArrow, &[]),
    ),
    bind(
        Control::Right,
        "Flecha derecha",
        Act::Key(Key::RightArrow, &[]),
    ),
];

/// A printable key. On macOS it is sent as a raw ANSI key code: enigo's character lookup asks
/// the input-source manager (TSM), which macOS only allows on the main thread, and the mando
/// engine runs on its own thread (it crashed PadLab with a dispatch queue assertion).
const fn ch(c: char) -> Key {
    #[cfg(target_os = "macos")]
    {
        match c {
            'c' => Key::Other(8),
            'h' => Key::Other(4),
            'v' => Key::Other(9),
            '1' => Key::Other(18),
            '/' => Key::Other(44),
            '[' => Key::Other(33),
            ']' => Key::Other(30),
            '`' => Key::Other(50),
            _ => Key::Unicode(c),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        Key::Unicode(c)
    }
}

pub const PROFILES: [Profile; 2] = [
    Profile {
        name: "Claude Code + Orca",
        description: "Teclas de Claude Code en la terminal; mouse y atajos del sistema para moverte por Orca.",
        base: &[
            bind(
                Control::A,
                "Enter · enviar o aceptar",
                Act::Key(Key::Return, &[]),
            ),
            bind(
                Control::B,
                "Esc · interrumpir o cancelar",
                Act::Key(Key::Escape, &[]),
            ),
            bind(Control::X, "Dictado por voz", Act::Dictation),
            bind(
                Control::Y,
                "Voz de Claude: escuchar / parar",
                Act::VoiceToggle,
            ),
            ARROWS[0],
            ARROWS[1],
            ARROWS[2],
            ARROWS[3],
            bind(
                Control::Lb,
                "Shift+Tab · mantener: cambiar app, ventana o pestaña",
                Act::Key(Key::Tab, &[Mod::Shift]),
            ),
            bind(Control::Rb, "Tab · autocompletar", Act::Key(Key::Tab, &[])),
            bind(Control::Menu, "/ · comandos", Act::Seq(&[ch('/')])),
            bind(
                Control::View,
                "Esc Esc · volver a un mensaje",
                Act::Seq(&[Key::Escape, Key::Escape]),
            ),
            bind(
                Control::Rt,
                "Clic (mantén para arrastrar)",
                Act::Click(MouseButton::Left),
            ),
            bind(
                Control::R3,
                "Modo salto: la cruceta salta entre botones y enlaces",
                Act::JumpMode,
            ),
            bind(Control::L3, "Clic derecho", Act::Click(MouseButton::Right)),
        ],
        layer: &[
            bind(Control::A, "Pegar", Act::Key(ch('v'), &[Mod::Primary])),
            bind(
                Control::X,
                "Órdenes por voz (Control por voz)",
                Act::VoiceControl,
            ),
            bind(Control::Menu, "Copiar", Act::Key(ch('c'), &[Mod::Primary])),
            bind(
                Control::B,
                "Ctrl+C · cancelar",
                Act::Key(ch('c'), &[Mod::Ctrl]),
            ),
            bind(Control::Y, "1 · aprobar (opción 1)", Act::Seq(&[ch('1')])),
            bind(Control::Up, "Página arriba", Act::Key(Key::PageUp, &[])),
            bind(Control::Down, "Página abajo", Act::Key(Key::PageDown, &[])),
            bind(
                Control::Left,
                "Pestaña anterior (Cmd+Shift+[)",
                Act::Key(ch('['), &[Mod::Primary, Mod::Shift]),
            ),
            bind(
                Control::Right,
                "Pestaña siguiente (Cmd+Shift+])",
                Act::Key(ch(']'), &[Mod::Primary, Mod::Shift]),
            ),
            bind(Control::Rb, "Cambiar de app", Act::AppSwitch),
            bind(Control::Lb, "Cambiar de ventana", Act::WindowCycle),
        ],
    },
    Profile {
        name: "Solo mouse",
        description: "El control como mouse: stick derecho para mover, A clic, B clic derecho, stick izquierdo para scroll.",
        base: &[
            bind(Control::A, "Clic", Act::Click(MouseButton::Left)),
            bind(Control::B, "Clic derecho", Act::Click(MouseButton::Right)),
            bind(
                Control::Rt,
                "Clic (mantén para arrastrar)",
                Act::Click(MouseButton::Left),
            ),
            bind(Control::Y, "Enter", Act::Key(Key::Return, &[])),
            bind(Control::X, "Esc", Act::Key(Key::Escape, &[])),
            ARROWS[0],
            ARROWS[1],
            ARROWS[2],
            ARROWS[3],
            bind(Control::Rb, "Cambiar de app", Act::AppSwitch),
            bind(
                Control::R3,
                "Modo salto: la cruceta salta entre botones y enlaces",
                Act::JumpMode,
            ),
        ],
        layer: &[],
    },
];

/// Controls whose action fires on release, so that pressing both together can toggle the mode.
const TOGGLE_PAIR: [Control; 2] = [Control::View, Control::Menu];

impl Profile {
    pub fn action(&self, control: Control, layer: bool) -> Option<&Binding> {
        let in_layer = if layer {
            self.layer.iter().find(|b| b.control == control)
        } else {
            None
        };
        in_layer.or_else(|| self.base.iter().find(|b| b.control == control))
    }
}

#[derive(Clone)]
pub struct Config {
    pub enabled: bool,
    pub profile: usize,
    /// Pixels per second at full stick.
    pub mouse_speed: f32,
    /// Scroll lines per second at full stick.
    pub scroll_speed: f32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            profile: 0,
            mouse_speed: 1400.0,
            scroll_speed: 18.0,
        }
    }
}

impl Config {
    fn path() -> Option<std::path::PathBuf> {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
        let mut path = std::path::PathBuf::from(home);
        if cfg!(target_os = "macos") {
            path.push("Library/Application Support/PadLab");
        } else {
            path.push(".config/padlab");
        }
        Some(path.join("mando.json"))
    }

    /// The settings saved last time (Modo mando on/off, profile, speeds), else the defaults.
    pub fn load() -> Self {
        let mut config = Self::default();
        let saved = Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
        if let Some(v) = saved {
            if let Some(on) = v["enabled"].as_bool() {
                config.enabled = on;
            }
            if let Some(profile) = v["profile"].as_u64().and_then(|p| usize::try_from(p).ok())
                && profile < PROFILES.len()
            {
                config.profile = profile;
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
    /// The element the cursor last jumped to (drawn as a frame until the cursor leaves it).
    pub jump_target: Option<crate::jump::Target>,
}

pub struct Mando {
    pub config: Arc<Mutex<Config>>,
    pub status: Arc<Mutex<Status>>,
}

impl Mando {
    pub fn start() -> Self {
        let config = Arc::new(Mutex::new(Config::load()));
        let status = Arc::new(Mutex::new(Status::default()));
        let (c, s) = (Arc::clone(&config), Arc::clone(&status));
        thread::Builder::new()
            .name("mando".into())
            .spawn(move || run(&c, &s))
            .ok();
        Self { config, status }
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

    /// Opens the switcher panel without the pad (`--picker`, to look at it), selecting an entry.
    pub fn preview_picker(&self) {
        open_picker(&self.status);
        let status = Arc::clone(&self.status);
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(1500));
            report(&status, |s| {
                if let Some(p) = s.picker.as_mut() {
                    p.step(-1);
                    p.enter();
                    p.step(1);
                }
            });
        });
    }
}

/// Bundle identifiers of apps that read the pad themselves (games). While one of them is in front,
/// Modo mando stays quiet so a button does not act twice (in the game and as a key).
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
                return Err(enigo::InputError::Simulate(
                    "no se pudo leer la posición del mouse",
                ));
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
                return Err(enigo::InputError::Simulate("no se pudo mover el mouse"));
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
    }
}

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

fn perform(enigo: &mut Enigo, act: Act, direction: Direction) -> Result<(), String> {
    let result = match act {
        Act::Click(button) => enigo.button(button, direction),
        _ if direction == Direction::Release => Ok(()),
        Act::Key(key, mods) => {
            let mods: Vec<Key> = mods.iter().map(|m| modifier(*m)).collect();
            chord(enigo, key, &mods)
        }
        Act::Seq(keys) => keys
            .iter()
            .try_for_each(|k| enigo.key(*k, Direction::Click)),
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
                chord(enigo, ch('`'), &[Key::Meta])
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
        chord(enigo, ch('h'), &[Key::Meta]).map_err(|e| e.to_string())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = enigo;
        Ok(())
    }
}

/// How long LB must be held to open the switcher instead of sending its tap action.
const PICKER_HOLD: Duration = Duration::from_millis(250);

fn open_picker(status: &Arc<Mutex<Status>>) {
    let picker = crate::switcher::Picker::new(crate::switcher::apps());
    let apps = picker.apps.clone();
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
                p.loading.remove(&app.pid);
                p.entries.insert(app.pid, list);
            }
        });
    });
}

fn go_to(status: &Arc<Mutex<Status>>, choice: crate::switcher::Choice) {
    let status = Arc::clone(status);
    thread::spawn(move || {
        let result = match &choice {
            crate::switcher::Choice::App(pid) => crate::switcher::activate(*pid),
            crate::switcher::Choice::Entry(target) => crate::switcher::go(target),
        };
        report(&status, |s| match result {
            Ok(()) => {
                s.last = Some(("Cambiado".into(), Instant::now()));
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

fn run(config: &Mutex<Config>, status: &Arc<Mutex<Status>>) {
    let mut gilrs = raw_gilrs();
    let mut enigo: Option<Enigo> = None;
    let mut held: HashSet<Control> = HashSet::new();
    let mut held_since: HashMap<Control, Instant> = HashMap::new();
    let mut next_repeat: HashMap<Control, Instant> = HashMap::new();
    let mut combo_used = false;
    let (mut lt, mut rt) = (0.0_f32, 0.0_f32);
    let mut rt_down = false;
    let mut right = (0.0_f32, 0.0_f32);
    let mut left_y = 0.0_f32;
    let mut left_x = 0.0_f32;
    let (mut carry_x, mut carry_y, mut carry_scroll) = (0.0_f32, 0.0_f32, 0.0_f32);
    let mut last = Instant::now();
    let mut asked_permission = false;
    let mut voice_next: Option<Instant> = None; // next Space repeat while voice is on
    let mut game = false;
    let mut next_front_check = Instant::now();
    // LB: a tap fires its binding on release; holding it opens the switcher.
    let mut lb_down: Option<Instant> = None;
    let mut picker_open = false;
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
                    s.error = Some(
                        "Falta el permiso de Accesibilidad para pulsar teclas y mover el mouse."
                            .into(),
                    );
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
                        s.error = Some(format!("No se pudo controlar el teclado: {error}"))
                    });
                    thread::sleep(Duration::from_secs(1));
                    continue;
                }
            }
        }
        let Some(e) = enigo.as_mut() else { continue };
        let profile = &PROFILES[cfg.profile.min(PROFILES.len() - 1)];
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
            let mut close = pressed.contains(&Control::Lb);
            let mut chosen: Option<crate::switcher::Choice> = None;
            report(status, |s| {
                let Some(p) = s.picker.as_mut() else { return };
                if moved != 0 {
                    p.step(moved);
                }
                if pressed.contains(&Control::Right) {
                    p.enter();
                }
                if pressed.contains(&Control::Left) {
                    p.back();
                }
                if b_pressed {
                    if p.in_entries {
                        p.back();
                    } else {
                        close = true;
                    }
                }
                if pressed.contains(&Control::Y) {
                    chosen = p
                        .selected_app()
                        .map(|a| crate::switcher::Choice::App(a.pid));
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
            if profile.action(*control, layer).map(|b| b.act) == Some(Act::VoiceToggle) {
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
                report(status, |s| {
                    s.voice = on;
                    s.voice_changed = Some(on);
                    let label = if on {
                        "Voz de Claude: escuchando"
                    } else {
                        "Voz de Claude: detenida"
                    };
                    s.last = Some((label.to_string(), now));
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
        let toggles_jump =
            |c: &Control| profile.action(*c, layer).map(|b| b.act) == Some(Act::JumpMode);
        if pressed.iter().any(toggles_jump) {
            jump_mode = !jump_mode;
            let label = if jump_mode {
                "Modo salto: cruceta para saltar, A clic, B salir"
            } else {
                "Modo salto apagado"
            };
            report(status, |s| {
                s.jump = jump_mode;
                s.jump_target = None;
                s.last = Some((label.into(), now));
            });
            pressed.retain(|c| !toggles_jump(c));
        }
        if jump_mode && !layer {
            if pressed.contains(&Control::B) {
                jump_mode = false;
                report(status, |s| {
                    s.jump = false;
                    s.jump_target = None;
                    s.last = Some(("Modo salto apagado".into(), now));
                });
            }
            if pressed.contains(&Control::A) {
                let result = e.button(MouseButton::Left, Direction::Click);
                report(status, |s| {
                    s.jump_target = None;
                    s.last = Some(("Clic".into(), now));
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
                        s.last = Some(("Nada más en esa dirección".into(), now));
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

        let mut fire = |control: Control, direction: Direction| {
            if let Some(binding) = profile.action(control, layer) {
                let result = perform(e, binding.act, direction);
                report(status, |s| match result {
                    Ok(()) if direction == Direction::Press => {
                        s.last = Some((binding.label.to_string(), now));
                        s.error = None;
                    }
                    Ok(()) => {}
                    Err(error) => s.error = Some(error),
                });
            }
        };

        for control in &pressed {
            let voice = profile.action(*control, layer).map(|b| b.act) == Some(Act::VoiceToggle);
            if voice
                || *control == Control::Lt
                || *control == Control::Rt
                || TOGGLE_PAIR.contains(control)
                || (*control == Control::Lb && lb_down.is_some())
            {
                continue;
            }
            fire(*control, Direction::Press);
        }
        for control in &released {
            if *control == Control::Lb && lb_down.take().is_some() {
                fire(*control, Direction::Press);
            } else if TOGGLE_PAIR.contains(control) {
                if !combo_used {
                    fire(*control, Direction::Press);
                }
                if !TOGGLE_PAIR.iter().any(|c| held.contains(c)) {
                    combo_used = false;
                }
            } else if matches!(
                profile.action(*control, layer).map(|b| b.act),
                Some(Act::Click(_))
            ) {
                fire(*control, Direction::Release);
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
                fire(control, Direction::Press);
                next_repeat.insert(control, now + Duration::from_millis(65));
            }
        }
        // RT as a mouse button with drag.
        let rt_now = rt > 0.5;
        if rt_now != rt_down
            && matches!(
                profile.action(Control::Rt, layer).map(|b| b.act),
                Some(Act::Click(_))
            )
        {
            fire(
                Control::Rt,
                if rt_now {
                    Direction::Press
                } else {
                    Direction::Release
                },
            );
            rt_down = rt_now;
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

    #[test]
    fn layer_falls_back_to_the_base_binding() {
        let profile = &PROFILES[0];
        assert_eq!(
            profile.action(Control::A, false).map(|b| b.act),
            Some(Act::Key(Key::Return, &[]))
        );
        assert_eq!(
            profile.action(Control::A, true).map(|b| b.act),
            Some(Act::Key(ch('v'), &[Mod::Primary]))
        );
        assert_eq!(
            profile.action(Control::Lb, true).map(|b| b.act),
            Some(Act::WindowCycle)
        );
        assert!(profile.action(Control::Home, false).is_none());
    }

    const ONE: Key = ch('1');

    #[test]
    fn y_toggles_claude_voice_and_lt_y_approves() {
        let profile = &PROFILES[0];
        assert_eq!(
            profile.action(Control::Y, false).map(|b| b.act),
            Some(Act::VoiceToggle)
        );
        assert_eq!(
            profile.action(Control::Y, true).map(|b| b.act),
            Some(Act::Seq(&[ONE]))
        );
    }

    #[test]
    fn every_profile_binds_each_control_at_most_once_per_layer() {
        for profile in &PROFILES {
            for list in [profile.base, profile.layer] {
                let mut seen = HashSet::new();
                for binding in list {
                    assert!(
                        seen.insert(binding.control),
                        "{} binds {:?} twice",
                        profile.name,
                        binding.control
                    );
                }
            }
        }
    }
}
