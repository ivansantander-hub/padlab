//! Jump mode: the d-pad moves the cursor straight to the nearest clickable element (button, link,
//! field, tab…) in that direction, read from the front window's Accessibility tree. The free
//! cursor (right stick) keeps working at the same time.

/// A clickable element's frame, in Quartz global points (top-left origin).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Target {
    pub fn center(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// Whether `other` is whole inside.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    fn covers(&self, other: &Target) -> bool {
        self.contains((other.x, other.y)) && self.contains((other.x + other.w, other.y + other.h))
    }

    fn contains(&self, (x, y): (f64, f64)) -> bool {
        x >= self.x && x <= self.x + self.w && y >= self.y && y <= self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// The best element in `dir` from `from`. It prefers elements inside a 60° cone each side of the
/// direction, scored to favor being close along the direction and aligned across it (so ↓ from a
/// button picks the one right below, not a nearer one off to the side); when the cone is empty it
/// takes the best one anywhere on that side, so a press always goes somewhere if it can.
pub fn next(targets: &[Target], from: (f64, f64), dir: Dir) -> Option<Target> {
    let ahead: Vec<(Target, f64, bool)> = targets
        .iter()
        .filter(|t| !t.contains(from))
        .filter_map(|t| {
            let (cx, cy) = t.center();
            let (dx, dy) = (cx - from.0, cy - from.1);
            let (along, across) = match dir {
                Dir::Up => (-dy, dx),
                Dir::Down => (dy, dx),
                Dir::Left => (-dx, dy),
                Dir::Right => (dx, dy),
            };
            let in_cone = across.abs() <= along * 1.732;
            (along > 2.0).then_some((*t, along + across.abs() * 2.5, in_cone))
        })
        .collect();
    let best = |cone: bool| {
        ahead
            .iter()
            .filter(|(_, _, in_cone)| *in_cone || !cone)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(t, _, _)| *t)
    };
    best(true).or_else(|| best(false))
}

#[cfg(target_os = "macos")]
pub use mac::{cursor, in_sight, targets, warp};

#[cfg(not(target_os = "macos"))]
pub fn targets() -> Vec<Target> {
    Vec::new()
}

#[cfg(not(target_os = "macos"))]
pub fn in_sight() -> Vec<Target> {
    Vec::new()
}

#[cfg(not(target_os = "macos"))]
pub fn cursor() -> (f64, f64) {
    (0.0, 0.0)
}

#[cfg(not(target_os = "macos"))]
pub fn warp(_x: f64, _y: f64) {}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::c_void;

    use objc2::rc::{Retained, autoreleasepool};
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::{NSNumber, NSString};

    use super::Target;

    type CFTypeRef = *const c_void;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CGSize {
        width: f64,
        height: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
        fn AXUIElementCopyAttributeValue(
            element: CFTypeRef,
            attribute: CFTypeRef,
            value: *mut CFTypeRef,
        ) -> i32;
        fn AXUIElementCopyMultipleAttributeValues(
            element: CFTypeRef,
            attributes: CFTypeRef,
            options: u32,
            values: *mut CFTypeRef,
        ) -> i32;
        fn AXUIElementSetAttributeValue(
            element: CFTypeRef,
            attribute: CFTypeRef,
            value: CFTypeRef,
        ) -> i32;
        fn AXUIElementCopyActionNames(element: CFTypeRef, names: *mut CFTypeRef) -> i32;
        fn AXUIElementSetMessagingTimeout(element: CFTypeRef, seconds: f32) -> i32;
        fn AXValueGetValue(value: CFTypeRef, kind: u32, out: *mut c_void) -> bool;
        fn AXValueGetTypeID() -> usize;
        fn CGEventCreate(source: *const c_void) -> *mut c_void;
        fn CGEventGetLocation(event: *mut c_void) -> CGPoint;
        fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> CFTypeRef;
        fn CGRectMakeWithDictionaryRepresentation(dict: CFTypeRef, rect: *mut CGRect) -> bool;
        fn CGWarpMouseCursorPosition(point: CGPoint) -> i32;
        fn CGAssociateMouseAndMouseCursorPosition(connected: u32) -> i32;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(cf: CFTypeRef);
        fn CFGetTypeID(cf: CFTypeRef) -> usize;
        fn CFArrayGetTypeID() -> usize;
        fn CFArrayGetCount(array: CFTypeRef) -> isize;
        fn CFArrayGetValueAtIndex(array: CFTypeRef, index: isize) -> CFTypeRef;
        fn CFDictionaryGetValue(dict: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
        fn CFNumberGetValue(number: CFTypeRef, kind: isize, out: *mut c_void) -> bool;
    }

    const AX_POINT: u32 = 1;
    const AX_SIZE: u32 = 2;
    /// Elements visited at most, so a huge web page cannot stall the pad.
    const MAX_NODES: usize = 6000;
    const MAX_DEPTH: usize = 60;

    /// Roles a click does something on.
    const CLICKABLE: &[&str] = &[
        "AXButton",
        "AXLink",
        "AXTextField",
        "AXTextArea",
        "AXSearchField",
        "AXComboBox",
        "AXCheckBox",
        "AXRadioButton",
        "AXPopUpButton",
        "AXMenuButton",
        "AXMenuBarItem",
        "AXTab",
        "AXDisclosureTriangle",
        "AXSlider",
        "AXIncrementor",
        "AXSwitch",
        "AXToggle",
        "AXRow",
        "AXCell",
        "AXDockItem",
    ];

    /// Generic roles that are clickable only when they say so (web and Electron rows, cards…).
    const PRESSABLE: &[&str] = &["AXGroup", "AXStaticText", "AXImage"];

    fn pressable(element: CFTypeRef) -> bool {
        let mut names: CFTypeRef = std::ptr::null();
        // SAFETY: valid element; the array is +1 on success and released by `Cf`.
        if unsafe { AXUIElementCopyActionNames(element, &mut names) } != 0 || names.is_null() {
            return false;
        }
        let names = Cf(names);
        // SAFETY: the result is a CFArray of CFStrings, borrowed while `names` lives.
        unsafe {
            (0..CFArrayGetCount(names.0)).any(|i| {
                let name: &NSString = &*CFArrayGetValueAtIndex(names.0, i).cast::<NSString>();
                name.to_string() == "AXPress"
            })
        }
    }

    /// Two frames that are the same element drawn twice (a wrapper and its inner node).
    fn same_spot(a: &Target, b: &Target) -> bool {
        (a.x - b.x).abs() <= 12.0
            && (a.y - b.y).abs() <= 12.0
            && (a.w - b.w).abs() <= 24.0
            && (a.h - b.h).abs() <= 24.0
    }

    struct Cf(CFTypeRef);

    impl Drop for Cf {
        fn drop(&mut self) {
            // SAFETY: every `Cf` holds a +1 reference from a Create/Copy call.
            unsafe { CFRelease(self.0) }
        }
    }

    fn cfstr(text: &str) -> Retained<NSString> {
        NSString::from_str(text)
    }

    fn attribute(element: CFTypeRef, name: &str) -> Option<Cf> {
        let name = cfstr(name);
        let mut value: CFTypeRef = std::ptr::null();
        // SAFETY: valid element and CFString; the value is +1 on success.
        let status = unsafe {
            AXUIElementCopyAttributeValue(element, Retained::as_ptr(&name).cast(), &mut value)
        };
        (status == 0 && !value.is_null()).then(|| Cf(value))
    }

    fn frontmost_pid() -> Option<i32> {
        autoreleasepool(|_| {
            // SAFETY: documented NSWorkspace selectors; pointers checked.
            unsafe {
                let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
                let app: *mut AnyObject = msg_send![workspace.as_ref()?, frontmostApplication];
                let pid: i32 = msg_send![app.as_ref()?, processIdentifier];
                Some(pid)
            }
        })
    }

    /// One element's role, position and size, read in a single round trip, plus its children.
    struct Node {
        role: String,
        frame: Option<Target>,
        children: Vec<CFTypeRef>,
        _values: Cf,
    }

    fn read(element: CFTypeRef, names: &Cf) -> Option<Node> {
        let mut values: CFTypeRef = std::ptr::null();
        // SAFETY: valid element and CFArray of CFStrings; the values array is +1 on success.
        let status =
            unsafe { AXUIElementCopyMultipleAttributeValues(element, names.0, 0, &mut values) };
        if status != 0 || values.is_null() {
            return None;
        }
        let values = Cf(values);
        // SAFETY: the array holds one value (or an AXValue error) per requested attribute; items
        // are borrowed while `values` lives, and every type is checked before it is read.
        unsafe {
            let item = |i: isize| CFArrayGetValueAtIndex(values.0, i);
            let role_ref = item(0);
            let role = if CFGetTypeID(role_ref) == objc2_core_string_type() {
                let s: &NSString = &*role_ref.cast::<NSString>();
                s.to_string()
            } else {
                String::new()
            };
            let mut point = CGPoint::default();
            let mut size = CGSize::default();
            let has_point = CFGetTypeID(item(1)) == AXValueGetTypeID()
                && AXValueGetValue(item(1), AX_POINT, std::ptr::from_mut(&mut point).cast());
            let has_size = CFGetTypeID(item(2)) == AXValueGetTypeID()
                && AXValueGetValue(item(2), AX_SIZE, std::ptr::from_mut(&mut size).cast());
            let frame = (has_point && has_size).then_some(Target {
                x: point.x,
                y: point.y,
                w: size.width,
                h: size.height,
            });
            let kids = item(3);
            let children = if CFGetTypeID(kids) == CFArrayGetTypeID() {
                (0..CFArrayGetCount(kids))
                    .map(|i| CFArrayGetValueAtIndex(kids, i))
                    .collect()
            } else {
                Vec::new()
            };
            Some(Node {
                role,
                frame,
                children,
                _values: values,
            })
        }
    }

    fn objc2_core_string_type() -> usize {
        #[link(name = "CoreFoundation", kind = "framework")]
        unsafe extern "C" {
            fn CFStringGetTypeID() -> usize;
        }
        // SAFETY: no arguments, returns a constant.
        unsafe { CFStringGetTypeID() }
    }

    fn walk(
        element: CFTypeRef,
        names: &Cf,
        bounds: &Target,
        depth: usize,
        visited: &mut usize,
        out: &mut Vec<Target>,
        clickable_parent: Option<Target>,
    ) {
        if depth > MAX_DEPTH || *visited >= MAX_NODES {
            return;
        }
        *visited += 1;
        let Some(node) = read(element, names) else {
            return;
        };
        if let Some(frame) = node.frame {
            // Off-screen (scrolled away) subtrees are skipped whole.
            let outside = frame.x > bounds.x + bounds.w
                || frame.y > bounds.y + bounds.h
                || frame.x + frame.w < bounds.x
                || frame.y + frame.h < bounds.y;
            if outside && frame.w > 0.0 {
                return;
            }
            let role = node.role.as_str();
            let big_enough = frame.w >= 4.0 && frame.h >= 4.0;
            let duplicate = clickable_parent.is_some_and(|p| same_spot(&p, &frame));
            if big_enough && CLICKABLE.contains(&role) {
                if !duplicate {
                    out.push(frame);
                }
                // A row or cell's own buttons are still worth reaching; a button's insides are not.
                if !matches!(role, "AXRow" | "AXCell") {
                    return;
                }
                return walk_children(&node, names, bounds, depth, visited, out, Some(frame));
            }
            if big_enough && PRESSABLE.contains(&role) && pressable(element) {
                if !duplicate {
                    out.push(frame);
                }
                // Keep going: a clickable card can hold its own buttons.
                return walk_children(&node, names, bounds, depth, visited, out, Some(frame));
            }
        }
        walk_children(&node, names, bounds, depth, visited, out, clickable_parent);
    }

    fn walk_children(
        node: &Node,
        names: &Cf,
        bounds: &Target,
        depth: usize,
        visited: &mut usize,
        out: &mut Vec<Target>,
        clickable_parent: Option<Target>,
    ) {
        for child in &node.children {
            walk(
                *child,
                names,
                bounds,
                depth + 1,
                visited,
                out,
                clickable_parent,
            );
        }
    }

    /// Clickable elements of the front app's focused window (and its menu bar), on screen.
    pub fn targets() -> Vec<Target> {
        frontmost_pid().map(|pid| scan(pid).0).unwrap_or_default()
    }

    /// The same without those under another window, an open menu too.
    pub fn in_sight() -> Vec<Target> {
        let Some(pid) = frontmost_pid() else {
            return Vec::new();
        };
        let (mut targets, window) = scan(pid);
        let over = window.map(|w| over(pid, &w)).unwrap_or_default();
        targets.retain(|t| !over.iter().any(|o| o.contains(t.center())));
        targets
    }

    /// What is in front of the window of `pid` that takes up `window`.
    fn over(pid: i32, window: &Target) -> Vec<Target> {
        const ON_SCREEN_ONLY: u32 = 1;
        const EXCLUDE_DESKTOP: u32 = 16;
        const SINT64: isize = 4;
        let mut found: Vec<(i64, Target)> = Vec::new();
        let mut reached = false;
        autoreleasepool(|_| {
            // SAFETY: the list is +1 and released by `Cf`; its dictionaries and their values are
            // borrowed while it lives, and checked for null before being read.
            unsafe {
                let list = CGWindowListCopyWindowInfo(ON_SCREEN_ONLY | EXCLUDE_DESKTOP, 0);
                if list.is_null() {
                    return;
                }
                let list = Cf(list);
                let (owner, level) = (cfstr("kCGWindowOwnerPID"), cfstr("kCGWindowLayer"));
                let place = cfstr("kCGWindowBounds");
                for i in 0..CFArrayGetCount(list.0) {
                    let dict = CFArrayGetValueAtIndex(list.0, i);
                    let value = |key: &Retained<NSString>| {
                        CFDictionaryGetValue(dict, Retained::as_ptr(key).cast())
                    };
                    let number = |key: &Retained<NSString>| {
                        let (n, mut out) = (value(key), 0_i64);
                        let out_ptr = std::ptr::from_mut(&mut out).cast();
                        (!n.is_null() && CFNumberGetValue(n, SINT64, out_ptr)).then_some(out)
                    };
                    let (bounds, mut rect) = (value(&place), CGRect::default());
                    if bounds.is_null()
                        || !CGRectMakeWithDictionaryRepresentation(bounds, &mut rect)
                    {
                        continue;
                    }
                    let frame = Target {
                        x: rect.origin.x,
                        y: rect.origin.y,
                        w: rect.size.width,
                        h: rect.size.height,
                    };
                    let (owner, level) = (number(&owner), number(&level).unwrap_or(0));
                    if owner == Some(i64::from(pid)) && level == 0 && same_spot(&frame, window) {
                        reached = true;
                        break;
                    }
                    // PadLab's own labels let the mouse through, and so do the clear sheets over
                    // the whole screen of the Dock and others.
                    let mine = owner == Some(i64::from(std::process::id()));
                    if !mine && !(level != 0 && frame.covers(window)) {
                        found.push((level, frame));
                    }
                }
            }
        });
        // Not in the list as such (a sheet, a dialog): only menus are surely over it.
        found
            .into_iter()
            .filter(|(level, _)| reached || *level > 0)
            .map(|(_, frame)| frame)
            .collect()
    }

    /// The clickable elements of an app's focused window, and where that window is.
    fn scan(pid: i32) -> (Vec<Target>, Option<Target>) {
        autoreleasepool(|_| {
            // SAFETY: creates the app element (+1, released by `Cf`).
            let app = Cf(unsafe { AXUIElementCreateApplication(pid) });
            // SAFETY: valid element; a short timeout keeps a busy app from stalling the pad.
            unsafe { AXUIElementSetMessagingTimeout(app.0, 0.4) };
            // Chromium and Electron apps (Orca, Teams, browsers) build their tree only when asked.
            // Browsers expose web page content only with AXEnhancedUserInterface (what VoiceOver sets).
            let yes = NSNumber::new_bool(true);
            for flag in ["AXManualAccessibility", "AXEnhancedUserInterface"] {
                let flag = cfstr(flag);
                // SAFETY: valid element, CFString attribute and CFBoolean value.
                unsafe {
                    AXUIElementSetAttributeValue(
                        app.0,
                        Retained::as_ptr(&flag).cast(),
                        Retained::as_ptr(&yes).cast(),
                    );
                }
            }
            let names: Vec<Retained<NSString>> = ["AXRole", "AXPosition", "AXSize", "AXChildren"]
                .iter()
                .map(|n| cfstr(n))
                .collect();
            let refs: Vec<&NSString> = names.iter().map(|n| &**n).collect();
            let array = objc2_foundation::NSArray::from_slice(&refs);
            // Keep the NSArray alive through `names_cf` without taking ownership twice.
            let names_cf = Cf(Retained::into_raw(array).cast_const().cast());
            let mut out = Vec::new();
            let mut visited = 0;
            let Some(window) = attribute(app.0, "AXFocusedWindow") else {
                return (out, None);
            };
            let frame = read(window.0, &names_cf).and_then(|n| n.frame);
            let bounds = frame.unwrap_or(Target {
                x: -1e5,
                y: -1e5,
                w: 2e5,
                h: 2e5,
            });
            walk(
                window.0,
                &names_cf,
                &bounds,
                0,
                &mut visited,
                &mut out,
                None,
            );
            (out, frame)
        })
    }

    pub fn cursor() -> (f64, f64) {
        // SAFETY: a null-source event only carries the current location; released by `Cf`.
        unsafe {
            let event = CGEventCreate(std::ptr::null());
            if event.is_null() {
                return (0.0, 0.0);
            }
            let p = CGEventGetLocation(event);
            CFRelease(event.cast_const());
            (p.x, p.y)
        }
    }

    pub fn warp(x: f64, y: f64) {
        // SAFETY: plain Quartz calls; re-associating avoids the short freeze after a warp.
        unsafe {
            CGWarpMouseCursorPosition(CGPoint { x, y });
            CGAssociateMouseAndMouseCursorPosition(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(x: f64, y: f64) -> Target {
        Target {
            x,
            y,
            w: 20.0,
            h: 20.0,
        }
    }

    #[test]
    fn picks_the_aligned_element_ahead() {
        let targets = [t(0.0, 100.0), t(150.0, 60.0), t(0.0, -100.0), t(200.0, 0.0)];
        let from = (10.0, 10.0);
        assert_eq!(next(&targets, from, Dir::Down), Some(t(0.0, 100.0)));
        assert_eq!(next(&targets, from, Dir::Up), Some(t(0.0, -100.0)));
        assert_eq!(next(&targets, from, Dir::Right), Some(t(200.0, 0.0)));
        assert_eq!(next(&targets, from, Dir::Left), None);
        // Nothing in the cone: the best element on that side still wins.
        assert_eq!(
            next(&[t(300.0, 0.0)], (10.0, 200.0), Dir::Up),
            Some(t(300.0, 0.0))
        );
    }

    #[test]
    fn skips_the_element_under_the_cursor() {
        let targets = [t(0.0, 0.0), t(0.0, 50.0)];
        assert_eq!(next(&targets, (10.0, 10.0), Dir::Down), Some(t(0.0, 50.0)));
    }
}
