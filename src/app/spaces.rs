//! Panels over every app. An app in full screen has a desktop (a Space) of its own, where a normal
//! floating window does not go: it stays behind, in the desktop it was opened in.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::NSArray;

/// `NSFloatingWindowLevel`: egui's «always on top», which only the panels are.
const FLOATING: isize = 3;
/// In every Space, still while they change, out of the window cycle, and next to an app in full
/// screen (`NSWindowCollectionBehavior`: can join all Spaces, stationary, ignores cycle, full
/// screen auxiliary).
const EVERYWHERE: usize = 1 | 1 << 4 | 1 << 6 | 1 << 8;

/// Lets the panels that are open show over any app. A panel is a new window each time it opens,
/// so this runs after drawing them.
pub fn show_panels_everywhere() {
    // SAFETY: documented AppKit calls with the types they take, on the main thread (eframe's
    // update runs there).
    unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let windows: Retained<NSArray<AnyObject>> = msg_send![&app, windows];
        for window in &windows {
            let level: isize = msg_send![&window, level];
            let behavior: usize = msg_send![&window, collectionBehavior];
            if level == FLOATING && behavior != EVERYWHERE {
                let _: () = msg_send![&window, setCollectionBehavior: EVERYWHERE];
            }
        }
    }
}
