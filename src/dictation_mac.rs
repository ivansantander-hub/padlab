//! Starts or stops macOS Dictation by posting its keyboard shortcut, Control + Option + D.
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

/// Posts Control + Option + D, the Dictation shortcut PadLab expects.
pub fn toggle() -> Result<(), String> {
    for down in [true, false] {
        // SAFETY: plain Quartz calls; the event is checked and released after posting.
        unsafe {
            let event = CGEventCreateKeyboardEvent(std::ptr::null(), KEY_D, down);
            if event.is_null() {
                return Err("no se pudo crear la tecla del dictado".into());
            }
            CGEventSetFlags(event, CONTROL | OPTION);
            CGEventPost(HID_TAP, event);
            CFRelease(event);
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    Ok(())
}
