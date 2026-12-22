//! macOS input capture for [`super`]: a listen-only event tap that sees the physical keyboard
//! and pointer and drops what PadLab itself posts (its process id is on every event it makes).
//!
//! Trackpad or mouse: macOS does not say which device moved the pointer, so the devices plugged
//! in decide it (only a trackpad, as on a MacBook, or only a mouse); with both, pointer input
//! right after a trackpad touch (a gesture event) is the trackpad's.
//!
//! Without Input Monitoring the tap cannot be made; then the time since the last key or mouse
//! event is read every second instead, ignored while the pad is in use (what PadLab posts would
//! count too), and retried every half minute in case the permission arrives.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};
use std::time::Duration;

use super::{Device, Source};

type CFMachPortRef = *mut c_void;
type CGEventRef = *mut c_void;

const SESSION_TAP: u32 = 1;
const HEAD_INSERT: u32 = 0;
const LISTEN_ONLY: u32 = 1;

const LEFT_DOWN: u32 = 1;
const RIGHT_DOWN: u32 = 3;
const MOVED: u32 = 5;
/// `kCGMouseEventDeltaX` / `kCGMouseEventDeltaY`.
const DELTA_X: u32 = 4;
const DELTA_Y: u32 = 5;
/// Smaller pointer moves (in pixels) are a resting hand, not use.
const MIN_MOVE: i64 = 3;
const LEFT_DRAGGED: u32 = 6;
const RIGHT_DRAGGED: u32 = 7;
const KEY_DOWN: u32 = 10;
const FLAGS_CHANGED: u32 = 12;
const SCROLL: u32 = 22;
const OTHER_DOWN: u32 = 25;
const OTHER_DRAGGED: u32 = 27;
const GESTURE: u32 = 29;
const TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFF_FFFE;
const TAP_DISABLED_BY_USER: u32 = 0xFFFF_FFFF;

/// `kCGEventSourceUnixProcessID`: who posted the event.
const SOURCE_PID: u32 = 41;
/// `kCGEventSourceStateHIDSystemState`.
const HID_STATE: i32 = 1;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events: u64,
        callback: extern "C" fn(*mut c_void, u32, CGEventRef, *mut c_void) -> CGEventRef,
        user_info: *mut c_void,
    ) -> CFMachPortRef;
    fn CGEventTapEnable(tap: CFMachPortRef, enable: bool);
    fn CGEventGetIntegerValueField(event: CGEventRef, field: u32) -> i64;
    fn CGPreflightListenEventAccess() -> bool;
    fn CGRequestListenEventAccess() -> bool;
    fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> f64;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFMachPortCreateRunLoopSource(
        allocator: *const c_void,
        port: CFMachPortRef,
        order: isize,
    ) -> *mut c_void;
    fn CFRunLoopGetCurrent() -> *mut c_void;
    fn CFRunLoopAddSource(run_loop: *mut c_void, source: *mut c_void, mode: *const c_void);
    fn CFRunLoopRun();
    static kCFRunLoopCommonModes: *const c_void;
}

static TAP: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
/// Which pointers are plugged in.
static HAS_TRACKPAD: AtomicBool = AtomicBool::new(true);
static HAS_MOUSE: AtomicBool = AtomicBool::new(false);
/// Last trackpad touch (Unix seconds, as bits).
static LAST_GESTURE: AtomicU64 = AtomicU64::new(0);

fn pointer(now: f64) -> Device {
    let trackpad = HAS_TRACKPAD.load(Ordering::Relaxed);
    let mouse = HAS_MOUSE.load(Ordering::Relaxed);
    match (trackpad, mouse) {
        (true, false) => Device::Trackpad,
        (false, true) => Device::Mouse,
        _ if now - f64::from_bits(LAST_GESTURE.load(Ordering::Relaxed)) < 1.5 => Device::Trackpad,
        (true, true) => Device::Mouse,
        (false, false) => Device::Mouse,
    }
}

extern "C" fn on_event(
    _proxy: *mut c_void,
    kind: u32,
    event: CGEventRef,
    _info: *mut c_void,
) -> CGEventRef {
    if kind == TAP_DISABLED_BY_TIMEOUT || kind == TAP_DISABLED_BY_USER {
        let tap = TAP.load(Ordering::Relaxed);
        if !tap.is_null() {
            // SAFETY: the tap this callback belongs to.
            unsafe { CGEventTapEnable(tap, true) };
        }
        return event;
    }
    // SAFETY: a live event handed to the callback.
    let pid = unsafe { CGEventGetIntegerValueField(event, SOURCE_PID) };
    if pid == i64::from(std::process::id()) {
        return event; // what PadLab typed or moved for the pad
    }
    let now = super::unix_now();
    match kind {
        GESTURE => LAST_GESTURE.store(now.to_bits(), Ordering::Relaxed),
        KEY_DOWN => {
            super::hit_at(Device::Keyboard, now);
            super::key_down();
        }
        FLAGS_CHANGED => super::hit_at(Device::Keyboard, now),
        LEFT_DOWN | RIGHT_DOWN | OTHER_DOWN => {
            super::hit_at(pointer(now), now);
            super::click();
        }
        MOVED => {
            // A resting hand makes the pointer twitch a pixel or two: that is not use.
            // SAFETY: a live event handed to the callback.
            let (dx, dy) = unsafe {
                (
                    CGEventGetIntegerValueField(event, DELTA_X),
                    CGEventGetIntegerValueField(event, DELTA_Y),
                )
            };
            if dx.abs() + dy.abs() >= MIN_MOVE {
                super::hit_at(pointer(now), now);
            }
        }
        LEFT_DRAGGED | RIGHT_DRAGGED | OTHER_DRAGGED | SCROLL => {
            super::hit_at(pointer(now), now);
        }
        _ => {}
    }
    event
}

fn mask() -> u64 {
    [
        LEFT_DOWN,
        RIGHT_DOWN,
        MOVED,
        LEFT_DRAGGED,
        RIGHT_DRAGGED,
        KEY_DOWN,
        FLAGS_CHANGED,
        SCROLL,
        OTHER_DOWN,
        OTHER_DRAGGED,
        GESTURE,
    ]
    .iter()
    .fold(0, |m, t| m | (1_u64 << t))
}

/// Makes the tap and runs it on this thread; returns only if it could not be made.
fn run_tap() {
    // SAFETY: documented Quartz and Core Foundation calls; the tap and its run loop source
    // live for the rest of the process.
    unsafe {
        let tap = CGEventTapCreate(
            SESSION_TAP,
            HEAD_INSERT,
            LISTEN_ONLY,
            mask(),
            on_event,
            std::ptr::null_mut(),
        );
        if tap.is_null() {
            return;
        }
        TAP.store(tap, Ordering::Relaxed);
        let source = CFMachPortCreateRunLoopSource(std::ptr::null(), tap, 0);
        if source.is_null() {
            return;
        }
        CFRunLoopAddSource(CFRunLoopGetCurrent(), source, kCFRunLoopCommonModes);
        CGEventTapEnable(tap, true);
        super::set_source(Source::Devices);
        CFRunLoopRun();
    }
}

pub fn start() {
    std::thread::Builder::new()
        .name("activity-devices".into())
        .spawn(|| {
            loop {
                refresh_pointers();
                if permitted() {
                    run_tap();
                }
                super::set_source(Source::Approximate);
                std::thread::sleep(Duration::from_secs(30));
            }
        })
        .ok();
    std::thread::Builder::new()
        .name("activity-pointers".into())
        .spawn(|| {
            loop {
                std::thread::sleep(Duration::from_secs(60));
                refresh_pointers();
            }
        })
        .ok();
}

/// Reads which pointing devices are plugged in from the I/O registry (no permission needed).
fn refresh_pointers() {
    let Ok(out) = std::process::Command::new("/usr/sbin/ioreg")
        .args(["-r", "-c", "IOHIDDevice", "-d", "1"])
        .output()
    else {
        return;
    };
    let (trackpad, mouse) = pointers(&String::from_utf8_lossy(&out.stdout));
    HAS_TRACKPAD.store(trackpad, Ordering::Relaxed);
    HAS_MOUSE.store(mouse, Ordering::Relaxed);
}

/// Whether the `ioreg` listing has a trackpad and a mouse (pointer devices: usage page 1,
/// usage 1 or 2; a trackpad is built in or says so in its name).
fn pointers(listing: &str) -> (bool, bool) {
    let (mut trackpad, mut mouse) = (false, false);
    for device in listing.split("+-o ").skip(1) {
        let value = |key: &str| {
            device
                .lines()
                .find_map(|l| {
                    l.trim_start_matches([' ', '|'])
                        .strip_prefix(&format!("\"{key}\" = "))
                })
                .map(|v| v.trim().trim_matches('"').to_string())
        };
        let page = value("PrimaryUsagePage");
        let usage = value("PrimaryUsage");
        if page.as_deref() != Some("1") || !matches!(usage.as_deref(), Some("1" | "2")) {
            continue;
        }
        let product = value("Product").unwrap_or_default();
        let built_in = value("Built-In").as_deref() == Some("Yes");
        if built_in || product.contains("Trackpad") {
            trackpad = true;
        } else {
            mouse = true;
        }
    }
    (trackpad, mouse)
}

/// Without the tap: what macOS says about the last key and pointer event, while the pad is
/// quiet.
pub fn poll_idle(now: f64) {
    if !super::pad_quiet(now) {
        return;
    }
    // SAFETY: plain reads of the HID system state.
    let since = |kind: u32| unsafe { CGEventSourceSecondsSinceLastEventType(HID_STATE, kind) };
    let key = since(KEY_DOWN);
    if key < 1.0 {
        super::hit_at(Device::Keyboard, now - key);
    }
    let pointer_since = [MOVED, LEFT_DOWN, RIGHT_DOWN, SCROLL, LEFT_DRAGGED]
        .into_iter()
        .map(since)
        .fold(f64::INFINITY, f64::min);
    if pointer_since < 1.0 {
        super::hit_at(pointer(now), now - pointer_since);
    }
}

pub fn permitted() -> bool {
    // SAFETY: a plain permission check.
    unsafe { CGPreflightListenEventAccess() }
}

pub fn request() {
    static ASKED: AtomicU64 = AtomicU64::new(0);
    // The first time macOS shows its dialog; after that it only answers, so open Settings.
    // SAFETY: a plain permission request.
    let shown =
        ASKED.fetch_add(1, Ordering::Relaxed) == 0 && unsafe { CGRequestListenEventAccess() };
    if !shown {
        let _ = std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent")
            .spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::pointers;

    #[test]
    fn a_macbook_has_a_trackpad_and_no_mouse() {
        let listing = r#"
+-o AppleSPUHIDDevice  <class AppleSPUHIDDevice>
  {
    "PrimaryUsagePage" = 65280
    "Product" = "accel"
  }
+-o AppleHIDTransportHIDDevice  <class X>
  {
    "PrimaryUsagePage" = 1
    "PrimaryUsage" = 6
    "Built-In" = Yes
    "Product" = "Apple Internal Keyboard / Trackpad"
  }
+-o AppleHIDTransportHIDDevice  <class X>
  {
    "PrimaryUsagePage" = 1
    "PrimaryUsage" = 2
    "Built-In" = Yes
    "Product" = "Apple Internal Keyboard / Trackpad"
  }
"#;
        assert_eq!(pointers(listing), (true, false));
        let with_mouse = format!(
            "{listing}+-o IOHIDDevice\n  {{\n    \"PrimaryUsagePage\" = 1\n    \"PrimaryUsage\" = 2\n    \"Product\" = \"MX Master 3\"\n  }}\n"
        );
        assert_eq!(pointers(&with_mouse), (true, true));
    }
}

#[repr(C)]
struct PropertyAddress {
    selector: u32,
    scope: u32,
    element: u32,
}

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyData(
        object: u32,
        address: *const PropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
        data: *mut c_void,
    ) -> i32;
}

const fn fourcc(code: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*code)
}

fn read_u32(object: u32, selector: u32) -> Option<u32> {
    let address = global(selector);
    let mut value = 0_u32;
    let mut size = 4_u32;
    // SAFETY: a u32 property read into a u32 of the stated size.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            &raw const address,
            0,
            std::ptr::null(),
            &raw mut size,
            (&raw mut value).cast(),
        )
    };
    (status == 0).then_some(value)
}

/// Whether macOS Dictation is recording right now. Other apps with the microphone open (a call,
/// Claude's voice) are not it. Only who records is read, never the sound.
pub fn dictating() -> bool {
    const SYSTEM: u32 = 1;
    // Which processes use the audio, since macOS 14.
    let processes = read_u32s(SYSTEM, fourcc(b"prs#"));
    processes.into_iter().any(|process| {
        read_u32(process, fourcc(b"piri")).is_some_and(|recording| recording != 0)
            && bundle_id(process).as_deref() == Some("com.apple.CoreSpeech")
    })
}

fn global(selector: u32) -> PropertyAddress {
    PropertyAddress {
        selector,
        scope: fourcc(b"glob"),
        element: 0,
    }
}

fn read_u32s(object: u32, selector: u32) -> Vec<u32> {
    // Far more than the processes that use audio at once.
    let mut values = vec![0_u32; 1024];
    let address = global(selector);
    let mut size = u32::try_from(size_of_val(&values[..])).unwrap_or(0);
    // SAFETY: at most `size` bytes are written into `values`, and `size` becomes how many were.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            &raw const address,
            0,
            std::ptr::null(),
            &raw mut size,
            values.as_mut_ptr().cast(),
        )
    };
    let read = if status == 0 { size as usize / 4 } else { 0 };
    values.truncate(read);
    values
}

fn bundle_id(process: u32) -> Option<String> {
    use objc2::rc::Retained;
    use objc2_foundation::NSString;

    let address = global(fourcc(b"pbid"));
    let mut value: *mut NSString = std::ptr::null_mut();
    let mut size = u32::try_from(size_of_val(&value)).ok()?;
    // SAFETY: a CFString property, toll-free bridged with NSString, that the caller releases.
    unsafe {
        let status = AudioObjectGetPropertyData(
            process,
            &raw const address,
            0,
            std::ptr::null(),
            &raw mut size,
            (&raw mut value).cast(),
        );
        if status != 0 {
            return None;
        }
        Retained::from_raw(value).map(|id| id.to_string())
    }
}

#[cfg(test)]
mod mic {
    /// Run by hand while recording: `cargo test dictation_reads -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads the real microphone state"]
    fn dictation_reads() {
        for _ in 0..60 {
            println!("dictating: {}", super::dictating());
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    }
}
