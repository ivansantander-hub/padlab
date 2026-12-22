//! Starts or stops macOS Dictation (Control + Option + D) and Voice Control (Option + Command + F5)
//! by posting their system shortcuts.
//!
//! macOS ignores a synthetic double tap of Fn, and pressing «Start Dictation…» in the app's menu
//! only works in native apps (web-based ones like Teams or Orca ignore it or lack the item). A
//! custom Dictation shortcut is handled by the system itself, so it works in every app; the user
//! sets it once in System Settings → Keyboard → Dictation → Shortcut → Customize.

use std::ffi::c_void;

type CGEventRef = *mut c_void;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreateKeyboardEvent(source: *const c_void, key: u16, down: bool) -> CGEventRef;
    fn CGEventSetFlags(event: CGEventRef, flags: u64);
    fn CGEventPost(tap: u32, event: CGEventRef);
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: *const c_void);
}

/// ANSI «D».
const KEY_D: u16 = 2;
const CONTROL: u64 = 0x0004_0000;
const OPTION: u64 = 0x0008_0000;
const HID_TAP: u32 = 0;

const KEY_F5: u16 = 96;
const COMMAND: u64 = 0x0010_0000;
/// Function keys carry this flag when the keyboard sends them.
const FUNCTION: u64 = 0x0080_0000;

fn post_shortcut(key: u16, flags: u64) -> Result<(), String> {
    for down in [true, false] {
        // SAFETY: plain Quartz calls; the event is checked and released after posting.
        unsafe {
            let event = CGEventCreateKeyboardEvent(std::ptr::null(), key, down);
            if event.is_null() {
                return Err(t!("dictation_mac.shortcut_failed").into());
            }
            CGEventSetFlags(event, flags);
            CGEventPost(HID_TAP, event);
            CFRelease(event);
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    Ok(())
}

/// Posts Control + Option + D, the Dictation shortcut PadLab expects.
pub fn toggle() -> Result<(), String> {
    post_shortcut(KEY_D, CONTROL | OPTION)
}

/// Posts Option + Command + F5, the Accessibility shortcut that turns Voice Control on or off.
pub fn voice_control() -> Result<(), String> {
    post_shortcut(KEY_F5, OPTION | COMMAND | FUNCTION)
}
