//! The LB switcher: open apps (most recent first) and, inside each, what can be switched to —
//! windows, browser tabs, Orca terminals and worktrees.
//!
//! Listing apps is fast (it runs when the panel opens); an app's entries can take a few hundred
//! milliseconds (AppleScript, the Orca CLI), so they are fetched on a worker thread.

// Most of this module feeds the macOS backend; elsewhere it only builds (portable stubs).
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]
use crate::letters::Letters;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppInfo {
    pub name: String,
    pub pid: i32,
    pub bundle: String,
    /// Where the app's bundle is (`/Applications/Orca.app`), to recognize its helper processes.
    pub path: String,
    /// The app's icon, premultiplied RGBA, `ICON` pixels square.
    pub icon: Option<std::sync::Arc<Vec<u8>>>,
}

impl AppInfo {
    /// An installed app that is not open: it has no process yet, only a negative stand-in pid
    /// that keeps it apart from the others in the panel.
    pub const fn is_closed(&self) -> bool {
        self.pid < 0
    }
}

/// Side of the app icons, in pixels (drawn at half that in points on a Retina screen).
pub const ICON: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// The window at this index of the app's Accessibility window list.
    Window {
        pid: i32,
        index: usize,
        title: String,
    },
    /// A Chromium or Safari tab, 1-based like AppleScript.
    Tab {
        pid: i32,
        bundle: String,
        window: usize,
        tab: usize,
    },
    OrcaTerminal {
        pid: i32,
        handle: String,
    },
    OrcaWorktree {
        pid: i32,
        id: String,
    },
}

impl Target {
    /// The app the target belongs to.
    pub const fn pid(&self) -> i32 {
        match self {
            Target::Window { pid, .. }
            | Target::Tab { pid, .. }
            | Target::OrcaTerminal { pid, .. }
            | Target::OrcaWorktree { pid, .. } => *pid,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The name the system gives it (window or tab title, terminal title…); empty when it has
    /// none, and [`Entry::title`] shows a translated fallback instead.
    pub label: String,
    pub kind: EntryKind,
    /// Extra context shown in a fainter color (the tab's site, the terminal's workspace…).
    pub detail: String,
    /// A window that is minimized (shown as a translated note under its title).
    pub minimized: bool,
    /// This entry is what the app is showing right now.
    pub current: bool,
    /// A Claude session in this entry finished or needs you.
    pub claude: Option<crate::claude_hooks::Event>,
    pub target: Target,
}

/// What an entry is. Stored as an id; the interface translates it when drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    Window,
    Tab,
    Terminal,
    Worktree,
}

impl std::fmt::Display for EntryKind {
    /// The English id, for logs and the command line.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Window => "window",
            Self::Tab => "tab",
            Self::Terminal => "terminal",
            Self::Worktree => "worktree",
        })
    }
}

impl Entry {
    /// The title to show: the system's name, or a translated fallback when it has none.
    pub fn title(&self) -> std::borrow::Cow<'_, str> {
        if !self.label.is_empty() {
            return self.label.as_str().into();
        }
        match (&self.target, self.kind) {
            (Target::Window { index, .. }, _) => {
                t!("switcher.untitled_window", number = index + 1).into()
            }
            (_, EntryKind::Terminal) => t!("switcher.untitled_terminal").into(),
            _ => std::borrow::Cow::Borrowed(""),
        }
    }

    /// The fainter second line: the detail, or a translated note for a minimized window.
    pub fn subtitle(&self) -> std::borrow::Cow<'_, str> {
        if self.minimized {
            t!("switcher.minimized").into()
        } else {
            self.detail.as_str().into()
        }
    }
}

/// What the LB panel shows and where its selection is. Lives in the controller mode status so the UI can
/// draw it; the controller mode thread moves the selection and the fetch threads fill `entries`.
#[derive(Clone, Debug, Default)]
pub struct Picker {
    pub apps: Vec<AppInfo>,
    /// Selected app.
    pub app: usize,
    /// Loaded entries per app pid.
    pub entries: std::collections::HashMap<i32, Vec<Entry>>,
    /// Apps whose entries are being fetched.
    pub loading: std::collections::HashSet<i32>,
    /// Selected entry inside the selected app.
    pub entry: usize,
    /// The selection is in the right column (entries) instead of the app list.
    pub in_entries: bool,
    /// Where zones 2 (previous app), 3 (frequent) and 4 (the rest) start in `apps`.
    pub zones: [usize; 3],
    /// Apps holding a Claude session that finished or needs you, by pid.
    pub claude: std::collections::HashMap<i32, crate::claude_hooks::Event>,
    /// Where the installed apps that are not open start in `apps`: first the ones you use,
    /// then, from `alphabet`, all the others from A to Z.
    pub closed: usize,
    pub alphabet: usize,
    /// The column of letters has the focus (Left among the closed apps).
    pub index: Option<Letters>,
    /// X was pressed once on the selection: a second X within [`CONFIRM`] closes it.
    pub closing: Option<std::time::Instant>,
}

/// How long the first X waits for the second one.
pub const CONFIRM: std::time::Duration = std::time::Duration::from_secs(3);

/// Where to go when the panel closes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    App(i32),
    Entry(Target),
    /// Open an app that is not running, by its bundle path.
    Open(String),
}

impl Picker {
    /// Starts on the previous app (the second most recent), like ⌘Tab, so a quick hold and
    /// release of LB jumps back and forth between two apps.
    pub fn new(apps: Vec<AppInfo>) -> Self {
        let app = usize::from(apps.len() > 1);
        let n = apps.len();
        Self {
            apps,
            app,
            closed: n,
            alphabet: n,
            ..Self::default()
        }
    }

    /// Adds the installed apps that are not open after the open ones: `used` (ranked by use)
    /// and `rest` (A to Z).
    pub fn add_closed(&mut self, used: Vec<AppInfo>, rest: Vec<AppInfo>) {
        self.closed = self.apps.len();
        self.alphabet = self.closed + used.len();
        self.apps.extend(used);
        self.apps.extend(rest);
    }

    /// Where LT and RT jump: the start of each zone and, among the apps listed A to Z, of each
    /// letter.
    fn stops(&self) -> Vec<usize> {
        let mut stops = vec![0];
        stops.extend(self.zones.iter().copied());
        stops.push(self.closed);
        stops.push(self.alphabet);
        stops.extend(self.letters().iter().map(|(_, at)| *at));
        stops.retain(|&i| i < self.apps.len());
        stops.sort_unstable();
        stops.dedup();
        stops
    }

    /// LT (-1) or RT (+1): to the previous or next zone, or letter among the closed apps.
    pub fn jump(&mut self, direction: i32) {
        if self.apps.is_empty() {
            return;
        }
        self.in_entries = false;
        self.entry = 0;
        let stops = self.stops();
        let target = if direction > 0 {
            stops.iter().copied().find(|&i| i > self.app)
        } else {
            stops.iter().rev().copied().find(|&i| i < self.app)
        };
        if let Some(i) = target {
            self.app = i;
        }
    }

    /// The next zone or letter, and after the last one the first app.
    pub fn jump_on(&mut self) {
        let before = self.app;
        self.jump(1);
        if self.app == before {
            self.app = 0;
        }
    }

    /// The letters of the apps listed A to Z, each with where its apps start.
    pub fn letters(&self) -> Vec<(char, usize)> {
        let names = self.apps.iter().skip(self.alphabet);
        crate::letters::of(names.map(|a| &*a.name), self.alphabet)
    }

    /// Goes to the column of letters, on the selection's (only among the closed apps).
    pub fn open_index(&mut self) -> bool {
        if self.in_entries || self.app < self.closed {
            return false;
        }
        self.index = Letters::open(&self.letters(), self.app);
        self.index.is_some()
    }

    /// Up or down in the column; the list follows.
    pub fn move_index(&mut self, delta: i32) {
        let letters = self.letters();
        if let Some(column) = self.index.as_mut().filter(|_| delta != 0) {
            self.app = column.step(delta, &letters);
            self.entry = 0;
        }
    }

    /// Leaves the column: on the app it reached, or (`back`) on the one it came from.
    pub fn leave_index(&mut self, back: bool) {
        if let Some(column) = self.index.take()
            && back
        {
            self.app = column.cancel();
        }
    }

    /// The letter that starts the selection's group, shown while jumping among closed apps.
    pub fn letter(&self) -> Option<char> {
        (self.app >= self.alphabet)
            .then(|| self.selected_app().map(|a| initial(&a.name)))
            .flatten()
    }

    pub fn selected_app(&self) -> Option<&AppInfo> {
        self.apps.get(self.app)
    }

    pub fn selected_entries(&self) -> Option<&Vec<Entry>> {
        self.selected_app().and_then(|a| self.entries.get(&a.pid))
    }

    /// Moves the selection up (-1) or down (+1) in the focused column, wrapping around.
    pub fn step(&mut self, delta: i32) {
        let wrap = |index: usize, len: usize| -> usize {
            if len == 0 {
                return 0;
            }
            let len = i64::try_from(len).unwrap_or(i64::MAX);
            let next = (i64::try_from(index).unwrap_or(0) + i64::from(delta)).rem_euclid(len);
            usize::try_from(next).unwrap_or(0)
        };
        if self.in_entries {
            let len = self.selected_entries().map_or(0, Vec::len);
            self.entry = wrap(self.entry, len);
        } else {
            self.app = wrap(self.app, self.apps.len());
            self.entry = 0;
        }
    }

    /// Moves into the entries of the selected app (when they are loaded and not empty). In the
    /// app that is already in front its current entry is what you see, so the next one is picked.
    /// Returns whether it moved in (false when the entries are not loaded or there are none).
    pub fn enter(&mut self) -> bool {
        let front = self.app == 0;
        let Some(list) = self.selected_entries().filter(|l| !l.is_empty()) else {
            return false;
        };
        let current = list.iter().position(|e| e.current);
        let claude = list.iter().position(|e| e.claude.is_some());
        let entry = match (claude, current) {
            (Some(i), _) => i,
            (None, Some(i)) if front => (i + 1) % list.len(),
            (None, Some(i)) => i,
            (None, None) => 0,
        };
        self.entry = entry;
        self.in_entries = true;
        true
    }

    pub fn back(&mut self) {
        self.in_entries = false;
    }

    /// What X would close, and how to say it: the selected entry (window, tab, terminal) or,
    /// in the app list, the app. Worktrees are not closed from here (that would delete them).
    pub fn closable(&self) -> Option<(Choice, &'static str)> {
        let choice = self.choice()?;
        let label = match &choice {
            Choice::Open(_) => return None,
            Choice::App(_) => t!("switcher.close_app"),
            Choice::Entry(Target::Window { .. }) => t!("switcher.close_window"),
            Choice::Entry(Target::Tab { .. }) => t!("switcher.close_tab"),
            Choice::Entry(Target::OrcaTerminal { .. }) => t!("switcher.close_terminal"),
            Choice::Entry(Target::OrcaWorktree { .. }) => return None,
        };
        Some((choice, label))
    }

    /// Whether the first X is waiting for the second.
    pub fn armed(&self, now: std::time::Instant) -> bool {
        self.closing
            .is_some_and(|at| now.duration_since(at) < CONFIRM)
    }

    /// Takes an app that was closed out of the list, keeping the selection on the next one.
    pub fn remove_app(&mut self, pid: i32) {
        let Some(i) = self.apps.iter().position(|a| a.pid == pid) else {
            return;
        };
        self.apps.remove(i);
        self.entries.remove(&pid);
        self.loading.remove(&pid);
        self.claude.remove(&pid);
        for zone in self
            .zones
            .iter_mut()
            .chain([&mut self.closed, &mut self.alphabet])
        {
            if *zone > i {
                *zone -= 1;
            }
        }
        if self.app >= self.apps.len() {
            self.app = self.apps.len().saturating_sub(1);
        }
        self.entry = 0;
        self.in_entries = false;
    }

    /// New entries arrived for an app: keep the selection inside the list.
    pub fn set_entries(&mut self, pid: i32, list: Vec<Entry>) {
        let selected = self.selected_app().is_some_and(|a| a.pid == pid);
        if selected && self.in_entries {
            if list.is_empty() {
                self.in_entries = false;
                self.entry = 0;
            } else {
                self.entry = self.entry.min(list.len() - 1);
            }
        }
        self.loading.remove(&pid);
        self.entries.insert(pid, list);
    }

    pub fn choice(&self) -> Option<Choice> {
        let app = self.selected_app()?;
        if self.in_entries
            && let Some(entry) = self.selected_entries().and_then(|l| l.get(self.entry))
        {
            return Some(Choice::Entry(entry.target.clone()));
        }
        if app.is_closed() {
            return Some(Choice::Open(app.path.clone()));
        }
        Some(Choice::App(app.pid))
    }
}

#[cfg(target_os = "macos")]
pub use mac::{
    activate, app_name, apps, close, entries, front_window, frontmost, go, go_to_session, has_orca,
    installed, open, open_session, running,
};

/// The letter an app is filed under (accents and case folded: «Ópera» goes with O).
pub fn initial(name: &str) -> char {
    let c = name
        .chars()
        .next()
        .unwrap_or('#')
        .to_uppercase()
        .next()
        .unwrap_or('#');
    match c {
        'Á' | 'À' | 'Ä' | 'Â' => 'A',
        'É' | 'È' | 'Ë' | 'Ê' => 'E',
        'Í' | 'Ì' | 'Ï' | 'Î' => 'I',
        'Ó' | 'Ò' | 'Ö' | 'Ô' => 'O',
        'Ú' | 'Ù' | 'Ü' | 'Û' => 'U',
        c if c.is_alphabetic() => c,
        _ => '#',
    }
}

#[cfg(not(target_os = "macos"))]
pub fn installed() -> Vec<AppInfo> {
    Vec::new()
}

#[cfg(not(target_os = "macos"))]
pub fn open(_path: &str) -> Result<(), String> {
    Err(t!("switcher.open_macos_only").into())
}

#[cfg(not(target_os = "macos"))]
pub fn frontmost() -> Option<(i32, String)> {
    None
}

#[cfg(not(target_os = "macos"))]
pub fn running(_pid: i32) -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
pub fn close(_choice: &Choice) -> Result<(), String> {
    Err(t!("switcher.close_macos_only").into())
}

#[cfg(not(target_os = "macos"))]
pub fn app_name(_bundle: &str) -> Option<String> {
    None
}

#[cfg(not(target_os = "macos"))]
pub fn apps() -> Vec<AppInfo> {
    Vec::new()
}

#[cfg(not(target_os = "macos"))]
pub fn entries(_app: &AppInfo) -> Vec<Entry> {
    Vec::new()
}

#[cfg(not(target_os = "macos"))]
pub fn activate(_pid: i32) -> Result<(), String> {
    Err(t!("switcher.macos_only").into())
}

#[cfg(not(target_os = "macos"))]
pub fn go(_target: &Target) -> Result<(), String> {
    Err(t!("switcher.macos_only").into())
}

#[cfg(not(target_os = "macos"))]
pub fn go_to_session(_: &crate::claude_hooks::Origin, _: &str) -> Result<i32, String> {
    Err(t!("switcher.macos_only").into())
}

#[cfg(not(target_os = "macos"))]
pub fn open_session(
    _: &crate::sessions::Job,
    _: &str,
    _: Option<&str>,
    _: Option<TerminalApp>,
) -> Result<i32, String> {
    Err(t!("switcher.macos_only").into())
}

#[cfg(not(target_os = "macos"))]
pub fn has_orca() -> bool {
    false
}

/// Bundle id → AppleScript name of the browsers whose tabs are listed.
const CHROMIUM: &[(&str, &str)] = &[
    ("com.brave.Browser", "Brave Browser"),
    ("com.microsoft.edgemac", "Microsoft Edge"),
    ("com.google.Chrome", "Google Chrome"),
    ("company.thebrowser.Browser", "Arc"),
];
const SAFARI: &str = "com.apple.Safari";

/// Where a session's terminal opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TerminalApp {
    Orca,
    Terminal,
}

pub const ORCA: &str = "com.stablyai.orca";

/// Whether an app is a terminal and nothing else. Orca is not here: it pastes pictures and files
/// itself, and it also has a browser and an editor.
#[cfg(target_os = "macos")]
pub fn only_terminal(bundle: &str) -> bool {
    const TERMINALS: [&str; 7] = [
        "com.apple.Terminal",
        "com.googlecode.iterm2",
        "com.mitchellh.ghostty",
        "com.github.wez.wezterm",
        "net.kovidgoyal.kitty",
        "org.alacritty",
        "dev.warp.Warp-Stable",
    ];
    TERMINALS.contains(&bundle)
}

/// Parses the `window<TAB>tab<TAB>active<TAB>title<TAB>url` lines the tab scripts print.
fn parse_tabs(pid: i32, bundle: &str, text: &str) -> Vec<Entry> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(5, '\t');
            let window = parts.next()?.trim().parse().ok()?;
            let tab = parts.next()?.trim().parse().ok()?;
            let active = parts.next()?.trim() == "1";
            let title = parts.next()?.trim().to_string();
            let url = parts.next().unwrap_or("").trim();
            Some(Entry {
                label: if title.is_empty() {
                    url.to_string()
                } else {
                    title
                },
                kind: EntryKind::Tab,
                detail: site(url),
                minimized: false,
                current: active && window == 1,
                claude: None,
                target: Target::Tab {
                    pid,
                    bundle: bundle.to_string(),
                    window,
                    tab,
                },
            })
        })
        .collect()
}

/// Whether the tabs of this app can be asked for.
pub fn is_browser(bundle: &str) -> bool {
    bundle == SAFARI || CHROMIUM.iter().any(|(id, _)| *id == bundle)
}

/// `https://www.example.com/a/b` → `example.com`.
fn site(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

/// The last path component, used to name an Orca workspace by its folder.
fn folder(path: &str) -> String {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(path)
        .to_string()
}

/// Orca's `terminal list` and `worktree list` JSON → entries: live terminals first, then the
/// worktrees (archived ones left out).
fn parse_orca(pid: i32, terminals: &str, worktrees: &str) -> Vec<Entry> {
    let mut out = Vec::new();
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(terminals)
        && let Some(list) = value["result"]["terminals"].as_array()
    {
        for t in list {
            if t["orphaned"].as_bool() == Some(true) {
                continue;
            }
            let Some(handle) = t["handle"].as_str() else {
                continue;
            };
            out.push(Entry {
                label: t["title"].as_str().unwrap_or_default().to_string(),
                kind: EntryKind::Terminal,
                detail: folder(t["worktreePath"].as_str().unwrap_or("")),
                minimized: false,
                current: false,
                claude: None,
                target: Target::OrcaTerminal {
                    pid,
                    handle: handle.to_string(),
                },
            });
        }
    }
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(worktrees)
        && let Some(list) = value["result"]["worktrees"].as_array()
    {
        for w in list {
            if w["isArchived"].as_bool() == Some(true) {
                continue;
            }
            let Some(id) = w["id"].as_str() else { continue };
            let path = w["path"].as_str().unwrap_or("");
            let name = w["displayName"].as_str().unwrap_or("").to_string();
            out.push(Entry {
                label: if name.is_empty() { folder(path) } else { name },
                kind: EntryKind::Worktree,
                detail: folder(path),
                minimized: false,
                current: false,
                claude: None,
                target: Target::OrcaWorktree {
                    pid,
                    id: id.to_string(),
                },
            });
        }
    }
    out
}

/// The open Orca terminal whose title is this session's (titles may keep Claude's hyphens).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn tab_named(list: &serde_json::Value, name: &str) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    let shows = |t: &&serde_json::Value| {
        let title = t["title"].as_str().unwrap_or_default().replace('-', " ");
        let title = title.trim_start_matches(|c: char| !c.is_alphanumeric());
        t["connected"].as_bool() == Some(true) && title == name.replace('-', " ")
    };
    let found = list["result"]["terminals"].as_array()?.iter().find(shows)?;
    found["handle"].as_str().map(str::to_string)
}

#[cfg(target_os = "macos")]
pub(crate) mod mac {
    use std::ffi::{c_char, c_void};
    use std::process::Command;

    use objc2::rc::autoreleasepool;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::{NSNumber, NSPoint, NSRect, NSSize, NSString};

    use super::{
        AppInfo, CHROMIUM, Choice, Entry, EntryKind, ICON, ORCA, SAFARI, Target, TerminalApp,
        parse_orca, parse_tabs,
    };

    type CFTypeRef = *const c_void;

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
        fn AXUIElementCopyAttributeValue(
            element: CFTypeRef,
            attribute: CFTypeRef,
            value: *mut CFTypeRef,
        ) -> i32;
        fn AXUIElementSetAttributeValue(
            element: CFTypeRef,
            attribute: CFTypeRef,
            value: CFTypeRef,
        ) -> i32;
        fn AXUIElementPerformAction(element: CFTypeRef, action: CFTypeRef) -> i32;
        fn AXValueCreate(kind: u32, value: *const c_void) -> CFTypeRef;
        fn AXValueGetValue(value: CFTypeRef, kind: u32, out: *mut c_void) -> bool;
        fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> CFTypeRef;
        fn CGColorSpaceCreateDeviceRGB() -> CFTypeRef;
        fn CGBitmapContextCreate(
            data: *mut c_void,
            width: usize,
            height: usize,
            bits_per_component: usize,
            bytes_per_row: usize,
            space: CFTypeRef,
            info: u32,
        ) -> CFTypeRef;
        fn CGContextDrawImage(context: CFTypeRef, rect: NSRect, image: CFTypeRef);
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(cf: CFTypeRef);
        fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
        fn CFEqual(a: CFTypeRef, b: CFTypeRef) -> u8;
        fn CFGetTypeID(cf: CFTypeRef) -> usize;
        fn CFArrayGetTypeID() -> usize;
        fn CFStringGetTypeID() -> usize;
        fn CFBooleanGetTypeID() -> usize;
        fn CFBooleanGetValue(boolean: CFTypeRef) -> bool;
        fn CFArrayGetCount(array: CFTypeRef) -> isize;
        fn CFArrayGetValueAtIndex(array: CFTypeRef, index: isize) -> CFTypeRef;
        fn CFDictionaryGetValue(dict: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
        fn CFNumberGetValue(number: CFTypeRef, kind: isize, out: *mut c_void) -> bool;
        fn CFStringGetCString(
            string: CFTypeRef,
            buffer: *mut c_char,
            size: isize,
            encoding: u32,
        ) -> bool;
    }

    const UTF8: u32 = 0x0800_0100;
    const NUMBER_SINT64: isize = 4;
    const ON_SCREEN_ONLY: u32 = 1;
    const EXCLUDE_DESKTOP: u32 = 16;

    /// An owned CoreFoundation reference, released on drop.
    struct Cf(CFTypeRef);

    impl Drop for Cf {
        fn drop(&mut self) {
            // SAFETY: every `Cf` holds a +1 reference from a Create/Copy/Retain call.
            unsafe { CFRelease(self.0) }
        }
    }

    fn cfstr(text: &str) -> objc2::rc::Retained<NSString> {
        NSString::from_str(text)
    }

    fn attribute(element: CFTypeRef, name: &str) -> Option<Cf> {
        let name = cfstr(name);
        let mut value: CFTypeRef = std::ptr::null();
        // SAFETY: valid element and CFString (toll-free bridged); the value is +1 on success.
        let status = unsafe {
            AXUIElementCopyAttributeValue(
                element,
                objc2::rc::Retained::as_ptr(&name).cast(),
                &mut value,
            )
        };
        (status == 0 && !value.is_null()).then(|| Cf(value))
    }

    fn set_bool(element: CFTypeRef, name: &str, on: bool) -> i32 {
        let name = cfstr(name);
        let value = NSNumber::new_bool(on);
        // SAFETY: an NSNumber bool is the CFBoolean singleton; both objects outlive the call.
        unsafe {
            AXUIElementSetAttributeValue(
                element,
                objc2::rc::Retained::as_ptr(&name).cast(),
                objc2::rc::Retained::as_ptr(&value).cast(),
            )
        }
    }

    fn perform(element: CFTypeRef, action: &str) -> i32 {
        let action = cfstr(action);
        // SAFETY: valid element and CFString action name.
        unsafe { AXUIElementPerformAction(element, objc2::rc::Retained::as_ptr(&action).cast()) }
    }

    fn array(value: &Cf) -> Vec<Cf> {
        // SAFETY: the type is checked first; each item is retained so it outlives the array.
        unsafe {
            if CFGetTypeID(value.0) != CFArrayGetTypeID() {
                return Vec::new();
            }
            (0..CFArrayGetCount(value.0))
                .map(|i| Cf(CFRetain(CFArrayGetValueAtIndex(value.0, i))))
                .collect()
        }
    }

    fn string(value: CFTypeRef) -> String {
        let mut buffer = vec![0 as c_char; 1024];
        // SAFETY: the type is checked; the buffer size is passed so the copy cannot overflow.
        let ok = unsafe {
            !value.is_null()
                && CFGetTypeID(value) == CFStringGetTypeID()
                && CFStringGetCString(value, buffer.as_mut_ptr(), 1024, UTF8)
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

    fn string_attribute(element: CFTypeRef, name: &str) -> String {
        attribute(element, name).map_or_else(String::new, |v| string(v.0))
    }

    fn bool_attribute(element: CFTypeRef, name: &str) -> bool {
        attribute(element, name).is_some_and(|v| {
            // SAFETY: the type is checked before reading the boolean.
            unsafe { CFGetTypeID(v.0) == CFBooleanGetTypeID() && CFBooleanGetValue(v.0) }
        })
    }

    /// A window of another app.
    pub(crate) struct Window(Cf);

    impl Window {
        const POINT: u32 = 1;
        const SIZE: u32 = 2;

        /// The windows of an app, the last used first.
        pub(crate) fn of(pid: i32) -> Vec<Self> {
            // SAFETY: a plain constructor; it returns a +1 reference for any pid.
            let app = Cf(unsafe { AXUIElementCreateApplication(pid) });
            standard_windows(&app).into_iter().map(Self).collect()
        }

        /// Two numbers of the window: a point or a size.
        fn pair(&self, name: &str, kind: u32) -> Option<[f64; 2]> {
            let value = attribute(self.0.0, name)?;
            let mut out = [0.0_f64; 2];
            // SAFETY: CGPoint and CGSize are two doubles, and the call checks the kind.
            unsafe { AXValueGetValue(value.0, kind, out.as_mut_ptr().cast()) }.then_some(out)
        }

        fn set_pair(&self, name: &str, kind: u32, pair: [f64; 2]) {
            let name = cfstr(name);
            // SAFETY: as in `pair`; the value is +1 and released by `Cf`.
            unsafe {
                let value = AXValueCreate(kind, pair.as_ptr().cast());
                if value.is_null() {
                    return;
                }
                let value = Cf(value);
                let name = objc2::rc::Retained::as_ptr(&name).cast();
                AXUIElementSetAttributeValue(self.0.0, name, value.0);
            }
        }

        pub(crate) fn frame(&self) -> Option<crate::arrange::Frame> {
            let [x, y] = self.pair("AXPosition", Self::POINT)?;
            let [w, h] = self.pair("AXSize", Self::SIZE)?;
            Some(crate::arrange::Frame { x, y, w, h })
        }

        pub(crate) fn set_frame(&self, to: &crate::arrange::Frame) {
            self.set_pair("AXPosition", Self::POINT, [to.x, to.y]);
            self.set_pair("AXSize", Self::SIZE, [to.w, to.h]);
        }

        pub(crate) fn is_full(&self) -> bool {
            bool_attribute(self.0.0, "AXFullScreen")
        }

        pub(crate) fn set_full(&self, on: bool) -> bool {
            set_bool(self.0.0, "AXFullScreen", on) == 0
        }

        pub(crate) fn is_minimized(&self) -> bool {
            bool_attribute(self.0.0, "AXMinimized")
        }

        /// Out of the Dock, if it was there.
        pub(crate) fn show(&self) {
            if self.is_minimized() {
                set_bool(self.0.0, "AXMinimized", false);
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
        }

        pub(crate) fn minimize(&self) -> bool {
            set_bool(self.0.0, "AXMinimized", true) == 0
        }

        /// With its close button, so it can offer to save.
        pub(crate) fn close(&self) -> bool {
            let button = attribute(self.0.0, "AXCloseButton");
            button.is_some_and(|b| perform(b.0, "AXPress") == 0)
        }

        /// Above the other windows of its app.
        pub(crate) fn raise(&self) {
            perform(self.0.0, "AXRaise");
        }
    }

    /// A control of another app, found by its identifier or its description.
    pub(crate) struct Control(Cf);

    impl Control {
        /// The first one that `is` it, among everything the app shows now. It gets the identifier
        /// and the description.
        pub(crate) fn find(bundle: &str, is: &dyn Fn(&str, &str) -> bool) -> Option<Self> {
            let pid = pid_of(bundle)?;
            // SAFETY: a plain constructor; it returns a +1 reference for any pid.
            let app = Cf(unsafe { AXUIElementCreateApplication(pid) });
            within(app, is, 0).map(Self)
        }

        pub(crate) fn press(&self) -> bool {
            perform(self.0.0, "AXPress") == 0
        }
    }

    fn within(element: Cf, is: &dyn Fn(&str, &str) -> bool, depth: u8) -> Option<Cf> {
        let says = |name| string_attribute(element.0, name);
        if is(&says("AXIdentifier"), &says("AXDescription")) {
            return Some(element);
        }
        if depth > 12 {
            return None;
        }
        // The menu bar's own icons hang from it apart from its windows.
        let children = attribute(element.0, "AXChildren");
        let children = children.as_ref().map(array).unwrap_or_default();
        let mut children = children.into_iter();
        children.find_map(|child| within(child, is, depth + 1))
    }

    pub(crate) fn pid_of(bundle: &str) -> Option<i32> {
        autoreleasepool(|_| {
            let bundle = cfstr(bundle);
            // SAFETY: documented NSRunningApplication selectors; pointers checked.
            unsafe {
                let apps: *mut AnyObject = msg_send![
                    class!(NSRunningApplication),
                    runningApplicationsWithBundleIdentifier: &*bundle
                ];
                let app: *mut AnyObject = msg_send![apps.as_ref()?, firstObject];
                Some(msg_send![app.as_ref()?, processIdentifier])
            }
        })
    }

    /// Owner pids of the on-screen windows, front to back.
    fn window_order() -> Vec<i32> {
        let mut order = Vec::new();
        for (pid, _) in windows_in_order() {
            if !order.contains(&pid) {
                order.push(pid);
            }
        }
        order
    }

    /// The window you are in, for `screencapture`: the front one of the app in front, or else of
    /// any other app but this one.
    pub fn front_window() -> Option<i64> {
        let ours = i32::try_from(std::process::id()).ok();
        let windows = windows_in_order();
        let front = frontmost_pid();
        let of = |test: &dyn Fn(i32) -> bool| windows.iter().find(|(pid, _)| test(*pid));
        of(&|pid| Some(pid) == front && Some(pid) != ours)
            .or_else(|| of(&|pid| Some(pid) != ours))
            .map(|(_, number)| *number)
    }

    /// The ordinary windows on screen, front to back: owner and number (neither needs the Screen
    /// Recording permission).
    fn windows_in_order() -> Vec<(i32, i64)> {
        windows_at(0)
    }

    /// Whether an app shows a menu of the system on the screen: once closed, its controls can still
    /// be found for a while.
    pub(crate) fn shows_menu(bundle: &str) -> bool {
        const MENU: i64 = 101;
        pid_of(bundle).is_some_and(|pid| windows_at(MENU).iter().any(|(of, _)| *of == pid))
    }

    fn windows_at(layer: i64) -> Vec<(i32, i64)> {
        // SAFETY: Copy call (+1, released by `Cf`); dictionary values are borrowed while it lives.
        unsafe {
            let list = CGWindowListCopyWindowInfo(ON_SCREEN_ONLY | EXCLUDE_DESKTOP, 0);
            if list.is_null() {
                return Vec::new();
            }
            let list = Cf(list);
            let pid_key = cfstr("kCGWindowOwnerPID");
            let layer_key = cfstr("kCGWindowLayer");
            let number_key = cfstr("kCGWindowNumber");
            let mut order = Vec::new();
            for i in 0..CFArrayGetCount(list.0) {
                let dict = CFArrayGetValueAtIndex(list.0, i);
                let read = |key: &NSString| -> Option<i64> {
                    let n = CFDictionaryGetValue(dict, std::ptr::from_ref(key).cast());
                    let mut out = 0_i64;
                    (!n.is_null()
                        && CFNumberGetValue(n, NUMBER_SINT64, std::ptr::from_mut(&mut out).cast()))
                    .then_some(out)
                };
                if read(&layer_key) != Some(layer) {
                    continue;
                }
                if let Some(pid) = read(&pid_key).and_then(|p| i32::try_from(p).ok())
                    && let Some(number) = read(&number_key)
                {
                    order.push((pid, number));
                }
            }
            order
        }
    }

    /// The app's icon rendered to `ICON`² premultiplied RGBA.
    fn icon(app: &AnyObject) -> Option<std::sync::Arc<Vec<u8>>> {
        // SAFETY: documented NSRunningApplication selector.
        let image: *mut AnyObject = unsafe { msg_send![app, icon] };
        // SAFETY: a valid NSImage or null.
        draw_icon(unsafe { image.as_ref()? })
    }

    fn draw_icon(image: &AnyObject) -> Option<std::sync::Arc<Vec<u8>>> {
        const PREMULTIPLIED_LAST: u32 = 1;
        let side = ICON as f64;
        let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(side, side));
        let mut pixels = vec![0_u8; ICON * ICON * 4];
        // SAFETY: documented AppKit/Quartz calls; the bitmap context writes into `pixels`, which is
        // exactly width × height × 4 bytes and outlives the context; created objects are released.
        unsafe {
            let mut proposed = rect;
            let cg: CFTypeRef = msg_send![
                image,
                CGImageForProposedRect: &raw mut proposed,
                context: std::ptr::null_mut::<AnyObject>(),
                hints: std::ptr::null_mut::<AnyObject>()
            ];
            if cg.is_null() {
                return None;
            }
            let space = Cf(CGColorSpaceCreateDeviceRGB());
            let context = CGBitmapContextCreate(
                pixels.as_mut_ptr().cast(),
                ICON,
                ICON,
                8,
                ICON * 4,
                space.0,
                PREMULTIPLIED_LAST,
            );
            if context.is_null() {
                return None;
            }
            let context = Cf(context);
            CGContextDrawImage(context.0, rect, cg);
        }
        Some(std::sync::Arc::new(pixels))
    }

    /// Regular apps (the ones in the Dock), most recently used first; PadLab itself left out.
    pub fn apps() -> Vec<AppInfo> {
        let own = std::process::id();
        let mut list: Vec<AppInfo> = autoreleasepool(|_| {
            // SAFETY: documented NSWorkspace / NSRunningApplication selectors; pointers checked.
            unsafe {
                let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
                let Some(workspace) = workspace.as_ref() else {
                    return Vec::new();
                };
                let running: *mut AnyObject = msg_send![workspace, runningApplications];
                let Some(running) = running.as_ref() else {
                    return Vec::new();
                };
                let count: usize = msg_send![running, count];
                let mut out = Vec::new();
                for i in 0..count {
                    let app: *mut AnyObject = msg_send![running, objectAtIndex: i];
                    let Some(app) = app.as_ref() else { continue };
                    let policy: isize = msg_send![app, activationPolicy];
                    if policy != 0 {
                        continue;
                    }
                    let pid: i32 = msg_send![app, processIdentifier];
                    let bundle: *mut NSString = msg_send![app, bundleIdentifier];
                    let bundle = bundle
                        .as_ref()
                        .map_or_else(String::new, ToString::to_string);
                    if u32::try_from(pid).ok() == Some(own) || bundle == "local.padlab" {
                        continue;
                    }
                    let name: *mut NSString = msg_send![app, localizedName];
                    let url: *mut AnyObject = msg_send![app, bundleURL];
                    let path: *mut NSString = match url.as_ref() {
                        Some(url) => msg_send![url, path],
                        None => std::ptr::null_mut(),
                    };
                    out.push(AppInfo {
                        name: name.as_ref().map_or_else(String::new, ToString::to_string),
                        pid,
                        bundle,
                        path: path.as_ref().map_or_else(String::new, ToString::to_string),
                        icon: icon(app),
                    });
                }
                out
            }
        });
        let order = window_order();
        list.sort_by_key(|app| {
            order
                .iter()
                .position(|p| *p == app.pid)
                .unwrap_or(usize::MAX)
        });
        list
    }

    /// Where apps are installed.
    fn app_folders() -> Vec<std::path::PathBuf> {
        let mut folders: Vec<std::path::PathBuf> = [
            "/Applications",
            "/Applications/Utilities",
            "/System/Applications",
            "/System/Applications/Utilities",
        ]
        .iter()
        .map(std::path::PathBuf::from)
        .collect();
        if let Some(home) = std::env::var_os("HOME") {
            folders.push(std::path::PathBuf::from(home).join("Applications"));
        }
        folders
    }

    /// Reads one installed app: its bundle id, its name as Finder shows it and its icon.
    fn read_app(path: &str, pid: i32) -> Option<AppInfo> {
        autoreleasepool(|_| {
            // SAFETY: documented NSBundle / NSFileManager / NSWorkspace selectors; pointers checked.
            unsafe {
                let ns_path = NSString::from_str(path);
                let bundle: *mut AnyObject = msg_send![class!(NSBundle), bundleWithPath: &*ns_path];
                let bundle = bundle.as_ref()?;
                let id: *mut NSString = msg_send![bundle, bundleIdentifier];
                let id = id.as_ref()?.to_string();
                // Helpers that run without a window (URL handlers, agents) are not opened by hand.
                for key in ["LSUIElement", "LSBackgroundOnly"] {
                    let key = NSString::from_str(key);
                    let value: *mut AnyObject =
                        msg_send![bundle, objectForInfoDictionaryKey: &*key];
                    if let Some(value) = value.as_ref() {
                        let on: bool = msg_send![value, boolValue];
                        if on {
                            return None;
                        }
                    }
                }
                let files: *mut AnyObject = msg_send![class!(NSFileManager), defaultManager];
                let name: *mut NSString = msg_send![files.as_ref()?, displayNameAtPath: &*ns_path];
                let name = name.as_ref()?.to_string();
                let name = name.strip_suffix(".app").unwrap_or(&name).to_string();
                let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
                let image: *mut AnyObject = msg_send![workspace.as_ref()?, iconForFile: &*ns_path];
                Some(AppInfo {
                    name,
                    pid,
                    bundle: id,
                    path: path.to_string(),
                    icon: image.as_ref().and_then(draw_icon),
                })
            }
        })
    }

    /// Every installed app, A to Z, with stand-in negative pids. Read once (icons included,
    /// which takes a moment) and refreshed in the background every ten minutes.
    pub fn installed() -> Vec<AppInfo> {
        use std::sync::{Mutex, atomic::AtomicBool, atomic::Ordering};
        use std::time::{Duration, Instant};
        static CACHE: Mutex<Option<(Instant, Vec<AppInfo>)>> = Mutex::new(None);
        static SCANNING: AtomicBool = AtomicBool::new(false);
        let scan = || {
            let mut seen = std::collections::HashSet::new();
            let mut paths: Vec<String> = app_folders()
                .iter()
                .filter_map(|dir| std::fs::read_dir(dir).ok())
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "app"))
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            paths.sort();
            let mut list: Vec<AppInfo> = Vec::new();
            for path in paths {
                let pid = -1 - i32::try_from(list.len()).unwrap_or(i32::MAX - 1);
                if let Some(app) = read_app(&path, pid)
                    && app.bundle != "local.padlab"
                    && seen.insert(app.bundle.clone())
                {
                    list.push(app);
                }
            }
            list.sort_by_key(|a| a.name.to_lowercase());
            list
        };
        let cached = CACHE.lock().ok().and_then(|c| c.clone());
        match cached {
            Some((at, list)) => {
                if at.elapsed() > Duration::from_secs(600) && !SCANNING.swap(true, Ordering::SeqCst)
                {
                    std::thread::spawn(move || {
                        let fresh = scan();
                        if let Ok(mut c) = CACHE.lock() {
                            *c = Some((Instant::now(), fresh));
                        }
                        SCANNING.store(false, Ordering::SeqCst);
                    });
                }
                list
            }
            None => {
                let list = scan();
                if let Ok(mut c) = CACHE.lock() {
                    *c = Some((Instant::now(), list.clone()));
                }
                list
            }
        }
    }

    /// Opens an app that is not running and waits briefly for it to come to the front.
    pub fn open(path: &str) -> Result<(), String> {
        let out = Command::new("/usr/bin/open")
            .arg(path)
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }

    fn standard_windows(app: &Cf) -> Vec<Cf> {
        attribute(app.0, "AXWindows")
            .map(|w| array(&w))
            .unwrap_or_default()
            .into_iter()
            .filter(|w| {
                let role = string_attribute(w.0, "AXSubrole");
                // In the Dock, a window says it is a dialog.
                let docked = role == "AXDialog" && bool_attribute(w.0, "AXMinimized");
                role.is_empty() || role == "AXStandardWindow" || docked
            })
            .collect()
    }

    fn windows(app: &AppInfo) -> Vec<Entry> {
        // SAFETY: creates the app element (+1, released by `Cf`).
        let element = Cf(unsafe { AXUIElementCreateApplication(app.pid) });
        standard_windows(&element)
            .iter()
            .enumerate()
            .map(|(index, w)| {
                let title = string_attribute(w.0, "AXTitle");
                let minimized = bool_attribute(w.0, "AXMinimized");
                Entry {
                    label: title.clone(),
                    kind: EntryKind::Window,
                    detail: String::new(),
                    minimized,
                    current: index == 0,
                    claude: None,
                    target: Target::Window {
                        pid: app.pid,
                        index,
                        title,
                    },
                }
            })
            .collect()
    }

    fn osascript(script: &str) -> Result<String, String> {
        let out = Command::new("/usr/bin/osascript")
            .args(["-e", script])
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }

    /// Prints one `window<TAB>tab<TAB>active<TAB>title<TAB>url` line per tab. Lists are read in bulk
    /// (one Apple event per window instead of one per tab), and the separator is built outside the
    /// `tell` block because inside it `tab` means the browser's tab class, not the character.
    fn tab_script(app_name: &str, safari: bool) -> String {
        let (titles, active) = if safari {
            ("name of tabs of w", "index of current tab of w")
        } else {
            ("title of tabs of w", "active tab index of w")
        };
        format!(
            r#"set sep to character id 9
set out to ""
tell application "{app_name}"
  set wi to 0
  repeat with w in windows
    set wi to wi + 1
    set titles to {titles}
    set urls to URL of tabs of w
    set act to {active}
    repeat with i from 1 to count of titles
      set a to 0
      if i = act then set a to 1
      set out to out & wi & sep & i & sep & a & sep & (item i of titles) & sep & (item i of urls) & linefeed
    end repeat
  end repeat
end tell
return out"#
        )
    }

    fn browser_name(bundle: &str) -> Option<&'static str> {
        if bundle == SAFARI {
            return Some("Safari");
        }
        CHROMIUM
            .iter()
            .find(|(id, _)| *id == bundle)
            .map(|(_, n)| *n)
    }

    fn orca_cli(pid: i32) -> Option<std::path::PathBuf> {
        autoreleasepool(|_| {
            // SAFETY: documented NSRunningApplication selectors; pointers checked.
            unsafe {
                let app: *mut AnyObject = msg_send![
                    class!(NSRunningApplication),
                    runningApplicationWithProcessIdentifier: pid
                ];
                let app = app.as_ref()?;
                let url: *mut AnyObject = msg_send![app, bundleURL];
                let url = url.as_ref()?;
                let path: *mut NSString = msg_send![url, path];
                let path = path.as_ref()?.to_string();
                Some(std::path::PathBuf::from(path).join("Contents/Resources/bin/orca"))
            }
        })
    }

    /// Where an app is, open or not.
    fn app_path(bundle: &str) -> Option<String> {
        autoreleasepool(|_| {
            // SAFETY: documented NSWorkspace / NSURL selectors; pointers checked.
            unsafe {
                let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
                let id = NSString::from_str(bundle);
                let url: *mut AnyObject =
                    msg_send![workspace.as_ref()?, URLForApplicationWithBundleIdentifier: &*id];
                let path: *mut NSString = msg_send![url.as_ref()?, path];
                Some(path.as_ref()?.to_string())
            }
        })
    }

    pub fn has_orca() -> bool {
        app_path(ORCA).is_some()
    }

    /// Orca, opened first if it is closed.
    fn open_orca() -> Option<AppInfo> {
        let running = || apps().into_iter().find(|a| a.bundle == ORCA);
        if let Some(app) = running() {
            return Some(app);
        }
        let cli = std::path::PathBuf::from(app_path(ORCA)?).join("Contents/Resources/bin/orca");
        // It waits until Orca can be asked for things.
        run_orca(&cli, &["open"]).ok()?;
        (0..40).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(250));
            running()
        })
    }

    fn orca(pid: i32, args: &[&str]) -> Result<String, String> {
        let cli = orca_cli(pid).ok_or_else(|| t!("switcher.orca_cli_not_found"))?;
        run_orca(&cli, args)
    }

    fn run_orca(cli: &std::path::Path, args: &[&str]) -> Result<String, String> {
        let out = Command::new(cli)
            .args(args)
            .current_dir(std::env::temp_dir())
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }

    /// What can be switched to inside an app.
    pub fn entries(app: &AppInfo) -> Vec<Entry> {
        if let Some(name) = browser_name(&app.bundle)
            && let Ok(text) = osascript(&tab_script(name, app.bundle == SAFARI))
        {
            let tabs = parse_tabs(app.pid, &app.bundle, &text);
            if !tabs.is_empty() {
                return tabs;
            }
        }
        if app.bundle == ORCA {
            let terminals = orca(app.pid, &["terminal", "list", "--json"]).unwrap_or_default();
            let worktrees = orca(app.pid, &["worktree", "list", "--json"]).unwrap_or_default();
            let list = parse_orca(app.pid, &terminals, &worktrees);
            if !list.is_empty() {
                return list;
            }
        }
        windows(app)
    }

    /// The app in front: pid and bundle id.
    pub fn frontmost() -> Option<(i32, String)> {
        autoreleasepool(|_| {
            // SAFETY: documented NSWorkspace selectors; pointers checked.
            unsafe {
                let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
                let app: *mut AnyObject = msg_send![workspace.as_ref()?, frontmostApplication];
                let app = app.as_ref()?;
                let pid: i32 = msg_send![app, processIdentifier];
                let bundle: *mut NSString = msg_send![app, bundleIdentifier];
                Some((
                    pid,
                    bundle
                        .as_ref()
                        .map_or_else(String::new, ToString::to_string),
                ))
            }
        })
    }

    /// The name of the app with this bundle id (its file name in Finder), if installed.
    pub fn app_name(bundle: &str) -> Option<String> {
        let path = app_path(bundle)?;
        let name = std::path::Path::new(&path).file_stem();
        name.map(|s| s.to_string_lossy().into_owned())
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

    /// Waits up to `ms` for `pid` to be the frontmost app.
    fn became_front(pid: i32, ms: u64) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        loop {
            if frontmost_pid() == Some(pid) {
                return true;
            }
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
    }

    /// Brings an app to the front. Some apps (Brave) accept Accessibility's `AXFrontmost` and
    /// ignore it, so each way is checked before trying the next: Accessibility, AppKit, `open`.
    pub fn activate(pid: i32) -> Result<(), String> {
        // SAFETY: creates the app element (+1, released by `Cf`).
        let app = Cf(unsafe { AXUIElementCreateApplication(pid) });
        set_bool(app.0, "AXFrontmost", true);
        if became_front(pid, 200) {
            return Ok(());
        }
        let bundle = autoreleasepool(|_| {
            // SAFETY: documented NSRunningApplication selectors; pointers checked.
            unsafe {
                let app: *mut AnyObject = msg_send![
                    class!(NSRunningApplication),
                    runningApplicationWithProcessIdentifier: pid
                ];
                let app = app.as_ref()?;
                // NSApplicationActivateAllWindows | NSApplicationActivateIgnoringOtherApps.
                let _: bool = msg_send![app, activateWithOptions: 3_usize];
                let bundle: *mut NSString = msg_send![app, bundleIdentifier];
                bundle.as_ref().map(ToString::to_string)
            }
        });
        if became_front(pid, 250) {
            return Ok(());
        }
        let bundle = bundle.ok_or_else(|| t!("switcher.app_no_longer_open"))?;
        Command::new("/usr/bin/open")
            .args(["-b", &bundle])
            .status()
            .map_err(|e| e.to_string())?;
        if became_front(pid, 1500) {
            Ok(())
        } else {
            Err(t!("switcher.activate_refused").into())
        }
    }

    /// Hides an app, as ⌘H does, or shows it again.
    pub(crate) fn hide(pid: i32, on: bool) -> bool {
        // SAFETY: creates the app element (+1, released by `Cf`).
        let app = Cf(unsafe { AXUIElementCreateApplication(pid) });
        set_bool(app.0, "AXHidden", on) == 0
    }

    /// Whether the app with this pid is still open.
    pub fn running(pid: i32) -> bool {
        autoreleasepool(|_| {
            // SAFETY: documented NSRunningApplication selectors; pointers checked.
            unsafe {
                let app: *mut AnyObject = msg_send![
                    class!(NSRunningApplication),
                    runningApplicationWithProcessIdentifier: pid
                ];
                app.as_ref().is_some_and(|app| {
                    let gone: bool = msg_send![app, isTerminated];
                    !gone
                })
            }
        })
    }

    /// Closes an app (asking it to quit, so it can offer to save), a window (its close
    /// button), a browser tab or an Orca terminal.
    pub fn close(choice: &Choice) -> Result<(), String> {
        match choice {
            Choice::App(pid) => {
                if u32::try_from(*pid).ok() == Some(std::process::id()) {
                    return Err(t!("switcher.cannot_close_padlab").into());
                }
                autoreleasepool(|_| {
                    // SAFETY: documented NSRunningApplication selectors; pointers checked.
                    unsafe {
                        let app: *mut AnyObject = msg_send![
                            class!(NSRunningApplication),
                            runningApplicationWithProcessIdentifier: *pid
                        ];
                        let app = app.as_ref().ok_or_else(|| t!("switcher.app_gone"))?;
                        let asked: bool = msg_send![app, terminate];
                        if asked {
                            Ok(())
                        } else {
                            Err(t!("switcher.app_refused_to_close").to_string())
                        }
                    }
                })
            }
            Choice::Entry(Target::Window { pid, index, title }) => {
                // SAFETY: creates the app element (+1, released by `Cf`).
                let app = Cf(unsafe { AXUIElementCreateApplication(*pid) });
                let list = standard_windows(&app);
                let window = list
                    .iter()
                    .find(|w| !title.is_empty() && string_attribute(w.0, "AXTitle") == *title)
                    .or_else(|| list.get(*index))
                    .ok_or_else(|| t!("switcher.window_gone"))?;
                let button = attribute(window.0, "AXCloseButton")
                    .ok_or_else(|| t!("switcher.window_has_no_close_button"))?;
                if perform(button.0, "AXPress") == 0 {
                    Ok(())
                } else {
                    Err(t!("switcher.window_close_failed").into())
                }
            }
            Choice::Entry(Target::Tab {
                bundle,
                window,
                tab,
                ..
            }) => {
                let name = browser_name(bundle).ok_or_else(|| t!("switcher.unknown_browser"))?;
                osascript(&format!(
                    "tell application \"{name}\" to close tab {tab} of window {window}"
                ))
                .map(|_| ())
            }
            Choice::Entry(Target::OrcaTerminal { pid, handle }) => {
                orca(*pid, &["terminal", "close", "--terminal", handle]).map(|_| ())
            }
            Choice::Entry(Target::OrcaWorktree { .. }) => {
                Err(t!("switcher.worktrees_not_closed").into())
            }
            Choice::Open(_) => Err(t!("switcher.app_not_open").into()),
        }
    }

    /// Brings the terminal a Claude session runs in to the front; returns its app's pid. Orca,
    /// Terminal and iTerm show the exact tab; other apps, the window named after the folder.
    pub fn go_to_session(
        origin: &crate::claude_hooks::Origin,
        folder: &str,
    ) -> Result<i32, String> {
        let app = apps()
            .into_iter()
            .find(|a| origin.in_app(a.pid, &a.bundle, &a.path))
            .ok_or_else(|| t!("switcher.session_without_window"))?;
        if app.bundle == ORCA
            && let Some(handle) = &origin.terminal
        {
            let target = Target::OrcaTerminal {
                pid: app.pid,
                handle: handle.clone(),
            };
            if go(&target).is_ok() {
                return Ok(app.pid);
            }
        }
        let tty = origin
            .pids
            .first()
            .and_then(|p| crate::claude_hooks::tty(*p));
        if let Some(tty) = tty
            && let Some(script) = tab_by_tty(&app.bundle, &tty)
            && osascript(&script).is_ok_and(|out| out.trim() == "found")
        {
            activate(app.pid)?;
            return Ok(app.pid);
        }
        let window = windows(&app)
            .into_iter()
            .find(|w| !folder.is_empty() && w.label.contains(folder));
        match window {
            Some(window) => go(&window.target)?,
            None => activate(app.pid)?,
        }
        Ok(app.pid)
    }

    /// Shows a background session, in Orca or in Terminal as you chose (`prefer`); without a
    /// choice, in Orca when it was started there and Orca is open (`terminal` is its handle). In
    /// Orca it goes to the tab that already shows it (its list of agents names the tab after the
    /// session, `name`), or opens one. Returns the app's pid.
    pub fn open_session(
        job: &crate::sessions::Job,
        name: &str,
        terminal: Option<&str>,
        prefer: Option<TerminalApp>,
    ) -> Result<i32, String> {
        let command = job.command();
        let orca = match (prefer, terminal) {
            (Some(TerminalApp::Orca), _) => open_orca(),
            (None, Some(_)) => apps().into_iter().find(|a| a.bundle == ORCA),
            _ => None,
        };
        let handle = terminal.unwrap_or_default();
        if let Some(app) = orca
            && orca_tab(app.pid, handle, name, &job.cwd, &command).is_ok()
        {
            activate(app.pid)?;
            return Ok(app.pid);
        }
        let quoted = command.replace('\\', "\\\\").replace('"', "\\\"");
        osascript(&format!(
            "tell application \"Terminal\"\n  activate\n  do script \"{quoted}\"\nend tell"
        ))?;
        let app = apps()
            .into_iter()
            .find(|a| a.bundle == "com.apple.Terminal")
            .ok_or_else(|| t!("switcher.session_without_window"))?;
        activate(app.pid)?;
        Ok(app.pid)
    }

    /// The Orca tab named after the session, or a new one running `command`: in the worktree of
    /// the terminal `handle`, in the session's folder, or (when Orca does not have it) in any.
    fn orca_tab(
        pid: i32,
        handle: &str,
        name: &str,
        cwd: &str,
        command: &str,
    ) -> Result<(), String> {
        let list = orca(pid, &["terminal", "list", "--json"])?;
        let list: serde_json::Value = serde_json::from_str(&list).map_err(|e| e.to_string())?;
        if let Some(handle) = super::tab_named(&list, name) {
            return go(&Target::OrcaTerminal { pid, handle });
        }
        let known = list["result"]["terminals"].as_array();
        let worktree = |t: &serde_json::Value| Some(format!("id:{}", t["worktreeId"].as_str()?));
        let its = known.and_then(|l| l.iter().find(|t| t["handle"] == handle));
        let any = known.and_then(|l| l.iter().find_map(worktree));
        let places = [its.and_then(worktree), Some(format!("path:{cwd}")), any];
        let mut result = Err(String::new());
        for place in places.iter().flatten() {
            let create = [
                "terminal",
                "create",
                "--worktree",
                place,
                "--command",
                command,
                "--focus",
            ];
            result = orca(pid, &create).map(drop);
            if result.is_ok() {
                break;
            }
        }
        result
    }

    /// Selects the tab with this terminal device, in the terminals that can be asked for it.
    fn tab_by_tty(bundle: &str, tty: &str) -> Option<String> {
        match bundle {
            "com.apple.Terminal" => Some(format!(
                r#"tell application "Terminal"
  repeat with w in windows
    repeat with t in tabs of w
      if tty of t is "{tty}" then
        set selected of t to true
        set index of w to 1
        return "found"
      end if
    end repeat
  end repeat
end tell"#
            )),
            "com.googlecode.iterm2" => Some(format!(
                r#"tell application "iTerm2"
  repeat with w in windows
    repeat with t in tabs of w
      repeat with s in sessions of t
        if tty of s is "{tty}" then
          select w
          select t
          select s
          return "found"
        end if
      end repeat
    end repeat
  end repeat
end tell"#
            )),
            _ => None,
        }
    }

    /// Opens an address in this browser, or in the one of the system.
    pub(crate) fn browse(url: &str, bundle: Option<&str>) -> Result<(), String> {
        let mut open = Command::new("/usr/bin/open");
        if let Some(bundle) = bundle {
            open.args(["-b", bundle]);
        }
        let done = open.arg(url).status().map_err(|e| e.to_string())?;
        let failed = || t!("switcher.unknown_browser").to_string();
        done.success().then_some(()).ok_or_else(failed)
    }

    /// What is inside an element and passes, not looking into web pages.
    fn inside(element: &Cf, depth: usize, wanted: &dyn Fn(&Cf) -> bool, found: &mut Vec<Cf>) {
        let children = attribute(element.0, "AXChildren").map(|c| array(&c));
        for child in children.unwrap_or_default() {
            let role = string_attribute(child.0, "AXRole");
            if role == "AXWebArea" || role == "AXMenuBar" {
                continue;
            }
            if depth > 0 {
                inside(&child, depth - 1, wanted, found);
            }
            if wanted(&child) {
                found.push(child);
            }
        }
    }

    fn children(element: &Cf) -> Vec<Cf> {
        let children = attribute(element.0, "AXChildren").map(|c| array(&c));
        children.unwrap_or_default()
    }

    fn tab_buttons(window: &Cf) -> Vec<Cf> {
        let mut tabs = Vec::new();
        let is = |e: &Cf| string_attribute(e.0, "AXSubrole") == "AXTabButton";
        inside(window, 14, &is, &mut tabs);
        tabs
    }

    /// Puts all the windows of an app in one, with their tabs as they are.
    pub(crate) fn merge_windows(app: &AppInfo) -> Result<(), String> {
        // SAFETY: creates the app element (+1, released by `Cf`).
        let element = Cf(unsafe { AXUIElementCreateApplication(app.pid) });
        let before = standard_windows(&element);
        if before.len() < 2 {
            return Err(t!("switcher.one_window", app = app.name));
        }
        for window in &before {
            if bool_attribute(window.0, "AXMinimized") {
                set_bool(window.0, "AXMinimized", false);
            }
        }
        activate(app.pid)?;
        if CHROMIUM.iter().any(|(id, _)| *id == app.bundle) {
            return merge_tabs(&element, app);
        }
        // Safari, Finder, Terminal… have it in their menu.
        let bar = attribute(element.0, "AXMenuBar");
        let mut items = Vec::new();
        if let Some(bar) = &bar {
            let is = |e: &Cf| string_attribute(e.0, "AXIdentifier") == "mergeAllWindows:";
            inside(bar, 3, &is, &mut items);
        }
        let item = items.first();
        let item = item.ok_or_else(|| t!("switcher.no_merge", app = app.name))?;
        perform(item.0, "AXPress");
        std::thread::sleep(std::time::Duration::from_millis(500));
        let merged = standard_windows(&element).len() < before.len();
        let failed = || t!("switcher.no_merge", app = app.name);
        merged.then_some(()).ok_or_else(failed)
    }

    /// The browsers only move a tab alive with its own menu: «Move tab to another window». Their
    /// AppleScript `move` leaves an empty tab instead.
    fn merge_tabs(element: &Cf, app: &AppInfo) -> Result<(), String> {
        const MOST: usize = 200;
        let failed = || t!("switcher.no_merge", app = app.name);
        let same = |a: &Cf, b: &Cf| {
            // SAFETY: both are live elements.
            unsafe { CFEqual(a.0, b.0) != 0 }
        };
        // To the one with more tabs: fewer to move.
        let mut windows = standard_windows(element);
        let count = |w: &Cf| tab_buttons(w).len();
        let most = (0..windows.len()).max_by_key(|at| (count(&windows[*at]), usize::MAX - at));
        let into = windows.remove(most.ok_or_else(failed)?);
        let (mut moved, mut left) = (0, 0);
        for window in windows {
            for _ in 0..MOST {
                if !standard_windows(element).iter().any(|w| same(w, &window)) {
                    break;
                }
                let tabs = tab_buttons(&window);
                let Some(tab) = tabs.first() else {
                    break;
                };
                if !move_tab(element, tab, &string_attribute(into.0, "AXTitle")) {
                    // One of another profile, or private, cannot go with the others.
                    left += 1;
                    break;
                }
                moved += 1;
                // Until it is gone from there.
                for _ in 0..40 {
                    std::thread::sleep(std::time::Duration::from_millis(25));
                    let there = standard_windows(element).iter().any(|w| same(w, &window));
                    if !there || tab_buttons(&window).len() < tabs.len() {
                        break;
                    }
                }
            }
        }
        perform(into.0, "AXRaise");
        match (moved, left) {
            (0, _) => Err(failed()),
            (_, 0) => Ok(()),
            _ => Err(t!("switcher.merge_left", app = app.name, count = left)),
        }
    }

    /// Chooses the window with this title in the tab's menu.
    fn move_tab(element: &Cf, tab: &Cf, into: &str) -> bool {
        // SAFETY: a live element; the +1 is released by the `Cf` of the thread.
        let kept = unsafe { CFRetain(tab.0) } as usize;
        // It does not answer until the menu closes.
        let shown = std::thread::spawn(move || {
            let kept = Cf(kept as CFTypeRef);
            perform(kept.0, "AXShowMenu");
        });
        let mut done = false;
        for _ in 0..50 {
            std::thread::sleep(std::time::Duration::from_millis(30));
            let mut menus = Vec::new();
            let is = |e: &Cf| {
                string_attribute(e.0, "AXRole") == "AXMenu"
                    && attribute(e.0, "AXParent")
                        .is_none_or(|p| !string_attribute(p.0, "AXRole").starts_with("AXMenu"))
            };
            inside(element, 15, &is, &mut menus);
            let Some(menu) = menus.first() else {
                continue;
            };
            done = choose_window(menu, into);
            if !done {
                perform(menu.0, "AXCancel");
            }
            break;
        }
        // The menu closed by now, unless the app does not answer.
        for _ in 0..40 {
            if shown.is_finished() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        done
    }

    fn choose_window(menu: &Cf, into: &str) -> bool {
        for item in children(menu) {
            let title = string_attribute(item.0, "AXTitle").to_lowercase();
            if !title.starts_with("mover") && !title.starts_with("move") {
                continue;
            }
            // «New window», a line, and the other windows.
            let Some(list) = children(&item).into_iter().next() else {
                continue;
            };
            let windows = children(&list);
            let alike = |w: &Cf| {
                let name = string_attribute(w.0, "AXTitle");
                let same = name.chars().zip(into.chars()).take_while(|(a, b)| a == b);
                same.count()
            };
            let Some(window) = windows.iter().skip(2).max_by_key(|w| alike(w)) else {
                continue;
            };
            // With several, one that is not the one wanted would scatter them.
            if windows.len() > 3 && alike(window) == 0 {
                return false;
            }
            return perform(window.0, "AXPress") == 0;
        }
        false
    }

    /// Closes a tab of a browser.
    pub(crate) fn close_tab(target: &Target) -> Result<(), String> {
        let Target::Tab {
            bundle,
            window,
            tab,
            ..
        } = target
        else {
            return Err(t!("switcher.unknown_browser").into());
        };
        let name = browser_name(bundle).ok_or_else(|| t!("switcher.unknown_browser"))?;
        let script = format!("tell application \"{name}\" to close tab {tab} of window {window}");
        osascript(&script).map(drop)
    }

    pub fn go(target: &Target) -> Result<(), String> {
        match target {
            Target::Window { pid, index, title } => {
                // SAFETY: creates the app element (+1, released by `Cf`).
                let app = Cf(unsafe { AXUIElementCreateApplication(*pid) });
                let list = standard_windows(&app);
                // Windows reorder as they are raised: find it by title, else by position.
                let window = list
                    .iter()
                    .find(|w| !title.is_empty() && string_attribute(w.0, "AXTitle") == *title)
                    .or_else(|| list.get(*index))
                    .ok_or_else(|| t!("switcher.window_gone"))?;
                if bool_attribute(window.0, "AXMinimized") {
                    set_bool(window.0, "AXMinimized", false);
                }
                perform(window.0, "AXRaise");
                set_bool(window.0, "AXMain", true);
                activate(*pid)
            }
            Target::Tab {
                pid,
                bundle,
                window,
                tab,
            } => {
                let name = browser_name(bundle).ok_or_else(|| t!("switcher.unknown_browser"))?;
                let script = if bundle == SAFARI {
                    format!(
                        "tell application \"{name}\"\n  set current tab of window {window} to tab {tab} of window {window}\n  set index of window {window} to 1\nend tell"
                    )
                } else {
                    format!(
                        "tell application \"{name}\"\n  set active tab index of window {window} to {tab}\n  set index of window {window} to 1\nend tell"
                    )
                };
                osascript(&script)?;
                activate(*pid)
            }
            Target::OrcaTerminal { pid, handle } => {
                orca(*pid, &["terminal", "switch", "--terminal", handle])?;
                activate(*pid)
            }
            Target::OrcaWorktree { pid, id } => {
                let selector = format!("id:{id}");
                orca(*pid, &["worktree", "activate", "--worktree", &selector])?;
                activate(*pid)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `PADLAB_MERGE=<pid>:<bundle> cargo test -- --ignored merges_real_windows --nocapture`.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "moves real tabs"]
    fn merges_real_windows() {
        let said = std::env::var("PADLAB_MERGE").expect("PADLAB_MERGE says which app");
        let (pid, bundle) = said.split_once(':').expect("pid:bundle");
        let mut app = apps().into_iter().find(|a| a.bundle == bundle);
        let app = app.as_mut().expect("it is open");
        app.pid = pid.parse().expect("a pid");
        let since = std::time::Instant::now();
        println!(
            "{bundle}: {:?} in {:?}",
            mac::merge_windows(app),
            since.elapsed()
        );
    }

    #[test]
    fn finds_the_orca_tab_that_shows_a_session() {
        let list = serde_json::json!({ "result": { "terminals": [
            { "handle": "a", "title": "fix the cart", "connected": false },
            { "handle": "b", "title": "2 awaiting input · claude agents", "connected": true },
            { "handle": "c", "title": "✳ fix-the-cart", "connected": true },
        ]}});
        assert_eq!(tab_named(&list, "fix the cart").as_deref(), Some("c"));
        assert_eq!(tab_named(&list, "fix"), None);
        assert_eq!(tab_named(&list, ""), None);
    }

    fn app(name: &str, pid: i32) -> AppInfo {
        AppInfo {
            name: name.into(),
            pid,
            bundle: String::new(),
            path: String::new(),
            icon: None,
        }
    }

    fn window(pid: i32, index: usize, current: bool) -> Entry {
        Entry {
            label: format!("w{index}"),
            kind: EntryKind::Window,
            detail: String::new(),
            minimized: false,
            current,
            claude: None,
            target: Target::Window {
                pid,
                index,
                title: format!("w{index}"),
            },
        }
    }

    #[test]
    fn entering_picks_the_entry_where_claude_waits() {
        let mut p = Picker::new(vec![app("Orca", 1), app("Teams", 2)]);
        let mut waiting = window(2, 1, false);
        waiting.claude = Some(crate::claude_hooks::Event::NeedsInput);
        p.entries
            .insert(2, vec![window(2, 0, true), waiting.clone()]);
        assert!(p.enter());
        assert_eq!(p.choice(), Some(Choice::Entry(waiting.target)));
    }

    #[test]
    fn closing_an_app_keeps_the_list_and_zones_in_place() {
        let mut p = Picker::new(vec![app("A", 1), app("B", 2), app("C", 3), app("D", 4)]);
        p.zones = [1, 2, 3];
        p.app = 1;
        assert_eq!(p.closable().map(|(c, _)| c), Some(Choice::App(2)));
        p.remove_app(2);
        assert_eq!(p.apps.iter().map(|a| a.pid).collect::<Vec<_>>(), [1, 3, 4]);
        assert_eq!(p.zones, [1, 1, 2]);
        assert_eq!(p.selected_app().map(|a| a.pid), Some(3));
        p.app = 2;
        p.remove_app(4);
        assert_eq!(p.selected_app().map(|a| a.pid), Some(3));
    }

    fn closed(name: &str, pid: i32) -> AppInfo {
        AppInfo {
            path: format!("/Applications/{name}.app"),
            ..app(name, pid)
        }
    }

    #[test]
    fn closed_apps_open_and_jump_by_letter() {
        let mut p = Picker::new(vec![app("Orca", 1), app("Teams", 2), app("Edge", 3)]);
        p.zones = [1, 2, 2];
        p.add_closed(
            vec![closed("Notas", -1)],
            vec![
                closed("Ajedrez", -2),
                closed("Álbum", -3),
                closed("Calculadora", -4),
                closed("Calendario", -5),
                closed("Mapas", -6),
            ],
        );
        assert_eq!((p.closed, p.alphabet), (3, 4));
        p.app = 1;
        p.jump(1); // next zone: the other apps (starts at 2)
        assert_eq!(p.app, 2);
        p.jump(1); // the closed apps you use
        assert_eq!(p.app, 3);
        assert_eq!(
            p.choice(),
            Some(Choice::Open("/Applications/Notas.app".into()))
        );
        assert!(p.closable().is_none(), "a closed app cannot be closed");
        assert!(!p.enter(), "nothing inside an app that is not open");
        p.jump(1); // A (Álbum goes with Ajedrez)
        assert_eq!((p.app, p.letter()), (4, Some('A')));
        p.jump(1); // C
        assert_eq!((p.app, p.letter()), (6, Some('C')));
        p.jump(1); // M
        assert_eq!(p.app, 8);
        p.jump(1); // end: stays
        assert_eq!(p.app, 8);
        p.jump(-1);
        assert_eq!(p.app, 6);
        // Left goes to the letters, on the current one; the list follows them.
        assert!(p.open_index());
        assert_eq!(p.index.map(|l| l.at), Some(1)); // A, C, M → C
        p.move_index(1);
        assert_eq!(p.app, 8);
        p.leave_index(true);
        assert_eq!((p.app, p.index), (6, None), "B goes back");
        p.open_index();
        p.move_index(1);
        p.leave_index(false);
        assert_eq!((p.app, p.index), (8, None));
        p.move_index(5); // nothing open: no effect
        p.app = 0;
        assert!(!p.open_index(), "only among the closed apps");
        p.remove_app(2);
        assert_eq!((p.closed, p.alphabet), (2, 3));
    }

    #[test]
    fn closing_needs_a_second_press_in_time() {
        let mut p = Picker::new(vec![app("A", 1)]);
        let now = std::time::Instant::now();
        assert!(!p.armed(now));
        p.closing = Some(now);
        assert!(p.armed(now + std::time::Duration::from_secs(1)));
        assert!(!p.armed(now + CONFIRM));
    }

    #[test]
    fn worktrees_are_not_closed_and_lists_shrink_safely() {
        let mut p = Picker::new(vec![app("Orca", 7)]);
        p.app = 0;
        let worktree = Entry {
            label: "w".into(),
            kind: EntryKind::Worktree,
            detail: String::new(),
            minimized: false,
            current: false,
            claude: None,
            target: Target::OrcaWorktree {
                pid: 7,
                id: "x".into(),
            },
        };
        p.entries.insert(7, vec![window(7, 0, true), worktree]);
        p.in_entries = true;
        p.entry = 1;
        assert!(p.closable().is_none());
        p.set_entries(7, vec![window(7, 0, true)]);
        assert_eq!(p.entry, 0);
        p.set_entries(7, Vec::new());
        assert!(!p.in_entries);
    }

    #[test]
    fn picker_starts_on_previous_app_and_wraps() {
        let mut p = Picker::new(vec![app("Orca", 1), app("Teams", 2), app("Brave", 3)]);
        assert_eq!(p.choice(), Some(Choice::App(2)));
        p.step(1);
        p.step(1);
        assert_eq!(p.choice(), Some(Choice::App(1)), "wraps to the top");
        p.step(-1);
        assert_eq!(p.choice(), Some(Choice::App(3)), "wraps to the bottom");
    }

    #[test]
    fn picker_enters_entries_only_when_loaded() {
        let mut p = Picker::new(vec![app("Orca", 1), app("Teams", 2)]);
        assert!(!p.enter(), "nothing loaded yet");
        assert!(!p.in_entries);
        p.entries
            .insert(2, vec![window(2, 0, true), window(2, 1, false)]);
        assert!(p.enter());
        assert!(p.in_entries);
        assert_eq!(
            p.choice(),
            Some(Choice::Entry(window(2, 0, true).target)),
            "another app opens on what it shows"
        );
        p.back();
        p.step(-1);
        p.entries
            .insert(1, vec![window(1, 0, true), window(1, 1, false)]);
        assert!(p.enter());
        assert_eq!(
            p.choice(),
            Some(Choice::Entry(window(1, 1, false).target)),
            "the front app opens on the next entry"
        );
    }

    #[test]
    fn parses_browser_tabs() {
        let text = "1\t1\t0\tInbox\thttps://mail.google.com/x\n1\t2\t1\tPadLab\thttps://www.github.com/a\n2\t1\t1\t\thttps://example.org\n";
        let tabs = parse_tabs(7, "com.brave.Browser", text);
        assert_eq!(tabs.len(), 3);
        assert_eq!(tabs[0].detail, "mail.google.com");
        assert!(tabs[1].current);
        assert_eq!(tabs[1].detail, "github.com");
        assert!(
            !tabs[2].current,
            "only the front window's active tab is current"
        );
        assert_eq!(tabs[2].label, "https://example.org");
        assert_eq!(
            tabs[1].target,
            Target::Tab {
                pid: 7,
                bundle: "com.brave.Browser".into(),
                window: 1,
                tab: 2
            }
        );
    }

    #[test]
    fn parses_orca_terminals_then_worktrees() {
        let terminals = r#"{"result":{"terminals":[
            {"handle":"term_1","title":"claude","worktreePath":"/Users/x/orca/workspaces/sandbox","orphaned":false},
            {"handle":"term_2","title":"old","worktreePath":"/a","orphaned":true}]}}"#;
        let worktrees = r#"{"result":{"worktrees":[
            {"id":"r::/Users/x/webapp","path":"/Users/x/webapp","displayName":"main","isArchived":false},
            {"id":"r::/old","path":"/old","displayName":"old","isArchived":true}]}}"#;
        let list = parse_orca(3, terminals, worktrees);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].kind, EntryKind::Terminal);
        assert_eq!(list[0].detail, "sandbox");
        assert_eq!(list[1].kind, EntryKind::Worktree);
        assert_eq!(list[1].detail, "webapp");
    }
}

#[cfg(all(test, target_os = "macos"))]
mod live {
    /// Opens Calculator and a Finder window, closes the window and quits Calculator.
    /// Run by hand: `cargo test live_close -- --ignored`.
    #[test]
    #[ignore = "opens and closes real apps"]
    fn live_close() {
        use super::{Choice, Target, apps, close, entries, running};
        let _ = std::process::Command::new("open")
            .args(["-a", "Calculator"])
            .status();
        let _ = std::process::Command::new("open")
            .arg("/System/Applications/Utilities")
            .status();
        std::thread::sleep(std::time::Duration::from_secs(2));
        let list = apps();
        let finder = list
            .iter()
            .find(|a| a.bundle == "com.apple.finder")
            .expect("finder");
        let window = entries(finder)
            .into_iter()
            .find(|e| matches!(&e.target, Target::Window { title, .. } if title == "Utilities" || title == "Utilidades"))
            .expect("utilities window");
        println!("closing window {:?}", window.label);
        close(&Choice::Entry(window.target)).expect("close window");
        let calc = list
            .iter()
            .find(|a| a.bundle == "com.apple.calculator")
            .expect("calculator");
        close(&Choice::App(calc.pid)).expect("quit");
        std::thread::sleep(std::time::Duration::from_secs(1));
        assert!(!running(calc.pid));
        std::thread::sleep(std::time::Duration::from_millis(300));
        let still = entries(finder).iter().any(|e| e.label == window.label);
        assert!(!still, "window still open");
    }
}
