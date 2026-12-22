//! How much you use the keyboard, the trackpad, the mouse, the pad and your voice each day, and
//! how that changes over the weeks — the usage tab.
//!
//! - Only physical input counts: what PadLab itself types or moves for the pad is filtered out,
//!   so the pad never shows up as keyboard or mouse.
//! - Nothing of what you type is kept: only how many keys and clicks, per day and per app.
//! - Time is active time: each input counts until the next one, but at most [`LINGER`] seconds,
//!   so a brief touch of the trackpad while you read or sit in a call is a few seconds, not
//!   minutes. Pauses longer than that belong to no device.
//! - Hand switches: each move of the hand between the keyboard and a pointer (trackpad or mouse)
//!   costs about 0.4 s (KLM's homing). Fewer per hour means the pad is saving work.
//! - Time saved is an estimate with the Keystroke-Level Model: what the action would cost with
//!   keyboard and mouse minus a pad press.
//!
//! Time with PadLab's own window in front is not counted (that is testing, not daily use).
//!
//! Saved to `activity.json` next to the other settings, one entry per day.

// Most of this module feeds the macOS backend; elsewhere it only builds (portable stubs).
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::keymap::Act;

/// PadLab's own bundle id: time in its window is not counted.
const OWN_BUNDLE: &str = "local.padlab";
/// The most one input counts for, in seconds (the pause after it, up to the next input).
pub const LINGER: f64 = 10.0;
/// Days kept.
const KEEP_DAYS: usize = 400;
/// The first days with real use set the baseline the progress is measured against.
pub const BASELINE_DAYS: usize = 7;
/// A day counts for the baseline and the trends with at least this much use, in seconds.
pub const MIN_DAY: f64 = 15.0 * 60.0;

/// KLM keystroke (an average skilled typist), in seconds; a pad button press costs the same.
const K: f64 = 0.28;
/// KLM homing (hand between devices), point with a mouse, and a button press and release.
const H: f64 = 0.4;
const P: f64 = 1.1;
const BB: f64 = 0.2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Device {
    Keyboard,
    Trackpad,
    Mouse,
    Pad,
    Voice,
}

impl Device {
    pub const ALL: [Device; 5] = [
        Device::Keyboard,
        Device::Trackpad,
        Device::Mouse,
        Device::Pad,
        Device::Voice,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    /// The device's name in the interface language.
    pub fn label(self) -> &'static str {
        match self {
            Device::Keyboard => t!("activity.device_keyboard"),
            Device::Trackpad => t!("activity.device_trackpad"),
            Device::Mouse => t!("activity.device_mouse"),
            Device::Pad => t!("activity.device_pad"),
            Device::Voice => t!("activity.device_voice"),
        }
    }

    /// Keyboard or pointer: the two places a hand goes back and forth between.
    const fn hand(self) -> Option<bool> {
        match self {
            Device::Keyboard => Some(true),
            Device::Trackpad | Device::Mouse => Some(false),
            Device::Pad | Device::Voice => None,
        }
    }
}

/// One day of use.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Day {
    /// Active seconds per device, in [`Device::ALL`] order.
    pub seconds: [f64; 5],
    pub keys: u64,
    pub clicks: u64,
    pub switches: u64,
    /// Estimated seconds the pad saved.
    pub saved: f64,
    /// How many times each pad action ran, by its label.
    #[serde(default)]
    pub actions: BTreeMap<String, u64>,
    /// Active seconds per device in each app, by bundle id.
    #[serde(default)]
    pub apps: BTreeMap<String, [f64; 5]>,
}

impl Day {
    pub fn total(&self) -> f64 {
        self.seconds.iter().sum()
    }

    /// Adds another day (or period) to this one.
    pub fn add(&mut self, other: &Day) {
        for (a, b) in self.seconds.iter_mut().zip(other.seconds) {
            *a += b;
        }
        self.keys += other.keys;
        self.clicks += other.clicks;
        self.switches += other.switches;
        self.saved += other.saved;
        for (label, n) in &other.actions {
            *self.actions.entry(label.clone()).or_default() += n;
        }
        for (bundle, seconds) in &other.apps {
            let mine = self.apps.entry(bundle.clone()).or_default();
            for (a, b) in mine.iter_mut().zip(seconds) {
                *a += b;
            }
        }
    }

    /// Share of the active time with this device, 0–1.
    pub fn share(&self, device: Device) -> f64 {
        let total = self.total();
        if total > 0.0 {
            self.seconds[device.index()] / total
        } else {
            0.0
        }
    }

    /// Hand switches per active hour.
    pub fn switches_per_hour(&self) -> Option<f64> {
        let hours = self.total() / 3600.0;
        (hours > 0.05).then(|| self.switches as f64 / hours)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Store {
    version: u32,
    /// How input was being read at the last save (to diagnose a missing permission).
    #[serde(default)]
    source: String,
    /// By local date, `YYYY-MM-DD`.
    pub days: BTreeMap<String, Day>,
}

impl Store {
    fn day(&mut self, date: String) -> &mut Day {
        self.days.entry(date).or_default()
    }

    fn trim(&mut self) {
        while self.days.len() > KEEP_DAYS {
            let Some(first) = self.days.keys().next().cloned() else {
                break;
            };
            self.days.remove(&first);
        }
    }

    /// The days that set the baseline: the first [`BASELINE_DAYS`] with real use. `None` until
    /// there are that many.
    pub fn baseline(&self) -> Option<Day> {
        let days: Vec<&Day> = self
            .days
            .values()
            .filter(|d| d.total() >= MIN_DAY)
            .take(BASELINE_DAYS)
            .collect();
        (days.len() == BASELINE_DAYS).then(|| {
            let mut sum = Day::default();
            for day in days {
                sum.add(day);
            }
            sum
        })
    }

    /// The last day of the baseline, to mark it on the chart.
    pub fn baseline_end(&self) -> Option<&str> {
        self.days
            .iter()
            .filter(|(_, d)| d.total() >= MIN_DAY)
            .nth(BASELINE_DAYS - 1)
            .map(|(date, _)| date.as_str())
    }

    /// The days from `from` to `to` (dates, inclusive) added up.
    pub fn sum(&self, from: &str, to: &str) -> Day {
        let mut sum = Day::default();
        for (_, day) in self.days.range(from.to_string()..=to.to_string()) {
            sum.add(day);
        }
        sum
    }
}

/// What arrived from the devices since the last tick.
#[derive(Clone, Debug, Default)]
pub struct Pulses {
    /// First and last input of each device in the tick (Unix seconds).
    pub first: [Option<f64>; 5],
    pub last: [Option<f64>; 5],
    pub keys: u64,
    pub clicks: u64,
}

impl Pulses {
    pub fn hit(&mut self, device: Device, at: f64) {
        let i = device.index();
        self.first[i] = Some(self.first[i].map_or(at, |t| t.min(at)));
        self.last[i] = Some(self.last[i].map_or(at, |t| t.max(at)));
    }

    /// The inputs of the tick in time order (each device's first and last).
    fn events(&self) -> Vec<(f64, Device)> {
        let mut events = Vec::new();
        for device in Device::ALL {
            let i = device.index();
            if let Some(first) = self.first[i] {
                events.push((first, device));
            }
            if let Some(last) = self.last[i].filter(|l| Some(*l) != self.first[i]) {
                events.push((last, device));
            }
        }
        events.sort_by(|a, b| a.0.total_cmp(&b.0));
        events
    }
}

/// How long voice counts without touching anything, in seconds: past that, it is a microphone
/// left open rather than somebody talking.
const VOICE_ALONE: f64 = 300.0;

/// The app in front while the screen is locked.
const LOCKED: &str = "com.apple.loginwindow";

/// Turns ticks of input into active time and hand switches.
#[derive(Clone, Debug, Default)]
pub struct Tracker {
    /// The last input and its device.
    last: Option<(f64, Device)>,
    /// Where the hand was last: keyboard (`true`) or pointer.
    hand: Option<bool>,
    /// The last thing touched, or since when voice goes on without it.
    touched: Option<f64>,
}

impl Tracker {
    /// Accounts the inputs of one tick into `day`; `voice` spans the whole tick (`start..end`),
    /// and the time goes to the `app` in front too.
    pub fn tick(
        &mut self,
        pulses: &Pulses,
        voice: bool,
        (start, end): (f64, f64),
        app: &str,
        day: &mut Day,
    ) {
        let mut events = pulses.events();
        if let Some((at, _)) = events.last() {
            self.touched = Some(*at);
        } else if !voice {
            self.touched = None;
        }
        if voice && start - *self.touched.get_or_insert(start) < VOICE_ALONE {
            events.push((start, Device::Voice));
            events.push((end, Device::Voice));
            events.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        for (at, device) in events {
            if let Some((before, previous)) = self.last {
                let gap = (at - before).min(LINGER);
                if gap > 0.0 {
                    day.seconds[previous.index()] += gap;
                    if !app.is_empty() {
                        day.apps.entry(app.to_string()).or_default()[previous.index()] += gap;
                    }
                }
            }
            if self.last.is_none_or(|(before, _)| at >= before) {
                self.last = Some((at, device));
            }
            if let Some(hand) = device.hand() {
                if self.hand.is_some_and(|h| h != hand) {
                    day.switches += 1;
                }
                self.hand = Some(hand);
            }
        }
        day.keys += pulses.keys;
        day.clicks += pulses.clicks;
    }
}

/// Estimated seconds a pad action saves (Keystroke-Level Model): what it costs with keyboard
/// and mouse minus one pad press.
pub fn saving(act: &Act) -> f64 {
    let keys = |n: usize| (n as f64 - 1.0).max(0.0) * K;
    match act {
        Act::Key { mods, .. } => keys(mods.len() + 1),
        Act::Seq { keys: list } => keys(list.len()),
        Act::Text { text, enter } => keys(text.chars().count() + usize::from(*enter)),
        Act::AppSwitch | Act::WindowCycle => keys(2),
        Act::Dictation | Act::VoiceControl => keys(3),
        Act::Screenshot => keys(4),
        Act::Click { .. } | Act::VoiceToggle | Act::JumpMode => 0.0,
    }
}

/// Going to an app or a tab with the switcher instead of reaching for the mouse: home, point,
/// click, against holding LB and pressing A.
pub const SWITCHER_SAVING: f64 = H + P + BB - (0.25 + 2.0 * K);

pub fn unix_now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// The local date of a moment, `YYYY-MM-DD`.
pub fn date(at: f64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_opt(at as i64, 0)
        .single()
        .map_or_else(String::new, |t| t.format("%Y-%m-%d").to_string())
}

/// The date `days` before `date`.
pub fn days_before(date: &str, days: i64) -> String {
    chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .map(|d| {
            (d - chrono::Duration::days(days))
                .format("%Y-%m-%d")
                .to_string()
        })
        .unwrap_or_default()
}

/// A dictation started from the pad (X, macOS Dictation). macOS does not say when it ends, and it
/// stops recording while you are silent, so X only says that one may be going on: the time that
/// counts is the one macOS spends recording.
#[derive(Debug, Default)]
pub struct Dictation {
    /// When X was pressed or it last recorded.
    last: Option<f64>,
}

/// How long a dictation may go without recording before it is over, in seconds.
const DICTATION_PAUSE: f64 = 20.0;

impl Dictation {
    /// X was pressed: a dictation starts, or ends and stops recording by itself.
    pub const fn pressed(&mut self, now: f64) {
        self.last = Some(now);
    }

    pub const fn active(&self) -> bool {
        self.last.is_some()
    }

    /// Whether this tick is voice, given whether macOS is recording.
    pub fn step(&mut self, now: f64, recording: bool) -> bool {
        let Some(last) = self.last else {
            return false;
        };
        if recording {
            self.last = Some(now);
        } else if now - last > DICTATION_PAUSE {
            self.last = None;
        }
        recording
    }
}

// ---- Live state, fed by the input listener, the pad loop and the switcher ----

static PULSES: LazyLock<Mutex<Pulses>> = LazyLock::new(Mutex::default);
static VOICE: AtomicBool = AtomicBool::new(false);
static DICTATION: Mutex<Dictation> = Mutex::new(Dictation { last: None });
/// When the pad was last used (Unix seconds, as bits).
static LAST_PAD: AtomicU64 = AtomicU64::new(0);

/// Whether the pad (and so PadLab's own keys and mouse moves) has been quiet for a moment.
fn pad_quiet(now: f64) -> bool {
    !VOICE.load(Ordering::Relaxed) && now - f64::from_bits(LAST_PAD.load(Ordering::Relaxed)) > 1.5
}
/// The app in front, by bundle id.
static FRONT: Mutex<String> = Mutex::new(String::new());

struct Shared {
    store: Store,
    /// How the keyboard and pointer are read right now.
    source: Source,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Not started yet.
    Off,
    /// Physical devices, through a listen-only event tap (Input Monitoring).
    Devices,
    /// Without the permission: macOS's time since the last key or mouse event, while the pad
    /// is quiet. Trackpad and mouse are not told apart.
    Approximate,
}

static SHARED: LazyLock<Mutex<Shared>> = LazyLock::new(|| {
    Mutex::new(Shared {
        store: load(),
        source: Source::Off,
    })
});

fn file() -> Option<std::path::PathBuf> {
    crate::controller::settings_dir().map(|d| d.join("activity.json"))
}

fn load() -> Store {
    file()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save(store: &Store) {
    if let (Some(path), Ok(text)) = (file(), serde_json::to_string(store)) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, text + "\n").is_ok() {
            let _ = std::fs::rename(tmp, path);
        }
    }
}

/// An input from a device, now.
pub fn hit(device: Device) {
    hit_at(device, unix_now());
}

pub fn hit_at(device: Device, at: f64) {
    if device == Device::Pad {
        LAST_PAD.store(at.to_bits(), Ordering::Relaxed);
    }
    if let Ok(mut p) = PULSES.lock() {
        p.hit(device, at);
    }
}

pub fn key_down() {
    if let Ok(mut p) = PULSES.lock() {
        p.keys += 1;
    }
}

pub fn click() {
    if let Ok(mut p) = PULSES.lock() {
        p.clicks += 1;
    }
}

/// Claude's voice is listening (Y) or not.
pub fn voice(on: bool) {
    VOICE.store(on, Ordering::Relaxed);
}

/// Whether a macOS Dictation started from the pad may be going on.
pub fn macos_dictates() -> bool {
    DICTATION.lock().is_ok_and(|d| d.active())
}

/// X toggled macOS Dictation.
pub fn dictation() {
    if let Ok(mut d) = DICTATION.lock() {
        d.pressed(unix_now());
    }
}

/// The app in front changed or was seen again.
pub fn front(bundle: &str) {
    if let Ok(mut f) = FRONT.lock()
        && *f != bundle
    {
        *f = bundle.to_string();
    }
}

/// Built-in pad actions, by the id stored in `activity.json`; older files stored their Spanish
/// labels, which are read as the same action.
const BUILT_IN_ACTIONS: [(&str, &str); 6] = [
    ("close", "Cerrar"),
    ("switcher", "Switcher"),
    // Newer than the English ids: no old label.
    ("claude_answer", "claude_answer"),
    ("claude_voice", "Voz de Claude"),
    ("jump_click", "Clic (modo salto)"),
    ("remove_session", "Eliminar sesión (Ctrl+X)"),
];

/// The stored id of a built-in action (its English id, also for an old Spanish label), or the
/// label itself for an action the user named.
pub fn action_id(stored: &str) -> &str {
    BUILT_IN_ACTIONS
        .iter()
        .find(|(id, legacy)| stored == *id || stored == *legacy)
        .map(|(id, _)| *id)
        .or_else(|| crate::keymap::shipped_label_id(stored))
        .unwrap_or(stored)
}

/// How an action recorded under `stored` is shown: built-in actions in the interface language,
/// the ones the user named as they were named.
pub fn action_name(stored: &str) -> &str {
    match action_id(stored) {
        "close" => t!("activity.action_close"),
        "switcher" => t!("activity.action_switcher"),
        "claude_voice" => t!("activity.action_claude_voice"),
        "claude_agent" => t!("activity.action_claude_agent"),
        "claude_answer" => t!("activity.action_claude_answer"),
        "jump_click" => t!("activity.action_jump_click"),
        "remove_session" => t!("controller.remove_session"),
        id => crate::keymap::shipped_label(id).unwrap_or(stored),
    }
}

/// A pad action ran; built-in actions are stored by their English id.
pub fn action(label: &str, saved: f64) {
    let today = date(unix_now());
    if let Ok(mut shared) = SHARED.lock() {
        let day = shared.store.day(today);
        *day.actions.entry(action_id(label).to_string()).or_default() += 1;
        day.saved += saved.max(0.0);
    }
}

/// A copy of everything recorded, and how input is being read.
pub fn snapshot() -> (Store, Source) {
    SHARED
        .lock()
        .map(|s| (s.store.clone(), s.source))
        .unwrap_or((Store::default(), Source::Off))
}

/// Today's line for the menu bar.
pub fn today_line() -> Option<String> {
    let today = date(unix_now());
    let shared = SHARED.lock().ok()?;
    let day = shared.store.days.get(&today)?;
    if day.total() < 60.0 {
        return None;
    }
    let mut line = t!(
        "activity.today_line",
        percent = format!("{:.0}", day.share(Device::Pad) * 100.0)
    );
    if let Some(rate) = day.switches_per_hour() {
        line.push_str(&t!("activity.today_switches", rate = format!("{rate:.0}")));
    }
    Some(line)
}

/// Starts listening and accounting, once.
pub fn start() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    capture::start();
    std::thread::Builder::new()
        .name("activity".into())
        .spawn(run)
        .ok();
}

fn run() {
    let mut tracker = Tracker::default();
    let mut previous = unix_now();
    let mut last_save = previous;
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let now = unix_now();
        let source = SHARED.lock().map(|s| s.source).unwrap_or(Source::Off);
        if source == Source::Approximate {
            capture::poll_idle(now);
        }
        let pulses = PULSES
            .lock()
            .map(|mut p| std::mem::take(&mut *p))
            .unwrap_or_default();
        let dictating = DICTATION.lock().is_ok_and(|mut d| {
            let mic = d.active() && capture::dictating();
            d.step(now, mic)
        });
        let voice = VOICE.load(Ordering::Relaxed) || dictating;
        let bundle = FRONT.lock().map(|f| f.clone()).unwrap_or_default();
        if let Ok(mut shared) = SHARED.lock() {
            if bundle == OWN_BUNDLE || bundle.is_empty() || bundle == LOCKED {
                // Time spent in PadLab itself (testing the pad, reading these stats) is not
                // daily use, and neither is a locked screen; keep following the devices but count nothing.
                tracker.tick(&pulses, voice, (previous, now), "", &mut Day::default());
            } else {
                let day = shared.store.day(date(now));
                tracker.tick(&pulses, voice, (previous, now), &bundle, day);
            }
            if now - last_save >= 60.0 {
                last_save = now;
                shared.store.source = format!("{:?}", shared.source);
                shared.store.trim();
                save(&shared.store);
            }
        }
        previous = now;
    }
}

fn set_source(source: Source) {
    if let Ok(mut shared) = SHARED.lock() {
        shared.source = source;
    }
}

/// Saves now (before quitting).
pub fn flush() {
    if let Ok(shared) = SHARED.lock() {
        save(&shared.store);
    }
}

/// Asks macOS for Input Monitoring (shows the system dialog or opens Settings).
pub fn request_permission() {
    capture::request();
}

#[cfg(target_os = "macos")]
#[path = "activity_mac.rs"]
mod capture;

#[cfg(not(target_os = "macos"))]
mod capture {
    pub fn start() {}
    pub fn poll_idle(_now: f64) {}
    pub fn permitted() -> bool {
        false
    }
    pub fn request() {}
    pub fn dictating() -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pulses(events: &[(f64, Device)]) -> Pulses {
        let mut p = Pulses::default();
        for (at, device) in events {
            p.hit(*device, *at);
        }
        p
    }

    #[test]
    fn the_pause_goes_to_the_device_used_last() {
        let mut t = Tracker::default();
        let mut day = Day::default();
        t.tick(
            &pulses(&[(0.5, Device::Trackpad)]),
            false,
            (0.0, 1.0),
            "a",
            &mut day,
        );
        // 6 s reading, then a key.
        t.tick(
            &pulses(&[(6.5, Device::Keyboard)]),
            false,
            (6.0, 7.0),
            "a",
            &mut day,
        );
        assert!((day.seconds[Device::Trackpad.index()] - 6.0).abs() < 1e-9);
        assert_eq!(day.seconds[Device::Keyboard.index()], 0.0);
        assert!((day.apps["a"][Device::Trackpad.index()] - 6.0).abs() < 1e-9);
        assert_eq!(day.switches, 1);
    }

    #[test]
    fn one_touch_counts_for_seconds_not_minutes() {
        let mut t = Tracker::default();
        let mut day = Day::default();
        t.tick(
            &pulses(&[(0.0, Device::Keyboard)]),
            false,
            (0.0, 1.0),
            "",
            &mut day,
        );
        t.tick(
            &pulses(&[(5.0, Device::Trackpad)]),
            false,
            (4.0, 5.0),
            "",
            &mut day,
        );
        // Three minutes reading or in a call after one touch of the trackpad.
        t.tick(
            &pulses(&[(185.0, Device::Keyboard)]),
            false,
            (184.0, 185.0),
            "",
            &mut day,
        );
        assert!((day.seconds[Device::Trackpad.index()] - LINGER).abs() < 1e-9);
        assert!((day.seconds[Device::Keyboard.index()] - 5.0).abs() < 1e-9);
    }

    #[test]
    fn the_pad_and_voice_do_not_count_as_hand_switches() {
        let mut t = Tracker::default();
        let mut day = Day::default();
        let ticks = [
            (Device::Keyboard, 1.0),
            (Device::Pad, 2.0),
            (Device::Keyboard, 3.0),
            (Device::Mouse, 4.0),
            (Device::Keyboard, 5.0),
        ];
        for (device, at) in ticks {
            t.tick(
                &pulses(&[(at, device)]),
                false,
                (at - 1.0, at),
                "",
                &mut day,
            );
        }
        assert_eq!(day.switches, 2);
        assert!((day.seconds[Device::Pad.index()] - 1.0).abs() < 1e-9);
    }

    #[test]
    fn dictation_counts_while_macos_records() {
        let mut d = Dictation::default();
        assert!(!d.step(0.0, true), "not started from the pad");
        d.pressed(0.0);
        assert!(!d.step(1.0, false), "waiting for the microphone");
        assert!(d.step(2.0, true));
        assert!(!d.step(8.0, false), "silent");
        assert!(d.step(15.0, true), "and talking again");
        assert!(!d.step(16.0 + DICTATION_PAUSE, false));
        assert!(!d.active(), "it is over");
        // The press that ends one leaves nothing counting.
        d.pressed(50.0);
        assert!(!d.step(51.0, false));
        assert!(!d.step(51.0 + DICTATION_PAUSE, false) && !d.active());
    }

    #[test]
    fn voice_spans_the_whole_tick() {
        let mut t = Tracker::default();
        let mut day = Day::default();
        for i in 0..10 {
            let at = f64::from(i);
            t.tick(&Pulses::default(), true, (at, at + 1.0), "", &mut day);
        }
        assert!((day.seconds[Device::Voice.index()] - 10.0).abs() < 1e-9);
    }

    #[test]
    fn a_microphone_left_open_is_not_voice() {
        let mut t = Tracker::default();
        let mut day = Day::default();
        let mut talk = |t: &mut Tracker, from: u32, to: u32| {
            for at in (from..to).map(f64::from) {
                t.tick(&Pulses::default(), true, (at, at + 1.0), "", &mut day);
            }
            day.seconds[Device::Voice.index()]
        };
        assert!((talk(&mut t, 0, 4000) - VOICE_ALONE).abs() < 1e-9);
        // Touching anything starts again.
        let press = pulses(&[(4000.5, Device::Pad)]);
        t.tick(&press, true, (4000.0, 4001.0), "", &mut Day::default());
        assert!((talk(&mut t, 4001, 4101) - VOICE_ALONE - 100.0).abs() < 1.0);
    }

    #[test]
    fn savings_follow_the_keystroke_level_model() {
        use crate::keymap::Mod;
        let paste = Act::Key {
            key: "v".into(),
            mods: vec![Mod::Primary],
        };
        assert!((saving(&paste) - K).abs() < 1e-9);
        let enter = Act::Key {
            key: "return".into(),
            mods: vec![],
        };
        assert_eq!(saving(&enter), 0.0);
        const { assert!(SWITCHER_SAVING > 0.5) };
    }

    #[test]
    fn the_baseline_waits_for_seven_real_days() {
        let mut store = Store::default();
        for i in 1..=6 {
            store.days.insert(
                format!("2026-12-0{i}"),
                Day {
                    seconds: [3600.0, 0.0, 0.0, 600.0, 0.0],
                    ..Day::default()
                },
            );
        }
        // A day with barely any use does not count.
        store.days.insert("2026-12-07".into(), Day::default());
        assert!(store.baseline().is_none());
        store.days.insert(
            "2026-12-08".into(),
            Day {
                seconds: [3600.0, 0.0, 0.0, 600.0, 0.0],
                ..Day::default()
            },
        );
        let base = store.baseline().expect("seven days");
        assert!((base.share(Device::Pad) - 600.0 / 4200.0).abs() < 1e-9);
        assert_eq!(store.baseline_end(), Some("2026-12-08"));
    }

    #[test]
    fn old_spanish_action_labels_read_as_the_built_in_ids() {
        assert_eq!(action_id("Cerrar"), "close");
        assert_eq!(action_id("close"), "close");
        assert_eq!(action_id("Clic (modo salto)"), "jump_click");
        assert_eq!(action_id("Mi atajo"), "Mi atajo");
        assert_eq!(action_name("Voz de Claude"), action_name("claude_voice"));
        assert_eq!(action_name("Mi atajo"), "Mi atajo");
        // Shipped key-map labels counted by their Spanish text before are the same action.
        assert_eq!(action_id("Flecha arriba"), "arrow_up");
        assert_eq!(action_name("arrow_up"), "Flecha arriba");
        assert_eq!(action_id("Eliminar sesión (Ctrl+X)"), "remove_session");
    }

    #[test]
    fn dates_go_back_across_months() {
        assert_eq!(days_before("2026-12-03", 6), "2026-11-27");
    }
}
