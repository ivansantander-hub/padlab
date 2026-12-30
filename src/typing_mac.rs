//! The keyboard for the panel on macOS: a shortcut that works in every app, and the first letter
//! written with the panel in the hand.
//!
//! The letters go to the app in front, so while the panel is open, has the pad and has something
//! to write in, an event tap keeps them. It is off the rest of the time, and it never sees what
//! goes in a password field. Once the panel's window has the keyboard, it gets them back.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

use super::typing::{Event, Shortcut, push};

type Ref = *mut c_void;

#[repr(C)]
struct EventType {
    class: u32,
    kind: u32,
}

#[repr(C)]
struct HotKeyId {
    signature: u32,
    id: u32,
}

/// `kEventClassKeyboard` («keyb») and `kEventHotKeyPressed`.
const KEYBOARD: u32 = 0x6b65_7962;
const HOT_KEY_PRESSED: u32 = 5;
/// `kEventHotKeyReleased`.
const HOT_KEY_RELEASED: u32 = 6;
/// `kEventParamDirectObject` («----») and `typeEventHotKeyID` («hkid»).
const DIRECT_OBJECT: u32 = 0x2d2d_2d2d;
const HOT_KEY_ID: u32 = 0x686b_6964;
/// Which of ours it is.
const SHORTCUT: u32 = 1;
const ESCAPE: u32 = 2;
/// Carbon's own bits of the modifiers.
const CMD: u32 = 1 << 8;
const SHIFT: u32 = 1 << 9;
const OPTION: u32 = 1 << 11;
const CONTROL: u32 = 1 << 12;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> Ref;
    fn InstallEventHandler(
        target: Ref,
        handler: extern "C" fn(Ref, Ref, Ref) -> i32,
        count: usize,
        kinds: *const EventType,
        data: Ref,
        out: *mut Ref,
    ) -> i32;
    fn RegisterEventHotKey(
        code: u32,
        modifiers: u32,
        id: HotKeyId,
        target: Ref,
        options: u32,
        out: *mut Ref,
    ) -> i32;
    fn UnregisterEventHotKey(key: Ref) -> i32;
    fn GetEventKind(event: Ref) -> u32;
    fn GetEventParameter(
        event: Ref,
        name: u32,
        kind: u32,
        out_kind: *mut u32,
        size: usize,
        out_size: *mut usize,
        out: *mut c_void,
    ) -> i32;
}

extern "C" fn on_hot_key(_next: Ref, event: Ref, _data: Ref) -> i32 {
    let mut key = HotKeyId {
        signature: 0,
        id: 0,
    };
    // SAFETY: documented Carbon calls on the event it just gave us, with room for the id.
    let kind = unsafe {
        GetEventParameter(
            event,
            DIRECT_OBJECT,
            HOT_KEY_ID,
            std::ptr::null_mut(),
            size_of::<HotKeyId>(),
            std::ptr::null_mut(),
            (&raw mut key).cast(),
        );
        GetEventKind(event)
    };
    match (key.id, kind) {
        (SHORTCUT, HOT_KEY_PRESSED) => push(Event::Call),
        (SHORTCUT, HOT_KEY_RELEASED) => push(Event::Release),
        (ESCAPE, HOT_KEY_PRESSED) => push(Event::Escape),
        _ => {}
    }
    0
}

/// Hears about our keys. On the main thread.
fn handle() {
    static HANDLER: Once = Once::new();
    HANDLER.call_once(|| {
        let kinds = [HOT_KEY_PRESSED, HOT_KEY_RELEASED].map(|kind| EventType {
            class: KEYBOARD,
            kind,
        });
        let mut out = std::ptr::null_mut();
        // SAFETY: a documented Carbon call; the handler lives as long as the app.
        unsafe {
            InstallEventHandler(
                GetApplicationEventTarget(),
                on_hot_key,
                kinds.len(),
                kinds.as_ptr(),
                std::ptr::null_mut(),
                &raw mut out,
            );
        }
    });
}

/// A key for us in every app, or null.
fn register(code: u16, modifiers: u32, id: u32) -> Ref {
    handle();
    let id = HotKeyId {
        signature: 0x5061_644c, // «PadL»
        id,
    };
    let mut key = std::ptr::null_mut();
    // SAFETY: a documented Carbon call, on the main thread.
    let status = unsafe {
        RegisterEventHotKey(
            u32::from(code),
            modifiers,
            id,
            GetApplicationEventTarget(),
            0,
            &raw mut key,
        )
    };
    if status == 0 {
        key
    } else {
        std::ptr::null_mut()
    }
}

/// Has Esc in every app while it is wanted, and only then. Call it on the main thread.
pub fn escape(wanted: bool) {
    const CODE: u16 = 53;
    static KEY: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    let key = KEY.load(Ordering::Relaxed);
    if wanted && key.is_null() {
        KEY.store(register(CODE, 0, ESCAPE), Ordering::Relaxed);
    } else if !wanted && !key.is_null() {
        KEY.store(std::ptr::null_mut(), Ordering::Relaxed);
        // SAFETY: it was registered here, and it is let go once.
        unsafe { UnregisterEventHotKey(key) };
    }
}

static REGISTERED: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// Listens to this shortcut in every app, or to none. Whether it could: another app may have it.
/// Call it on the main thread.
pub fn listen(shortcut: Option<&Shortcut>) -> bool {
    let before = REGISTERED.swap(std::ptr::null_mut(), Ordering::Relaxed);
    if !before.is_null() {
        // SAFETY: what is unregistered was registered here.
        unsafe { UnregisterEventHotKey(before) };
    }
    let Some(shortcut) = shortcut else {
        return true;
    };
    let code = crate::keymap::KEYS
        .iter()
        .find(|(name, ..)| *name == shortcut.key);
    let Some((_, _, code)) = code else {
        return false;
    };
    let modifiers = [
        (shortcut.cmd, CMD),
        (shortcut.shift, SHIFT),
        (shortcut.alt, OPTION),
        (shortcut.ctrl, CONTROL),
    ];
    let modifiers = modifiers.iter().filter(|(on, _)| *on).map(|(_, bit)| bit);
    let key = register(*code, modifiers.sum(), SHORTCUT);
    REGISTERED.store(key, Ordering::Relaxed);
    !key.is_null()
}

const SESSION_TAP: u32 = 1;
const HEAD_INSERT: u32 = 0;
const ACTIVE: u32 = 0;
const KEY_DOWN: u32 = 10;
/// `kCGEventSourceUnixProcessID`: who posted the event, 0 for a real key.
const SOURCE_PID: u32 = 41;
const CONTROL_FLAG: u64 = 1 << 18;
const COMMAND_FLAG: u64 = 1 << 20;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events: u64,
        callback: extern "C" fn(Ref, u32, Ref, Ref) -> Ref,
        data: Ref,
    ) -> Ref;
    fn CGEventTapEnable(tap: Ref, enable: bool);
    fn CGEventGetIntegerValueField(event: Ref, field: u32) -> i64;
    fn CGEventGetFlags(event: Ref) -> u64;
    fn CGEventKeyboardGetUnicodeString(event: Ref, most: usize, long: *mut usize, text: *mut u16);
    fn CGEventCreateCopy(event: Ref) -> Ref;
    fn CGEventPost(tap: u32, event: Ref);
    fn CGEventPostToPid(pid: i32, event: Ref);
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFMachPortCreateRunLoopSource(allocator: *const c_void, port: Ref, order: isize) -> Ref;
    fn CFRunLoopGetCurrent() -> Ref;
    fn CFRunLoopAddSource(run_loop: Ref, source: Ref, mode: *const c_void);
    fn CFRunLoopRun();
    fn CFRelease(object: *const c_void);
    static kCFRunLoopCommonModes: *const c_void;
}

/// A key that was kept: an event of our own, released with [`give`].
struct Kept(Ref);

// SAFETY: a copied CGEvent belongs to nobody else, and is used by one thread at a time.
unsafe impl Send for Kept {}

static TAP: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static WATCHES: AtomicBool = AtomicBool::new(false);
static KEPT: Mutex<Vec<Kept>> = Mutex::new(Vec::new());
/// How long the panel has to take the keyboard before the letters go where they were going.
const PATIENCE: Duration = Duration::from_millis(1500);
static SINCE: Mutex<Option<Instant>> = Mutex::new(None);

fn kept() -> std::sync::MutexGuard<'static, Vec<Kept>> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether a key writes something. An accent that waits for its letter writes nothing yet.
fn writes(text: &[u16], first: bool) -> bool {
    match text.first() {
        None => true,
        // Space alone is more often to scroll or to play.
        Some(32) => !first,
        // Enter, Esc and the arrows are not letters.
        Some(c) => *c > 32 && *c != 127 && !(0xF700..=0xF8FF).contains(c),
    }
}

extern "C" fn on_key(_proxy: Ref, kind: u32, event: Ref, _data: Ref) -> Ref {
    if kind != KEY_DOWN {
        // macOS turned it off for being slow.
        if WATCHES.load(Ordering::Relaxed) {
            // SAFETY: the tap this callback belongs to.
            unsafe { CGEventTapEnable(TAP.load(Ordering::Relaxed), true) };
        }
        return event;
    }
    // SAFETY: a live event handed to the callback; the buffer holds what it is asked for.
    unsafe {
        let real = CGEventGetIntegerValueField(event, SOURCE_PID) == 0;
        let command = CGEventGetFlags(event) & (CONTROL_FLAG | COMMAND_FLAG) != 0;
        if !real || command || !WATCHES.load(Ordering::Relaxed) {
            return event;
        }
        let mut text = [0_u16; 4];
        let mut long = 0;
        CGEventKeyboardGetUnicodeString(event, text.len(), &raw mut long, text.as_mut_ptr());
        let mut keys = kept();
        let first = keys.is_empty();
        if !writes(&text[..long.min(text.len())], first) && first {
            return event;
        }
        keys.push(Kept(CGEventCreateCopy(event)));
        if first {
            *SINCE.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
            push(Event::Start);
        }
    }
    std::ptr::null_mut()
}

fn run() {
    // SAFETY: documented Quartz and Core Foundation calls; the tap and its source live for the
    // rest of the process.
    unsafe {
        let tap = CGEventTapCreate(
            SESSION_TAP,
            HEAD_INSERT,
            ACTIVE,
            1 << KEY_DOWN,
            on_key,
            std::ptr::null_mut(),
        );
        if tap.is_null() {
            return;
        }
        CGEventTapEnable(tap, WATCHES.load(Ordering::Relaxed));
        TAP.store(tap, Ordering::Relaxed);
        let source = CFMachPortCreateRunLoopSource(std::ptr::null(), tap, 0);
        if source.is_null() {
            return;
        }
        CFRunLoopAddSource(CFRunLoopGetCurrent(), source, kCFRunLoopCommonModes);
        CFRunLoopRun();
    }
}

/// Whether the first letter written, in any app, is for the panel.
pub fn watch(on: bool) {
    static STARTED: Once = Once::new();
    let waits = !kept().is_empty();
    if waits {
        // Until the panel has the keyboard, or it is clear that it will not.
        let since = *SINCE.lock().unwrap_or_else(PoisonError::into_inner);
        if since.is_some_and(|at| at.elapsed() < PATIENCE) {
            return;
        }
    }
    let on = on && !waits;
    if WATCHES.swap(on, Ordering::Relaxed) == on && !waits {
        return;
    }
    if on {
        STARTED.call_once(|| {
            std::thread::Builder::new()
                .name("typing".into())
                .spawn(run)
                .ok();
        });
    }
    let tap = TAP.load(Ordering::Relaxed);
    if !tap.is_null() {
        // SAFETY: a tap that lives for the rest of the process.
        unsafe { CGEventTapEnable(tap, on) };
    }
    if waits {
        give(None);
    }
}

/// Gives back the letters that were kept: to this process, or to the app in front.
fn give(pid: Option<i32>) {
    for Kept(event) in kept().drain(..) {
        // SAFETY: an event of our own, released once.
        unsafe {
            match pid {
                Some(pid) => CGEventPostToPid(pid, event),
                None => CGEventPost(SESSION_TAP, event),
            }
            CFRelease(event);
        }
    }
}

/// The panel has the keyboard: here are the letters written until then.
pub fn release() {
    if kept().is_empty() {
        return;
    }
    // What is written from now on comes by itself.
    WATCHES.store(false, Ordering::Relaxed);
    let tap = TAP.load(Ordering::Relaxed);
    if !tap.is_null() {
        // SAFETY: a tap that lives for the rest of the process.
        unsafe { CGEventTapEnable(tap, false) };
    }
    give(i32::try_from(std::process::id()).ok());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_letters_start_a_message() {
        let of = |text: &str| text.encode_utf16().collect::<Vec<_>>();
        for text in ["a", "Ñ", "/", "¿", "7"] {
            assert!(writes(&of(text), true), "{text}");
        }
        assert!(writes(&[], true), "an accent before its letter");
        for text in [" ", "\r", "\u{1b}", "\t", "\u{7f}", "\u{f700}"] {
            assert!(!writes(&of(text), true), "{text:?}");
        }
        assert!(writes(&of(" "), false));
    }
}
