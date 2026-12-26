//! How this computer's screen and the TV share what is seen once AirPlay joined them, with the
//! system's own calls: the same as in Settings > Displays.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shared {
    /// The same on both, at the TV's size: it fills it.
    #[default]
    SameTv,
    /// The same on both, at the computer's size.
    SameComputer,
    /// One more screen, at the right.
    More,
    /// The TV is the main one: the menu bar, the Dock and PadLab's panel are there.
    MoreTv,
}

impl Shared {
    const ALL: [Self; 4] = [Self::SameTv, Self::SameComputer, Self::More, Self::MoreTv];

    /// The next one, or the one before, around.
    pub fn turned(self, ahead: bool) -> Self {
        let at = Self::ALL.iter().position(|s| *s == self);
        let by = if ahead { 1 } else { Self::ALL.len() - 1 };
        Self::ALL[(at.unwrap_or_default() + by) % Self::ALL.len()]
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::SameTv => t!("tv.same_tv"),
            Self::SameComputer => t!("tv.same_computer"),
            Self::More => t!("tv.more"),
            Self::MoreTv => t!("tv.more_tv"),
        }
    }
}

#[cfg(target_os = "macos")]
pub use mac::{frames, now, share};

#[cfg(not(target_os = "macos"))]
pub fn now() -> Option<Shared> {
    None
}

#[cfg(not(target_os = "macos"))]
pub fn share(_how: Shared) -> bool {
    false
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::c_void;

    use objc2_foundation::NSRect;

    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};

    use super::Shared;
    use crate::arrange::Frame;

    type Changes = *mut c_void;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGGetOnlineDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
        fn CGDisplayIsBuiltin(display: u32) -> u32;
        fn CGDisplayVendorNumber(display: u32) -> u32;
        fn CGDisplayMirrorsDisplay(display: u32) -> u32;
        fn CGMainDisplayID() -> u32;
        fn CGDisplayBounds(display: u32) -> NSRect;
        fn CGBeginDisplayConfiguration(changes: *mut Changes) -> i32;
        fn CGConfigureDisplayMirrorOfDisplay(changes: Changes, display: u32, of: u32) -> i32;
        fn CGConfigureDisplayOrigin(changes: Changes, display: u32, x: i32, y: i32) -> i32;
        fn CGCompleteDisplayConfiguration(changes: Changes, how_long: u32) -> i32;
        fn CGCancelDisplayConfiguration(changes: Changes) -> i32;
    }

    /// "aapl": the vendor of the screens that AirPlay makes.
    const AIRPLAY: u32 = 0x6161_706c;
    /// Until the session ends.
    const FOR_SESSION: u32 = 1;

    /// Each screen may have a menu bar of its own, which AppKit only counts on the main one.
    const MENU_BAR: f64 = 30.0;

    fn online() -> Option<Vec<u32>> {
        let (mut list, mut count) = ([0_u32; 16], 0_u32);
        // SAFETY: the list has room for the 16 it asks for.
        let told = unsafe { CGGetOnlineDisplayList(16, list.as_mut_ptr(), &mut count) };
        let count = usize::try_from(count).ok()?.min(16);
        (told == 0).then(|| list[..count].to_vec())
    }

    /// The computer's screen and the TV.
    fn both() -> Option<(u32, u32)> {
        let list = online()?;
        // SAFETY: plain queries.
        unsafe {
            let tv = *list
                .iter()
                .find(|d| CGDisplayVendorNumber(**d) == AIRPLAY)?;
            let mut ours = list.iter().filter(|d| **d != tv);
            let built_in = ours.clone().find(|d| CGDisplayIsBuiltin(**d) != 0);
            Some((*built_in.or_else(|| ours.next())?, tv))
        }
    }

    pub fn now() -> Option<Shared> {
        let (ours, tv) = both()?;
        // SAFETY: plain queries.
        unsafe {
            Some(if CGDisplayMirrorsDisplay(ours) == tv {
                Shared::SameTv
            } else if CGDisplayMirrorsDisplay(tv) != 0 {
                Shared::SameComputer
            } else if CGMainDisplayID() == tv {
                Shared::MoreTv
            } else {
                Shared::More
            })
        }
    }

    /// What the menu bar and the Dock leave free on the computer's screen, and on the other one when
    /// it is one more: the TV, or a monitor.
    pub fn frames() -> Option<(Frame, Option<Frame>)> {
        let free = |id: u32| {
            // SAFETY: a plain query. It is up to date right after a change; AppKit may not be.
            let all = unsafe { CGDisplayBounds(id) };
            let [left, top, right, bottom] = taken(id).unwrap_or([0.0, MENU_BAR, 0.0, 0.0]);
            Frame {
                x: all.origin.x + left,
                y: all.origin.y + top,
                w: all.size.width - left - right,
                h: all.size.height - top - bottom,
            }
        };
        let (ours, tv) = both().or_else(monitor)?;
        // SAFETY: plain queries.
        let mirrored = unsafe { CGDisplayMirrorsDisplay(ours) + CGDisplayMirrorsDisplay(tv) != 0 };
        Some((free(ours), (ours != tv && !mirrored).then(|| free(tv))))
    }

    /// Without AirPlay: the computer's screen and another one, or the same twice.
    fn monitor() -> Option<(u32, u32)> {
        let list = online()?;
        // SAFETY: a plain query.
        let built_in = |d: &&u32| unsafe { CGDisplayIsBuiltin(**d) != 0 };
        let ours = *list.iter().find(built_in).or_else(|| list.first())?;
        Some((ours, *list.iter().find(|d| **d != ours).unwrap_or(&ours)))
    }

    /// What the menu bar and the Dock take at each edge: left, top, right and bottom.
    fn taken(id: u32) -> Option<[f64; 4]> {
        objc2::rc::autoreleasepool(|_| {
            // SAFETY: documented NSScreen selectors, which only read; pointers checked.
            unsafe {
                let list: *mut AnyObject = msg_send![class!(NSScreen), screens];
                let list = list.as_ref()?;
                let count: usize = msg_send![list, count];
                for i in 0..count {
                    let screen: *mut AnyObject = msg_send![list, objectAtIndex: i];
                    let screen = screen.as_ref()?;
                    let about: *mut AnyObject = msg_send![screen, deviceDescription];
                    let key = objc2_foundation::NSString::from_str("NSScreenNumber");
                    let number: *mut AnyObject = msg_send![about.as_ref()?, objectForKey: &*key];
                    let number: u32 = msg_send![number.as_ref()?, unsignedIntValue];
                    if number != id {
                        continue;
                    }
                    let all: NSRect = msg_send![screen, frame];
                    let free: NSRect = msg_send![screen, visibleFrame];
                    // AppKit counts from the bottom.
                    let left = free.origin.x - all.origin.x;
                    let bottom = free.origin.y - all.origin.y;
                    let right = all.size.width - free.size.width - left;
                    let top = all.size.height - free.size.height - bottom;
                    return Some([left, top.max(MENU_BAR), right, bottom]);
                }
                None
            }
        })
    }

    fn change(with: impl FnOnce(Changes) -> bool) -> bool {
        let mut changes: Changes = std::ptr::null_mut();
        // SAFETY: what begins is always completed or cancelled, once.
        unsafe {
            if CGBeginDisplayConfiguration(&mut changes) != 0 {
                return false;
            }
            if with(changes) {
                CGCompleteDisplayConfiguration(changes, FOR_SESSION) == 0
            } else {
                CGCancelDisplayConfiguration(changes);
                false
            }
        }
    }

    pub fn share(how: Shared) -> bool {
        let Some((ours, tv)) = both() else {
            return false;
        };
        if now() == Some(how) {
            return true;
        }
        // SAFETY: both displays are online, and `changes` is the open configuration.
        let mirror = |changes, display, of| unsafe {
            CGConfigureDisplayMirrorOfDisplay(changes, display, of) == 0
        };
        let apart = || {
            // It refuses to change nothing.
            if matches!(now(), Some(Shared::More | Shared::MoreTv)) {
                return true;
            }
            let done = change(|c| mirror(c, ours, 0) && mirror(c, tv, 0));
            // Each screen takes a moment to be on its own.
            std::thread::sleep(std::time::Duration::from_millis(500));
            done
        };
        match how {
            // From one kind of mirror to the other they have to come apart first.
            Shared::SameTv => apart() && change(|c| mirror(c, ours, tv)),
            Shared::SameComputer => apart() && change(|c| mirror(c, tv, ours)),
            Shared::More | Shared::MoreTv => apart() && (now() == Some(how) || main(how, ours, tv)),
        }
    }

    /// The main one is the one at the corner; the TV is always at the right.
    fn main(how: Shared, ours: u32, tv: u32) -> bool {
        // SAFETY: a plain query.
        let width = unsafe { CGDisplayBounds(ours) }.size.width as i32;
        let (left, right) = if how == Shared::MoreTv {
            (-width, 0)
        } else {
            (0, width)
        };
        // SAFETY: as in `share`.
        change(|c| unsafe {
            CGConfigureDisplayOrigin(c, ours, left, 0) == 0
                && CGConfigureDisplayOrigin(c, tv, right, 0) == 0
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_through_every_way_of_sharing_and_back() {
        let mut how = Shared::default();
        for all in Shared::ALL {
            assert_eq!(how, all);
            how = how.turned(true);
        }
        assert_eq!(how, Shared::default());
        assert_eq!(how.turned(false), Shared::MoreTv);
    }

    /// With the TV joined: tries them all and leaves it as it was.
    #[test]
    #[ignore = "moves the real screens"]
    fn shares_with_a_real_tv() {
        let was = now().expect("the TV is not joined");
        for how in [
            Shared::More,
            Shared::SameComputer,
            Shared::MoreTv,
            Shared::SameTv,
            was,
        ] {
            assert!(share(how), "{how:?}");
            std::thread::sleep(std::time::Duration::from_secs(2));
            assert_eq!(now(), Some(how));
        }
    }
}
