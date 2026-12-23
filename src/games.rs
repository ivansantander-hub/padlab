//! Which app in front is a game: while one is, the pad is the game's and PadLab stays quiet.
//!
//! Most Mac games say so in their `Info.plist`; for the others (and to disagree) the menu bar marks
//! the apps used lately, which is remembered in `games.json`.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Games (and their launchers) that do not always say they are.
const KNOWN: &[&str] = &[
    "com.epicgames.",
    "com.valvesoftware.",
    "com.feralinteractive.",
];

/// Never offered to be marked: they are always around.
const NOT_OFFERED: &[&str] = &[
    crate::activity::OWN_BUNDLE,
    "com.apple.finder",
    "com.apple.loginwindow",
];

/// How many apps the menu offers.
const RECENT: usize = 6;

/// How long View + Menu are held to open the Claude panel over a game.
const HOLD: Duration = Duration::from_millis(1500);

/// An app that was in front.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    /// Its bundle id, or its path when it has none (some ported games).
    pub id: String,
    pub name: String,
    /// It says it is a game, or is known to be one.
    declared: bool,
}

impl App {
    fn new(id: String, name: String, category: &str, game_mode: bool) -> Self {
        // `public.app-category.games`, or one of its kinds: `….action-games`.
        let declared = category.starts_with("public.app-category.") && category.ends_with("games")
            || game_mode
            || KNOWN.iter().any(|prefix| id.starts_with(prefix));
        Self { id, name, declared }
    }
}

#[derive(Default)]
struct State {
    /// What you said about each app; none until it is read.
    choices: Option<BTreeMap<String, bool>>,
    recent: Vec<App>,
}

impl State {
    fn is_game(&mut self, app: &App) -> bool {
        let said = self.choices.get_or_insert_with(load).get(&app.id);
        said.copied().unwrap_or(app.declared)
    }

    fn saw(&mut self, app: &App) {
        if NOT_OFFERED.contains(&&*app.id) || self.recent.first() == Some(app) {
            return;
        }
        self.recent.retain(|a| a.id != app.id);
        self.recent.insert(0, app.clone());
        self.recent.truncate(RECENT);
    }
}

static STATE: Mutex<State> = Mutex::new(State {
    choices: None,
    recent: Vec::new(),
});

fn path() -> Option<PathBuf> {
    crate::controller::settings_dir().map(|d| d.join("games.json"))
}

fn load() -> BTreeMap<String, bool> {
    path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// The apps used lately and whether each one counts as a game, the last one first.
pub fn recent() -> Vec<(App, bool)> {
    let Ok(mut state) = STATE.lock() else {
        return Vec::new();
    };
    let apps = state.recent.clone();
    apps.into_iter()
        .map(|app| {
            let game = state.is_game(&app);
            (app, game)
        })
        .collect()
}

/// Changes whether an app used lately counts as a game, and remembers it.
pub fn toggle(id: &str) {
    let Ok(mut state) = STATE.lock() else { return };
    let Some(app) = state.recent.iter().find(|a| a.id == id).cloned() else {
        return;
    };
    let game = !state.is_game(&app);
    let choices = state.choices.get_or_insert_with(load);
    choices.insert(app.id, game);
    if let (Some(path), Ok(text)) = (path(), serde_json::to_string_pretty(choices)) {
        let _ = std::fs::write(path, text);
    }
}

/// Follows the app in front. What an app says of itself is read once, when it comes to the front.
#[derive(Default)]
pub struct Watch {
    front: Option<(i32, App)>,
}

impl Watch {
    /// The name of the game in front, if it is one.
    pub fn game(&mut self) -> Option<String> {
        #[cfg(target_os = "macos")]
        {
            let known = self.front.as_ref().map(|(pid, _)| *pid);
            match mac::front(known) {
                mac::Front::Same => {}
                mac::Front::Nobody => self.front = None,
                mac::Front::New(pid, app) => self.front = Some((pid, app)),
            }
        }
        let (_, app) = self.front.as_ref()?;
        let mut state = STATE.lock().ok()?;
        state.saw(app);
        state.is_game(app).then(|| app.name.clone())
    }
}

/// View + Menu held over a game.
#[derive(Default)]
pub struct Hold {
    since: Option<Instant>,
    done: bool,
}

impl Hold {
    /// Whether they have just been held long enough; once until they are let go.
    pub fn step(&mut self, both: bool, now: Instant) -> bool {
        if !both {
            *self = Self::default();
            return false;
        }
        let since = *self.since.get_or_insert(now);
        let due = !self.done && now.duration_since(since) >= HOLD;
        self.done |= due;
        due
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::rc::autoreleasepool;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;

    use super::App;

    pub enum Front {
        Nobody,
        /// The one already known.
        Same,
        New(i32, App),
    }

    pub fn front(known: Option<i32>) -> Front {
        autoreleasepool(|_| read(known).unwrap_or(Front::Nobody))
    }

    /// The category an app gives itself, and whether it asks for the system's Game Mode.
    pub fn says(bundle: &str) -> (String, bool) {
        let read = |key: &str| {
            // SAFETY: read-only NSBundle queries; the pointers are checked before use.
            unsafe {
                let path = NSString::from_str(bundle);
                let bundle: *mut AnyObject = msg_send![class!(NSBundle), bundleWithPath: &*path];
                let key = NSString::from_str(key);
                let value: *mut AnyObject =
                    msg_send![bundle.as_ref()?, objectForInfoDictionaryKey: &*key];
                // A text, or a boolean.
                let text: *mut NSString = msg_send![value.as_ref()?, description];
                text.as_ref().map(|t| t.to_string().to_lowercase())
            }
        };
        autoreleasepool(|_| {
            let mode = read("LSSupportsGameMode");
            (
                read("LSApplicationCategoryType").unwrap_or_default(),
                mode.is_some_and(|v| matches!(&*v, "1" | "true" | "yes")),
            )
        })
    }

    fn read(known: Option<i32>) -> Option<Front> {
        let text = |s: *mut NSString| {
            // SAFETY: a string just returned by AppKit, or null.
            unsafe { s.as_ref() }.map(ToString::to_string)
        };
        // SAFETY: read-only NSWorkspace and NSRunningApplication queries, inside the
        // caller's autorelease pool; every pointer is checked before use.
        unsafe {
            let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
            let app: *mut AnyObject = msg_send![workspace.as_ref()?, frontmostApplication];
            let app = app.as_ref()?;
            let pid: i32 = msg_send![app, processIdentifier];
            if known == Some(pid) {
                return Some(Front::Same);
            }
            let path = |url: *mut AnyObject| -> Option<String> {
                let path: *mut NSString = msg_send![url.as_ref()?, path];
                text(path)
            };
            let id = text(msg_send![app, bundleIdentifier])
                .or_else(|| path(msg_send![app, executableURL]))?;
            let name = text(msg_send![app, localizedName]).unwrap_or_else(|| id.clone());
            let (category, game_mode) = path(msg_send![app, bundleURL])
                .map(|bundle| says(&bundle))
                .unwrap_or_default();
            Some(Front::New(pid, App::new(id, name, &category, game_mode)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, category: &str, game_mode: bool) -> App {
        App::new(id.into(), id.into(), category, game_mode)
    }

    #[test]
    fn a_game_says_it_is_one() {
        let game = |id: &str, category: &str, mode: bool| app(id, category, mode).declared;
        assert!(game(
            "com.example.hills",
            "public.app-category.games",
            false
        ));
        assert!(game(
            "com.example.race",
            "public.app-category.racing-games",
            false
        ));
        assert!(game("com.example.new", "", true));
        assert!(game("com.valvesoftware.steam", "", false));
        assert!(!game(
            "com.example.editor",
            "public.app-category.developer-tools",
            false
        ));
        assert!(!game("com.example.nothing", "", false));
    }

    #[test]
    fn what_you_say_wins_over_what_the_app_says() {
        let said = [("quiet", true), ("launcher", false)];
        let mut state = State {
            choices: Some(said.map(|(id, on)| (id.into(), on)).into()),
            recent: Vec::new(),
        };
        assert!(state.is_game(&app("quiet", "", false)));
        assert!(!state.is_game(&app("launcher", "public.app-category.games", false)));
        assert!(state.is_game(&app("other", "public.app-category.games", false)));
    }

    #[test]
    fn offers_the_last_apps_once_each() {
        let mut state = State::default();
        for id in ["a", "b", "a", "com.apple.finder", "c", "d", "e", "f", "g"] {
            state.saw(&app(id, "", false));
        }
        let ids: Vec<&str> = state.recent.iter().map(|a| &*a.id).collect();
        assert_eq!(ids, ["g", "f", "e", "d", "c", "a"]);
    }

    #[test]
    fn a_brief_press_of_the_pair_does_nothing() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut hold = Hold::default();
        assert!(!hold.step(true, at(0)));
        assert!(!hold.step(true, at(900)));
        assert!(!hold.step(false, at(1000)));
        assert!(!hold.step(true, at(1100)));
        assert!(!hold.step(true, at(2500)), "counted from the last press");
        assert!(hold.step(true, at(2600)));
        assert!(!hold.step(true, at(5000)), "once until they are let go");
    }

    /// `PADLAB_APP=/path/to/Some.app cargo test -- --ignored says_what_it_is --nocapture`
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "looks at an app of this Mac"]
    fn says_what_it_is() {
        let path = std::env::var("PADLAB_APP").unwrap_or_default();
        let (category, mode) = mac::says(&path);
        let app = app(&path, &category, mode);
        println!(
            "{path}: {category:?}, game mode {mode}, game {}",
            app.declared
        );
        let seen = Watch::default().game();
        println!("in front now: {seen:?}, {:?}", recent());
    }
}
