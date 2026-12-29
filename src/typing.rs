//! Writing in the panel with the computer's keyboard: the text of each conversation, what the
//! keys of the panel's window say, and the shortcut that opens it ready to write.
//!
//! The window draws and edits the text; the thread of the pad, which has the panel, decides what
//! to do with it. They meet here.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::floating::Spot;
use crate::input::Control;

/// What was done with the keyboard, or with the mouse on the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The shortcut, in any app.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Call,
    /// Its key was let go.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Release,
    /// Esc, in any app, while there is something of ours to close with it.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Escape,
    /// To write here.
    Start,
    /// What a button of the pad does.
    Press(Control),
    Click(Spot),
    Send,
    /// To say it to somebody else.
    Next,
    /// The keyboard goes back to the app that had it.
    Leave,
    /// Another app took it.
    Lost,
}

static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());
/// What is written and not sent yet, by whom it is for. It stays while PadLab is open.
static DRAFTS: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
/// The last one sent, in case it could not be.
static SENT: Mutex<Option<(String, String)>> = Mutex::new(None);
/// What the prompt of a session had, by the command that opens it, until the box is free.
static ASIDE: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
/// The mouse is over the panel, so a click is for it and not for what is behind.
static HOVER: AtomicBool = AtomicBool::new(false);
/// Enter is down.
static ENTER: AtomicBool = AtomicBool::new(false);

pub fn push(event: Event) {
    let mut events = EVENTS.lock().unwrap_or_else(PoisonError::into_inner);
    events.push(event);
}

/// What the shortcut is called now, for what is drawn far from the settings.
static CALLED: Mutex<String> = Mutex::new(String::new());

pub fn called(shortcut: &Shortcut) {
    let label = shortcut.label();
    let mut called = CALLED.lock().unwrap_or_else(PoisonError::into_inner);
    if *called != label {
        *called = label;
    }
}

pub fn shortcut() -> String {
    let called = CALLED.lock().unwrap_or_else(PoisonError::into_inner);
    called.clone()
}

/// An order is being given with the keyboard.
static BY_KEYS: AtomicBool = AtomicBool::new(false);
static WANTS_ESCAPE: AtomicBool = AtomicBool::new(false);

/// What the keyboard has at hand now: an order of its own, and Esc.
pub fn holds(by_keys: bool, escape: bool) {
    let keys = BY_KEYS.swap(by_keys, Ordering::Relaxed) != by_keys;
    if WANTS_ESCAPE.swap(escape, Ordering::Relaxed) != escape || keys {
        crate::pace::wake();
    }
}

pub fn by_keys() -> bool {
    BY_KEYS.load(Ordering::Relaxed)
}

pub fn wants_escape() -> bool {
    WANTS_ESCAPE.load(Ordering::Relaxed)
}

/// What the key of the shortcut did: a tap, or held to talk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stroke {
    Tap,
    Hold,
    /// After holding it.
    End,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Held {
    since: Option<Instant>,
    long: bool,
}

impl Held {
    /// How long it is down to be more than a tap.
    pub const LONG: Duration = Duration::from_millis(260);

    /// `down` and `up`: what it did since the last time.
    pub fn step(&mut self, down: bool, up: bool, now: Instant) -> Option<Stroke> {
        if down && self.since.is_none() {
            (self.since, self.long) = (Some(now), false);
        } else if down {
            // It was let go without anybody telling.
            return self.end();
        }
        if up {
            return self.end();
        }
        let since = self.since.filter(|_| !self.long)?;
        self.long = now.duration_since(since) >= Self::LONG;
        self.long.then_some(Stroke::Hold)
    }

    fn end(&mut self) -> Option<Stroke> {
        self.since.take()?;
        Some(if std::mem::take(&mut self.long) {
            Stroke::End
        } else {
            Stroke::Tap
        })
    }
}

pub fn take() -> Vec<Event> {
    std::mem::take(&mut *EVENTS.lock().unwrap_or_else(PoisonError::into_inner))
}

fn drafts<T>(with: impl FnOnce(&mut BTreeMap<String, String>) -> T) -> T {
    with(&mut DRAFTS.lock().unwrap_or_else(PoisonError::into_inner))
}

pub fn text(to: &str) -> String {
    drafts(|d| d.get(to).cloned().unwrap_or_default())
}

pub fn set(to: &str, text: String) {
    drafts(|d| {
        if text.is_empty() {
            d.remove(to);
        } else {
            d.insert(to.into(), text);
        }
    });
}

/// Adds what was said to what is written.
pub fn add(to: &str, words: &str) {
    let mut text = text(to);
    if !text.is_empty() && !text.ends_with(char::is_whitespace) {
        text.push(' ');
    }
    text.push_str(words.trim());
    set(to, text);
}

pub fn erase_word(to: &str) {
    let text = text(to);
    let kept = text.trim_end();
    let end = kept.rfind(char::is_whitespace).map_or(0, |at| {
        at + kept[at..].chars().next().map_or(0, char::len_utf8)
    });
    set(to, kept[..end].into());
}

/// Takes it, to send it.
pub fn send(to: &str) -> String {
    let text = drafts(|d| d.remove(to)).unwrap_or_default();
    *SENT.lock().unwrap_or_else(PoisonError::into_inner) = Some((to.into(), text.clone()));
    text
}

/// It could not be sent: it is there again, unless there is something new.
pub fn came_back(to: &str) {
    let sent = SENT.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some((to, words)) = sent.filter(|(whom, _)| whom == to)
        && text(&to).is_empty()
    {
        set(&to, words);
    }
}

/// Keeps a draft that was in the prompt of a session, after any other of the same one.
#[cfg_attr(not(unix), allow(dead_code))]
pub fn set_aside(from: &str, draft: &str) {
    let mut aside = ASIDE.lock().unwrap_or_else(PoisonError::into_inner);
    let kept = aside.entry(from.into()).or_default();
    if !kept.is_empty() {
        kept.push('\n');
    }
    kept.push_str(draft);
}

/// Puts that draft in the box, if there is one and nothing is written. Returns whether it did.
pub fn bring(from: &str, to: &str) -> bool {
    let mut aside = ASIDE.lock().unwrap_or_else(PoisonError::into_inner);
    if !aside.contains_key(from) || !text(to).is_empty() {
        return false;
    }
    let draft = aside.remove(from).unwrap_or_default();
    set(to, draft);
    true
}

pub fn hovers() -> bool {
    HOVER.load(Ordering::Relaxed)
}

pub fn hover(on: bool) {
    if HOVER.swap(on, Ordering::Relaxed) != on {
        crate::pace::wake();
    }
}

pub fn enter_is_down() -> bool {
    ENTER.load(Ordering::Relaxed)
}

pub fn enter(down: bool) {
    ENTER.store(down, Ordering::Relaxed);
}

/// Keys that open the panel ready to write, in any app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub cmd: bool,
    /// Its name in [`crate::keymap::KEYS`].
    pub key: &'static str,
}

impl Default for Shortcut {
    fn default() -> Self {
        Self {
            ctrl: true,
            alt: true,
            shift: false,
            cmd: false,
            key: "space",
        }
    }
}

impl Shortcut {
    /// One that takes no key from writing: with Ctrl, Option or Command, or an F key.
    pub fn new(ctrl: bool, alt: bool, shift: bool, cmd: bool, key: &str) -> Option<Self> {
        let key = crate::keymap::KEYS.iter().find(|(name, ..)| *name == key)?;
        let key = key.0;
        let function = key.len() > 1 && key.starts_with('f');
        // Option alone writes other letters, and Command with a letter belongs to the apps.
        let free = ctrl || (alt && cmd) || (key == "space" && (alt || cmd)) || function;
        free.then_some(Self {
            ctrl,
            alt,
            shift,
            cmd,
            key,
        })
    }

    /// As it is in the settings file: `ctrl+alt+space`.
    pub fn id(&self) -> String {
        let mods = [
            (self.ctrl, "ctrl+"),
            (self.alt, "alt+"),
            (self.shift, "shift+"),
            (self.cmd, "cmd+"),
        ];
        let mods = mods.iter().filter(|(on, _)| *on);
        mods.map(|(_, name)| *name).collect::<String>() + self.key
    }

    pub fn from_id(id: &str) -> Option<Self> {
        let (mods, key) = id.rsplit_once('+').unwrap_or(("", id));
        let on = |name: &str| mods.split('+').any(|m| m == name);
        Self::new(on("ctrl"), on("alt"), on("shift"), on("cmd"), key)
    }

    /// As the menus of macOS write it: ⌃⌥Space.
    pub fn label(&self) -> String {
        let mods = [
            (self.ctrl, '⌃'),
            (self.alt, '⌥'),
            (self.shift, '⇧'),
            (self.cmd, '⌘'),
        ];
        let mods = mods.iter().filter(|(on, _)| *on);
        mods.map(|(_, sign)| *sign).collect::<String>() + &crate::keymap::key_label(self.key)
    }
}

#[cfg(target_os = "macos")]
pub use crate::typing_mac::{escape, listen, release, watch};

/// Listens to this shortcut in every app, or to none.
#[cfg(not(target_os = "macos"))]
pub fn listen(_: Option<&Shortcut>) -> bool {
    false
}

/// Has Esc in every app while it is wanted.
#[cfg(not(target_os = "macos"))]
pub fn escape(_: bool) {}

/// Whether the first letter written, in any app, is for the panel.
#[cfg(not(target_os = "macos"))]
pub fn watch(_: bool) {}

/// The panel has the keyboard: here are the letters written until then.
#[cfg(not(target_os = "macos"))]
pub fn release() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shortcut_is_tapped_or_held() {
        let now = Instant::now();
        let later = |ms| now + Duration::from_millis(ms);
        let mut key = Held::default();
        assert_eq!(key.step(false, true, now), None, "nothing was down");
        assert_eq!(key.step(true, false, now), None);
        assert_eq!(key.step(false, true, later(120)), Some(Stroke::Tap));
        assert_eq!(key.step(true, true, later(200)), Some(Stroke::Tap));
        assert_eq!(key.step(true, false, later(300)), None);
        assert_eq!(key.step(false, false, later(700)), Some(Stroke::Hold));
        assert_eq!(key.step(false, false, later(900)), None, "only once");
        assert_eq!(key.step(false, true, later(2000)), Some(Stroke::End));
        key.step(true, false, later(3000));
        key.step(false, false, later(4000));
        let lost = key.step(true, false, later(5000));
        assert_eq!(lost, Some(Stroke::End), "pressing it again ends it");
    }

    #[test]
    fn a_shortcut_is_saved_and_takes_no_letter() {
        let usual = Shortcut::default();
        assert_eq!(usual.id(), "ctrl+alt+space");
        assert_eq!(Shortcut::from_id(&usual.id()), Some(usual));
        for id in ["f5", "ctrl+shift+a", "alt+cmd+k", "cmd+space"] {
            assert_eq!(Shortcut::from_id(id).map(|s| s.id()).as_deref(), Some(id));
        }
        for id in [
            "a",
            "shift+a",
            "alt+a",
            "cmd+c",
            "space",
            "ctrl+nothing",
            "f",
        ] {
            assert_eq!(Shortcut::from_id(id), None, "{id}");
        }
    }

    #[test]
    fn what_is_written_waits_and_comes_back_if_it_was_not_sent() {
        let to = "test:drafts";
        add(to, "Hola ");
        add(to, "¿cómo vas?");
        assert_eq!(text(to), "Hola ¿cómo vas?");
        erase_word(to);
        assert_eq!(text(to), "Hola ¿cómo ");
        assert_eq!(send(to), "Hola ¿cómo ");
        assert_eq!(text(to), "");
        came_back("test:another");
        assert_eq!(text(to), "", "it was not that one");
        add(to, "Hola");
        send(to);
        came_back(to);
        assert_eq!(text(to), "Hola");
        erase_word(to);
        assert_eq!(text(to), "");
    }

    #[test]
    fn a_draft_waits_until_the_box_is_free() {
        let (from, to) = ("test:attach", "test:box");
        assert!(!bring(from, to));
        set_aside(from, "one");
        set_aside(from, "two");
        add(to, "Hola");
        assert!(!bring(from, to));
        assert_eq!(send(to), "Hola");
        assert!(bring(from, to));
        assert_eq!(text(to), "one\ntwo");
        assert!(!bring(from, to), "only once");
        set(to, String::new());
    }
}
