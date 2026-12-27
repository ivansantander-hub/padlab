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
    pub fn covers(&self, other: &Target) -> bool {
        self.contains((other.x, other.y)) && self.contains((other.x + other.w, other.y + other.h))
    }

    /// The part of it that is in `view`; empty when none is.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    fn within(&self, view: &Target) -> Target {
        let (x, y) = (self.x.max(view.x), self.y.max(view.y));
        Target {
            x,
            y,
            w: ((self.x + self.w).min(view.x + view.w) - x).max(0.0),
            h: ((self.y + self.h).min(view.y + view.h) - y).max(0.0),
        }
    }

    fn contains(&self, (x, y): (f64, f64)) -> bool {
        x >= self.x && x <= self.x + self.w && y >= self.y && y <= self.y + self.h
    }
}

/// The least a line of text takes up, in points.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const LINE: f64 = 16.0;

/// The first and the last line of a text of several.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn ends(text: Target) -> [Target; 2] {
    let first = Target { h: LINE, ..text };
    let y = text.y + text.h - LINE;
    [first, Target { y, ..first }]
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
pub use mac::{cursor, drag, in_sight, targets, warp};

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
pub(crate) mod mac {
    use std::ffi::c_void;

    use objc2::rc::{Retained, autoreleasepool};
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::{NSNumber, NSPoint, NSString};

    use super::{LINE, Target, ends};
    use crate::touch::{Kind, Thing};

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
        fn AXUIElementPerformAction(element: CFTypeRef, action: CFTypeRef) -> i32;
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
        fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
        fn CFNumberGetTypeID() -> usize;
        fn CFBooleanGetTypeID() -> usize;
        fn CFBooleanGetValue(value: CFTypeRef) -> bool;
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
        // A test reads one that stays behind.
        #[cfg(test)]
        if let Some(pid) = std::env::var("PADLAB_FRONT")
            .ok()
            .and_then(|p| p.parse().ok())
        {
            return Some(pid);
        }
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
        /// The other attributes asked for, as text.
        texts: Vec<String>,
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
            let texts = (4..CFArrayGetCount(values.0)).map(|i| text_of(item(i)));
            let texts = texts.collect();
            Some(Node {
                texts,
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

    /// A read of a window for what can be clicked in it.
    struct Look {
        names: Cf,
        bounds: Target,
        /// For the cursor, which goes to the middle of what it finds, and not for jump mode. A
        /// link of several lines counts as its first and its last one, as its middle may fall
        /// between two; and a cell or a row of a page counts only when it says it can be pressed.
        to_pull: bool,
        visited: usize,
        out: Vec<Target>,
    }

    impl Look {
        fn walk(
            &mut self,
            element: CFTypeRef,
            depth: usize,
            clickable_parent: Option<Target>,
            in_page: bool,
        ) {
            if depth > MAX_DEPTH || self.visited >= MAX_NODES {
                return;
            }
            self.visited += 1;
            let Some(node) = read(element, &self.names) else {
                return;
            };
            let mut parent = clickable_parent;
            if let Some(frame) = node.frame {
                // Off-screen (scrolled away) subtrees are skipped whole.
                let bounds = &self.bounds;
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
                let only_a_table = self.to_pull && in_page && matches!(role, "AXRow" | "AXCell");
                let clickable = CLICKABLE.contains(&role) && !only_a_table;
                let may_be = PRESSABLE.contains(&role) || only_a_table;
                if big_enough && (clickable || may_be && pressable(element)) {
                    let in_view = !self.to_pull || self.bounds.contains(frame.center());
                    if !duplicate && in_view {
                        self.found(&node, frame);
                    }
                    // What is in a row, a cell or a card is still worth reaching; a button's
                    // insides are not.
                    let card = frame.w > 120.0 && frame.h > 48.0 && role != "AXTextArea";
                    if clickable && !card && !matches!(role, "AXRow" | "AXCell") {
                        return;
                    }
                    parent = Some(frame);
                }
            }
            let in_page = in_page || node.role == "AXWebArea";
            // What is scrolled past its edge (under the browser's bar) is still in the tree.
            let around = self.bounds;
            if let Some(view) = node.frame.filter(|_| node.role == "AXScrollArea") {
                self.bounds = around.within(&view);
            }
            for child in &node.children {
                self.walk(*child, depth + 1, parent, in_page);
            }
            self.bounds = around;
        }

        fn found(&mut self, node: &Node, frame: Target) {
            let lines = self.to_pull && node.role == "AXLink" && frame.h > 2.0 * LINE;
            let text = |child: &CFTypeRef| {
                read(*child, &self.names).is_some_and(|c| c.role == "AXStaticText")
            };
            if lines && !node.children.is_empty() && node.children.iter().all(text) {
                self.out.extend(ends(frame));
            } else {
                self.out.push(frame);
            }
        }
    }

    /// Clickable elements of the front app's focused window (and its menu bar), on screen.
    pub fn targets() -> Vec<Target> {
        frontmost_pid()
            .map(|pid| scan(pid, false).0)
            .unwrap_or_default()
    }

    /// The same without those under another window, an open menu too.
    pub fn in_sight() -> Vec<Target> {
        let Some(pid) = frontmost_pid() else {
            return Vec::new();
        };
        let (mut targets, window) = scan(pid, true);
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

    /// The app's element, with its tree built.
    fn open_tree(pid: i32) -> Cf {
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
        app
    }

    /// A value as text; empty when it is of another kind.
    ///
    /// # Safety
    /// `value` is a live CoreFoundation object.
    unsafe fn text_of(value: CFTypeRef) -> String {
        const SINT64: isize = 4;
        // SAFETY: the type is checked before it is read.
        unsafe {
            let kind = CFGetTypeID(value);
            if kind == objc2_core_string_type() {
                let s: &NSString = &*value.cast::<NSString>();
                s.to_string()
            } else if kind == CFBooleanGetTypeID() {
                String::from(if CFBooleanGetValue(value) { "1" } else { "0" })
            } else if kind == CFNumberGetTypeID() {
                let mut number = 0_i64;
                CFNumberGetValue(value, SINT64, std::ptr::from_mut(&mut number).cast());
                number.to_string()
            } else {
                String::new()
            }
        }
    }

    fn attributes(names: &[&str]) -> Cf {
        let names: Vec<Retained<NSString>> = names.iter().map(|n| cfstr(n)).collect();
        let refs: Vec<&NSString> = names.iter().map(|n| &**n).collect();
        let array = objc2_foundation::NSArray::from_slice(&refs);
        // Keep the NSArray alive through the `Cf` without taking ownership twice.
        Cf(Retained::into_raw(array).cast_const().cast())
    }

    /// The window in front, read: what it holds and how to use it.
    pub(crate) struct Page {
        app: Cf,
        pub(crate) title: String,
        pub(crate) things: Vec<Thing>,
        elements: Vec<Cf>,
        frames: Vec<Target>,
        /// Where the window is.
        pub(crate) frame: Option<Target>,
    }

    /// What has the keyboard, when it is a text.
    pub(crate) struct Writing {
        pub(crate) text: String,
        pub(crate) chosen: String,
    }

    /// The commands of the menu bar of the app in front that can be used now, as «File › Save».
    pub(crate) fn read_menus() -> Option<Page> {
        const MENU_ITEM: [&str; 6] = [
            "AXRole",
            "AXPosition",
            "AXSize",
            "AXChildren",
            "AXTitle",
            "AXEnabled",
        ];
        let pid = frontmost_pid()?;
        autoreleasepool(|_| {
            let app = open_tree(pid);
            let names = attributes(&MENU_ITEM);
            let bar = attribute(app.0, "AXMenuBar")?;
            let node = read(bar.0, &names)?;
            let mut page = Page::new(app, String::new(), None);
            let mut visited = 0;
            // The first one is Apple's, the same everywhere.
            for menu in node.children.iter().skip(1) {
                page.commands(*menu, &names, "", &mut visited);
            }
            Some(page)
        })
    }

    /// Its text, title, description, value, subrole and placeholder follow the four of jump mode.
    const READ: [&str; 9] = [
        "AXRole",
        "AXPosition",
        "AXSize",
        "AXChildren",
        "AXTitle",
        "AXDescription",
        "AXValue",
        "AXSubrole",
        "AXPlaceholderValue",
    ];

    /// Reads the window in front. `all`: also what is scrolled out of sight.
    pub(crate) fn read_page(all: bool) -> Option<Page> {
        let pid = frontmost_pid()?;
        autoreleasepool(|_| {
            let app = open_tree(pid);
            let names = attributes(&READ);
            let window = attribute(app.0, "AXFocusedWindow")?;
            let node = read(window.0, &names)?;
            let bounds = node.frame.filter(|_| !all);
            let title = node.texts.first().cloned().unwrap_or_default();
            let mut page = Page::new(app, title, node.frame);
            let mut visited = 0;
            page.walk(&node, &names, bounds.as_ref(), 0, &mut visited, false);
            Some(page)
        })
    }

    impl Page {
        const fn new(app: Cf, title: String, frame: Option<Target>) -> Self {
            Self {
                app,
                title,
                things: Vec::new(),
                elements: Vec::new(),
                frames: Vec::new(),
                frame,
            }
        }

        fn commands(&mut self, item: CFTypeRef, names: &Cf, path: &str, visited: &mut usize) {
            *visited += 1;
            let Some(node) = read(item, names).filter(|_| *visited < MAX_NODES) else {
                return;
            };
            let title = node.texts.first().cloned().unwrap_or_default();
            // The menu itself has no name; what holds it does.
            let here = match (path, title.as_str()) {
                (path, "") => path.to_string(),
                ("", title) => title.to_string(),
                (path, title) => format!("{path}{}{title}", crate::touch::MENU),
            };
            if !node.children.is_empty() {
                for child in &node.children {
                    self.commands(*child, names, &here, visited);
                }
            } else if !title.is_empty()
                && !path.is_empty()
                && node.texts.get(1).is_some_and(|e| e == "1")
            {
                self.things.push(Thing {
                    kind: Kind::Button,
                    label: here,
                    value: String::new(),
                    title: false,
                });
                // SAFETY: a live element; the +1 is released by `Cf`.
                self.elements.push(Cf(unsafe { CFRetain(item) }));
                self.frames.push(Target {
                    x: 0.0,
                    y: 0.0,
                    w: 0.0,
                    h: 0.0,
                });
            }
        }

        /// The text that has the keyboard, and what of it is selected; never a password.
        pub(crate) fn writing(&self) -> Option<Writing> {
            if self.writes_a_secret() {
                return None;
            }
            let focused = attribute(self.app.0, "AXFocusedUIElement")?;
            let text = |name| {
                let value = attribute(focused.0, name);
                // SAFETY: a live value, released after it is read.
                value.map(|v| unsafe { text_of(v.0) }).unwrap_or_default()
            };
            let (text, chosen) = (text("AXValue"), text("AXSelectedText"));
            (!text.is_empty() || !chosen.is_empty()).then_some(Writing { text, chosen })
        }

        /// What is at a point of the screen.
        pub(crate) fn at(&self, x: f64, y: f64) -> Option<&Thing> {
            let inside = |f: &Target| x >= f.x && x <= f.x + f.w && y >= f.y && y <= f.y + f.h;
            let all = self.things.iter().zip(&self.frames);
            let here = all.filter(|(t, f)| t.can_be_pressed() && inside(f));
            here.min_by(|(_, a), (_, b)| (a.w * a.h).total_cmp(&(b.w * b.h)))
                .map(|(t, _)| t)
        }

        fn walk(
            &mut self,
            node: &Node,
            names: &Cf,
            bounds: Option<&Target>,
            depth: usize,
            visited: &mut usize,
            heading: bool,
        ) {
            for child in &node.children {
                *visited += 1;
                if depth > MAX_DEPTH || *visited >= MAX_NODES {
                    return;
                }
                let Some(node) = read(*child, names) else {
                    continue;
                };
                let frame = node.frame.unwrap_or(Target {
                    x: 0.0,
                    y: 0.0,
                    w: 0.0,
                    h: 0.0,
                });
                let outside = bounds.is_some_and(|b| {
                    frame.w > 0.0
                        && (frame.x > b.x + b.w
                            || frame.y > b.y + b.h
                            || frame.x + frame.w < b.x
                            || frame.y + frame.h < b.y)
                });
                if outside {
                    continue;
                }
                let secret = node.texts.get(3).is_some_and(|s| s == "AXSecureTextField");
                let kind = match node.role.as_str() {
                    _ if secret => Some(Kind::Secret),
                    "AXButton"
                    | "AXMenuButton"
                    | "AXMenuItem"
                    | "AXDisclosureTriangle"
                    | "AXTab" => Some(Kind::Button),
                    "AXLink" => Some(Kind::Link),
                    "AXTextField" | "AXTextArea" | "AXSearchField" | "AXComboBox" => {
                        Some(Kind::Field)
                    }
                    "AXCheckBox" | "AXRadioButton" | "AXSwitch" | "AXToggle" => Some(Kind::Check),
                    "AXPopUpButton" => Some(Kind::Choice),
                    "AXStaticText" => Some(Kind::Text),
                    _ => None,
                };
                let is_heading = node.role == "AXHeading";
                let Some(kind) = kind else {
                    self.walk(
                        &node,
                        names,
                        bounds,
                        depth + 1,
                        visited,
                        heading || is_heading,
                    );
                    continue;
                };
                let text = |at: usize| node.texts.get(at).map(|t| t.trim()).unwrap_or_default();
                // A field says its value apart; the rest, whatever names it.
                let field = matches!(kind, Kind::Field | Kind::Secret);
                let named = [text(0), text(1), text(4), if field { "" } else { text(2) }];
                let own = named
                    .into_iter()
                    .find(|t| !t.is_empty())
                    .unwrap_or_default();
                let mut label: String = own.split_whitespace().collect::<Vec<_>>().join(" ");
                let mut inside = Inside::default();
                let holds = matches!(kind, Kind::Button | Kind::Link | Kind::Check);
                if holds && (label.is_empty() || kind == Kind::Link) {
                    inside.look(&node, names, 0, visited);
                }
                if label.is_empty() {
                    label = inside.text.trim().to_string();
                }
                if label.is_empty() && !field {
                    continue;
                }
                let value = match kind {
                    Kind::Field | Kind::Choice | Kind::Check => text(2).to_string(),
                    _ => String::new(),
                };
                self.things.push(Thing {
                    kind,
                    label,
                    value,
                    title: kind == Kind::Link && (heading || inside.heading),
                });
                // SAFETY: a live element; the +1 is released by `Cf`.
                self.elements.push(Cf(unsafe { CFRetain(*child) }));
                self.frames.push(frame);
            }
        }

        fn does(&self, at: usize, action: &str) -> bool {
            let action = cfstr(action);
            let Some(element) = self.elements.get(at) else {
                return false;
            };
            // SAFETY: valid element and CFString.
            unsafe { AXUIElementPerformAction(element.0, Retained::as_ptr(&action).cast()) == 0 }
        }

        pub(crate) fn press(&self, at: usize) -> bool {
            self.does(at, "AXScrollToVisible");
            self.does(at, "AXPress")
        }

        /// Where to click when it cannot be pressed.
        pub(crate) fn middle(&self, at: usize) -> Option<(f64, f64)> {
            let frame = self.frames.get(at).filter(|f| f.w > 0.0)?;
            Some(frame.center())
        }

        /// Where it is on the screen.
        pub(crate) fn frame_of(&self, at: usize) -> Option<Target> {
            self.frames.get(at).filter(|f| f.w > 0.0).copied()
        }

        /// Puts the keyboard in a field.
        pub(crate) fn focus(&self, at: usize) -> bool {
            self.does(at, "AXScrollToVisible");
            let Some(element) = self.elements.get(at) else {
                return false;
            };
            let (name, yes) = (cfstr("AXFocused"), NSNumber::new_bool(true));
            // SAFETY: valid element, CFString attribute and CFBoolean value.
            unsafe {
                AXUIElementSetAttributeValue(
                    element.0,
                    Retained::as_ptr(&name).cast(),
                    Retained::as_ptr(&yes).cast(),
                ) == 0
            }
        }

        /// Whether what has the keyboard is a password.
        pub(crate) fn writes_a_secret(&self) -> bool {
            let names = attributes(&READ);
            let focused = attribute(self.app.0, "AXFocusedUIElement");
            let node = focused.as_ref().and_then(|f| read(f.0, &names));
            node.is_some_and(|n| n.texts.get(3).is_some_and(|s| s == "AXSecureTextField"))
        }
    }

    /// What a button or a link says inside.
    #[derive(Default)]
    struct Inside {
        text: String,
        heading: bool,
    }

    impl Inside {
        fn look(&mut self, node: &Node, names: &Cf, depth: usize, visited: &mut usize) {
            const DEEP: usize = 6;
            const LONG: usize = 120;
            for child in &node.children {
                *visited += 1;
                if depth > DEEP || self.text.len() > LONG || *visited >= MAX_NODES {
                    return;
                }
                let Some(node) = read(*child, names) else {
                    continue;
                };
                self.heading |= node.role == "AXHeading";
                let says = [2, 0, 1].into_iter().find_map(|at| {
                    let text = node.texts.get(at)?.trim();
                    (!text.is_empty()).then(|| text.to_string())
                });
                match says {
                    Some(text) => {
                        self.text.push_str(&text);
                        self.text.push(' ');
                    }
                    None => self.look(&node, names, depth + 1, visited),
                }
            }
        }
    }

    /// The clickable elements of an app's focused window, and where that window is.
    fn scan(pid: i32, to_pull: bool) -> (Vec<Target>, Option<Target>) {
        autoreleasepool(|_| {
            let app = open_tree(pid);
            let names = attributes(&["AXRole", "AXPosition", "AXSize", "AXChildren"]);
            let Some(window) = attribute(app.0, "AXFocusedWindow") else {
                return (Vec::new(), None);
            };
            let frame = read(window.0, &names).and_then(|n| n.frame);
            let bounds = frame.unwrap_or(Target {
                x: -1e5,
                y: -1e5,
                w: 2e5,
                h: 2e5,
            });
            let mut look = Look {
                names,
                bounds,
                to_pull,
                visited: 0,
                out: Vec::new(),
            };
            look.walk(window.0, 0, None, false);
            (look.out, frame)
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

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventCreateMouseEvent(
            source: *const c_void,
            kind: u32,
            point: NSPoint,
            button: u32,
        ) -> *mut c_void;
        fn CGEventPost(tap: u32, event: *mut c_void);
    }

    /// Takes what is at a point to another one, with the left button held.
    pub fn drag(from: (f64, f64), to: (f64, f64)) {
        const DOWN: u32 = 1;
        const UP: u32 = 2;
        const DRAGGED: u32 = 6;
        const STEPS: u32 = 24;
        let send = |kind, (x, y)| {
            // SAFETY: a plain Quartz event (+1, released here).
            unsafe {
                let event = CGEventCreateMouseEvent(std::ptr::null(), kind, NSPoint::new(x, y), 0);
                if !event.is_null() {
                    CGEventPost(0, event);
                    CFRelease(event);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(12));
        };
        warp(from.0, from.1);
        send(DOWN, from);
        for step in 1..=STEPS {
            let part = f64::from(step) / f64::from(STEPS);
            let at = |a: f64, b: f64| (b - a).mul_add(part, a);
            send(DRAGGED, (at(from.0, to.0), at(from.1, to.1)));
        }
        send(UP, to);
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
    fn what_scrolled_under_the_bar_is_out_of_the_page() {
        let window = Target {
            x: 0.0,
            y: 30.0,
            w: 900.0,
            h: 700.0,
        };
        let page = window.within(&Target {
            y: 110.0,
            h: 5000.0,
            ..window
        });
        assert_eq!((page.y, page.y + page.h), (110.0, 730.0));
        assert!(!page.contains(t(100.0, 60.0).center()));
        assert!(page.contains(t(100.0, 200.0).center()));
        let away = window.within(&Target {
            x: 2000.0,
            ..window
        });
        assert_eq!(away.w, 0.0);
    }

    #[test]
    fn a_link_of_two_lines_is_its_two_lines() {
        let link = Target {
            x: 10.0,
            y: 100.0,
            w: 600.0,
            h: 43.0,
        };
        let [first, last] = ends(link);
        assert_eq!((first.y, first.h), (100.0, LINE));
        assert_eq!((last.y, last.y + last.h), (127.0, 143.0));
        assert!(link.covers(&first) && link.covers(&last));
    }

    #[test]
    fn skips_the_element_under_the_cursor() {
        let targets = [t(0.0, 0.0), t(0.0, 50.0)];
        assert_eq!(next(&targets, (10.0, 10.0), Dir::Down), Some(t(0.0, 50.0)));
    }
}
