//! Starts or stops macOS Dictation by pressing «Start Dictation…» in the focused app's menu bar.
//!
//! macOS ignores a synthetic double tap of Fn, so posting that key never opens Dictation.
//! Pressing the menu item through the Accessibility API works in every app that has it
//! (AppKit adds it to the Edit menu; Chrome, Electron and most others keep it).

use std::ffi::{c_char, c_void};

use objc2_foundation::NSString;

type CFTypeRef = *const c_void;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
    fn AXUIElementCopyAttributeValue(
        element: CFTypeRef,
        attribute: CFTypeRef,
        value: *mut CFTypeRef,
    ) -> i32;
    fn AXUIElementPerformAction(element: CFTypeRef, action: CFTypeRef) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: CFTypeRef);
    fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
    fn CFGetTypeID(cf: CFTypeRef) -> usize;
    fn CFArrayGetTypeID() -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFArrayGetCount(array: CFTypeRef) -> isize;
    fn CFArrayGetValueAtIndex(array: CFTypeRef, index: isize) -> CFTypeRef;
    fn CFStringGetCString(
        string: CFTypeRef,
        buffer: *mut c_char,
        size: isize,
        encoding: u32,
    ) -> bool;
}

const UTF8: u32 = 0x0800_0100;

/// An owned CoreFoundation reference, released on drop.
struct Cf(CFTypeRef);

impl Drop for Cf {
    fn drop(&mut self) {
        // SAFETY: every `Cf` holds a +1 reference from a Create/Copy call.
        unsafe { CFRelease(self.0) }
    }
}

fn attribute(element: CFTypeRef, name: &str) -> Option<Cf> {
    let name = NSString::from_str(name);
    let mut value: CFTypeRef = std::ptr::null();
    // SAFETY: valid element and CFString (toll-free bridged NSString); the value is +1 on success.
    let status = unsafe {
        AXUIElementCopyAttributeValue(
            element,
            objc2::rc::Retained::as_ptr(&name).cast(),
            &mut value,
        )
    };
    (status == 0 && !value.is_null()).then(|| Cf(value))
}

fn children(element: CFTypeRef) -> Vec<Cf> {
    let Some(list) = attribute(element, "AXChildren") else {
        return Vec::new();
    };
    // SAFETY: the type is checked before treating the value as an array; each item is retained
    // so it outlives the array.
    unsafe {
        if CFGetTypeID(list.0) != CFArrayGetTypeID() {
            return Vec::new();
        }
        (0..CFArrayGetCount(list.0))
            .map(|i| Cf(CFRetain(CFArrayGetValueAtIndex(list.0, i))))
            .collect()
    }
}

fn title(element: CFTypeRef) -> String {
    let Some(value) = attribute(element, "AXTitle") else {
        return String::new();
    };
    let mut buffer = [0 as c_char; 256];
    // SAFETY: the type is checked; the buffer size is passed so the copy cannot overflow.
    let ok = unsafe {
        CFGetTypeID(value.0) == CFStringGetTypeID()
            && CFStringGetCString(value.0, buffer.as_mut_ptr(), 256, UTF8)
    };
    if !ok {
        return String::new();
    }
    let bytes: Vec<u8> = buffer
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| c.to_ne_bytes()[0])
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Whether a menu title is the Dictation item, in the languages macOS ships.
pub fn is_dictation_title(title: &str) -> bool {
    let t = title.to_lowercase();
    [
        "dictat",
        "dictad",
        "dictée",
        "ditado",
        "diktat",
        "dettatura",
    ]
    .iter()
    .any(|w| t.contains(w))
}

fn frontmost_pid() -> Option<i32> {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};
    let class = AnyClass::get(c"NSWorkspace")?;
    // SAFETY: documented NSWorkspace / NSRunningApplication selectors with matching return types.
    unsafe {
        let workspace: *mut AnyObject = msg_send![class, sharedWorkspace];
        if workspace.is_null() {
            return None;
        }
        let app: *mut AnyObject = msg_send![workspace, frontmostApplication];
        if app.is_null() {
            return None;
        }
        let pid: i32 = msg_send![app, processIdentifier];
        Some(pid)
    }
}

/// Presses the focused app's Dictation menu item. Returns false when the app has none.
pub fn toggle() -> bool {
    // The system-wide «focused application» often fails (kAXErrorCannotComplete); ask AppKit instead.
    let Some(pid) = frontmost_pid() else {
        return false;
    };
    // SAFETY: creates the app element (+1, released by `Cf`).
    let app = Cf(unsafe { AXUIElementCreateApplication(pid) });
    let Some(bar) = attribute(app.0, "AXMenuBar") else {
        return false;
    };
    for top in children(bar.0) {
            eprintln!(" menu {:?} -> {} children", title(top.0), children(top.0).len());
        }
    }
    for top in children(bar.0) {
        for menu in children(top.0) {
            for item in children(menu.0) {
                if is_dictation_title(&title(item.0)) {
                    let press = NSString::from_str("AXPress");
                    // SAFETY: valid menu item element and CFString action name.
                    let status = unsafe {
                        AXUIElementPerformAction(item.0, objc2::rc::Retained::as_ptr(&press).cast())
                    };
                    return status == 0;
                }
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::is_dictation_title;

    #[test]
    fn matches_dictation_titles() {
        assert!(is_dictation_title("Iniciar dictado…"));
        assert!(is_dictation_title("Start Dictation…"));
        assert!(is_dictation_title("Stop Dictation"));
        assert!(!is_dictation_title("Emojis y símbolos"));
    }
}
