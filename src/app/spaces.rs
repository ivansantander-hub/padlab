//! Panels over every app. An app in full screen has a desktop (a Space) of its own, where a normal
//! floating window does not go: it stays behind, in the desktop it was opened in.

use std::time::{Duration, Instant};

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

/// `NSWindowStyleMaskTitled`, which only the main window has.
const TITLED: usize = 1;
/// `NSApplicationActivationPolicyRegular`: with a Dock icon.
const REGULAR: isize = 0;
/// `NSApplicationActivationPolicyAccessory`: without it.
const ACCESSORY: isize = 1;

/// How long macOS takes to treat the app as one without a Dock icon.
const SETTLING: Duration = Duration::from_millis(300);
/// The icon comes back when no panel has shown for this long.
const UNUSED: Duration = Duration::from_secs(5);

/// macOS keeps the windows of an app with a Dock icon out of another's full screen, and a window
/// stays as it was created. So when a panel opens while the main window is open in another Space,
/// PadLab gives up its icon for a while and opens the panel again.
#[derive(Default)]
pub struct Spaces {
    /// Since when it has no icon, and when a panel was last seen.
    without_icon: Option<(Instant, Instant)>,
}

impl Spaces {
    /// Whether the panels can be drawn now.
    pub fn ready(&self) -> bool {
        self.without_icon
            .is_none_or(|(since, _)| since.elapsed() >= SETTLING)
    }

    /// Lets the panels that are open show over any app. A panel is a new window each time it
    /// opens, so this runs after drawing them.
    pub fn follow(&mut self) {
        let now = Instant::now();
        // SAFETY: documented AppKit calls with the types they take, on the main thread (eframe's
        // update runs there).
        unsafe {
            let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
            let windows: Retained<NSArray<AnyObject>> = msg_send![&app, windows];
            let (mut panels, mut main, mut elsewhere) = (false, false, false);
            for window in &windows {
                let visible: bool = msg_send![&window, isVisible];
                let level: isize = msg_send![&window, level];
                let style: usize = msg_send![&window, styleMask];
                if level == FLOATING {
                    panels |= visible;
                    super::glass::follow(&window);
                    let behavior: usize = msg_send![&window, collectionBehavior];
                    if behavior != EVERYWHERE && !crate::controller::Controller::still() {
                        let _: () = msg_send![&window, setCollectionBehavior: EVERYWHERE];
                    }
                } else if visible && style & TITLED != 0 {
                    let here: bool = msg_send![&window, isOnActiveSpace];
                    main = true;
                    elsewhere = !here;
                }
            }
            match &mut self.without_icon {
                None => {
                    let active: bool = msg_send![&app, isActive];
                    if panels && elsewhere && !active {
                        let _: bool = msg_send![&app, setActivationPolicy: ACCESSORY];
                        self.without_icon = Some((now, now));
                    }
                }
                Some((_, seen)) => {
                    if panels {
                        *seen = now;
                    }
                    if !elsewhere || now.duration_since(*seen) > UNUSED {
                        self.without_icon = None;
                        // Closed meanwhile, it lives in the menu bar only.
                        if main {
                            let _: bool = msg_send![&app, setActivationPolicy: REGULAR];
                        }
                    }
                }
            }
        }
    }
}
