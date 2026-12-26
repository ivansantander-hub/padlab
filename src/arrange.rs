//! Where windows go, said with a phrase: «Edge on the TV and Brave on the Mac», «full screen». It is
//! the part of [`crate::orders`] that places windows, on this computer's screen or on the TV.

// Most of this feeds the macOS backend; elsewhere it only builds.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Tv,
    Computer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Fill,
    Left,
    Right,
    /// In its own space, without the menu bar.
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    /// The app at this place of the list; its last window, or all of them.
    App {
        at: usize,
        all: bool,
    },
    /// The window in front.
    Front,
    Everything,
    /// What the phrase does not name.
    Rest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub who: Who,
    /// Where it is now, when none was said.
    pub to: Option<Side>,
    pub how: Option<How>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    Steps(Vec<Step>),
    /// What is on each screen goes to the other one.
    Swap,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Frame {
    pub fn holds_middle_of(&self, other: &Self) -> bool {
        let (x, y) = (other.x + other.w / 2.0, other.y + other.h / 2.0);
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }

    fn placed(&self, how: How) -> Self {
        let w = match how {
            How::Left | How::Right => (self.w / 2.0).round(),
            How::Fill | How::Full => self.w,
        };
        let x = if how == How::Right {
            self.x + w
        } else {
            self.x
        };
        Self { x, w, ..*self }
    }

    /// The same part of another screen.
    fn moved(&self, from: &Self, to: &Self) -> Self {
        let (across, down) = (to.w / from.w, to.h / from.h);
        let (w, h) = ((self.w * across).min(to.w), (self.h * down).min(to.h));
        let x = to.x + ((self.x - from.x) * across).clamp(0.0, to.w - w);
        let y = to.y + ((self.y - from.y) * down).clamp(0.0, to.h - h);
        Self { x, y, w, h }
    }
}

/// The words of a text, without capitals, accents or marks.
pub fn words(text: &str) -> Vec<String> {
    let plain: String = text
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    plain.split_whitespace().map(str::to_string).collect()
}

/// The names of the apps, in words, and whether each one is open.
pub type Names = [(Vec<String>, bool)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Who(Who),
    /// «Send it»: only counts when nothing else was named.
    It,
    /// `from` when it says where something is: «what is on the TV».
    Side {
        to: Side,
        from: bool,
    },
    How(How),
    Swap,
    /// The word at this place says nothing known.
    Unknown(usize),
}

const TV: Item = Item::Side {
    to: Side::Tv,
    from: false,
};
const COMPUTER: Item = Item::Side {
    to: Side::Computer,
    from: false,
};

/// Longer ones before the shorter ones that begin the same.
const PHRASES: &[(&str, Item)] = &[
    ("pantalla completa", Item::How(How::Full)),
    ("full screen", Item::How(How::Full)),
    ("fullscreen", Item::How(How::Full)),
    ("izquierda", Item::How(How::Left)),
    ("left", Item::How(How::Left)),
    ("derecha", Item::How(How::Right)),
    ("right", Item::How(How::Right)),
    ("maximiza", Item::How(How::Fill)),
    ("maximizada", Item::How(How::Fill)),
    ("maximizado", Item::How(How::Fill)),
    ("maximize", Item::How(How::Fill)),
    ("maximized", Item::How(How::Fill)),
    ("televisor", TV),
    ("television", TV),
    ("tele", TV),
    ("tv", TV),
    ("telly", TV),
    ("otra pantalla", TV),
    ("segunda pantalla", TV),
    ("pantalla grande", TV),
    ("pantalla externa", TV),
    ("pantalla extendida", TV),
    ("other screen", TV),
    ("second screen", TV),
    ("big screen", TV),
    ("monitor", TV),
    ("mac", COMPUTER),
    ("macbook", COMPUTER),
    ("computador", COMPUTER),
    ("computadora", COMPUTER),
    ("portatil", COMPUTER),
    ("computer", COMPUTER),
    ("laptop", COMPUTER),
    ("todo lo demas", Item::Who(Who::Rest)),
    ("todos los demas", Item::Who(Who::Rest)),
    ("todas las demas", Item::Who(Who::Rest)),
    ("todo el resto", Item::Who(Who::Rest)),
    ("lo demas", Item::Who(Who::Rest)),
    ("los demas", Item::Who(Who::Rest)),
    ("las demas", Item::Who(Who::Rest)),
    ("el resto", Item::Who(Who::Rest)),
    ("everything else", Item::Who(Who::Rest)),
    ("all the rest", Item::Who(Who::Rest)),
    ("the rest", Item::Who(Who::Rest)),
    ("todo", Item::Who(Who::Everything)),
    ("todos", Item::Who(Who::Everything)),
    ("todas", Item::Who(Who::Everything)),
    ("everything", Item::Who(Who::Everything)),
    ("all", Item::Who(Who::Everything)),
    ("esta ventana", Item::Who(Who::Front)),
    ("esa ventana", Item::Who(Who::Front)),
    ("this window", Item::Who(Who::Front)),
    ("that window", Item::Who(Who::Front)),
    ("esta app", Item::Who(Who::Front)),
    ("this app", Item::Who(Who::Front)),
    ("esto", Item::It),
    ("this", Item::It),
    ("it", Item::It),
    ("ventana", Item::It),
    ("window", Item::It),
    ("intercambia", Item::Swap),
    ("intercambiar", Item::Swap),
    ("intercambialas", Item::Swap),
    ("swap", Item::Swap),
];

/// The verbs that place windows.
const VERBS: &str = "\
    dejando manten conserva conservar pasa pase pasar pases manda mande mandar mandes envia \
    envie enviar envies pon ponga \
    poner pongas mueve mueva mover muevas trae traiga traer traigas lleva lleve llevar \
    lleves deja deje dejar dejes saca saque sacar saques quita quite quitar quites coloca \
    coloque colocar sal salir put move send bring take keep leave exit";

/// Words that go with an order and change nothing.
const FILLER: &str = "\
    a al ante con de del desde e el en entre es esa ese eso esta este la las le les lo los \
    me mi mis nos o para por que se si su sus te tu un una unos unas y ya ahi aqui aca alla \
    ahora ahorita entonces luego despues tambien ademas solo solamente bien mejor favor \
    gracias porfa porfavor quiero quisiera necesito puedes podrias puede haz hazme hacer ok \
    okay vale listo dale bueno oye eh mmm lado parte mitad pantalla ventanas app apps \
    aplicacion aplicaciones programa programas abierto abierta abiertos abiertas modo hacia \
    sobre queda quede queden quedar sea vaya vayan actual frente adelante the an and to on \
    in of at my please can could you i want would like windows application applications \
    program programs screen now also then too for from with just thanks so that s hey side \
    half mode make current front into is be out one them padlab turn toma tome tomar sola unica single";

/// Whether a list written as one text has a word.
pub fn has(list: &str, word: &str) -> bool {
    list.split(' ').any(|w| w == word)
}

pub fn is_filler(word: &str) -> bool {
    has(FILLER, word)
}

/// The verb of a word that also carries what it acts on: «ciérralo», «pásamela».
pub fn verb(word: &str) -> (&str, bool) {
    const IT: &[&str] = &["melos", "melas", "melo", "mela", "los", "las", "lo", "la"];
    let carried = IT.iter().find_map(|end| word.strip_suffix(end));
    match carried.filter(|v| v.len() > 2) {
        Some(verb) => (verb, true),
        None => {
            let bare = ["me", "le", "les"]
                .iter()
                .find_map(|e| word.strip_suffix(e));
            (bare.filter(|v| v.len() > 2).unwrap_or(word), false)
        }
    }
}

/// Whether a word places windows, and whether it carries which one.
pub fn places(word: &str) -> Option<bool> {
    let (bare, it) = verb(word);
    if has(VERBS, word) {
        return Some(false);
    }
    has(VERBS, bare).then_some(it)
}

/// How a dictation may write the names it does not know.
const HEARD: &[(&str, &[&str])] = &[
    (
        "edge",
        &["edch", "etch", "ech", "edg", "eds", "egde", "hedge"],
    ),
    ("brave", &["breiv", "breif", "brief", "breib", "brey"]),
    ("chrome", &["crom", "cromo", "crome"]),
    ("claude", &["cloud", "clod", "claud", "clau"]),
    ("whatsapp", &["wasap", "guasap", "wasa"]),
    ("spotify", &["espotify", "espotifai"]),
    ("orca", &["horca"]),
];

/// Words of an app's name that do not tell it apart.
const COMMON: &[&str] = &[
    "microsoft",
    "google",
    "apple",
    "adobe",
    "studio",
    "app",
    "browser",
    "desktop",
    "the",
    "de",
    "del",
    "la",
    "el",
    "los",
    "las",
    "y",
    "and",
    "for",
    "para",
    "of",
    "en",
    "a",
    "pro",
    "visual",
    "x",
    "it",
    "sistema",
    "system",
    "pantalla",
    "screen",
    "ventana",
    "window",
];

pub fn one_apart(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[same..], &b[same..]);
    match a.len().cmp(&b.len()) {
        std::cmp::Ordering::Equal => a.is_empty() || a[1..] == b[1..],
        std::cmp::Ordering::Less => b[1..] == *a,
        std::cmp::Ordering::Greater => a[1..] == *b,
    }
}

/// The app named at the start of `said`, and how many words it takes.
fn app_at(said: &[String], apps: &Names) -> Option<(usize, usize)> {
    if let Some(found) = whole_app_at(said, apps) {
        return Some(found);
    }
    // Part of a long name: «Visual Studio».
    for count in (2..=said.len().min(4)).rev() {
        if let Some(at) = apps.iter().position(|(n, _)| n.starts_with(&said[..count])) {
            return Some((at, count));
        }
    }
    let word = said.first()?;
    if COMMON.contains(&word.as_str()) {
        return None;
    }
    let by = |is: &dyn Fn(&str) -> bool, closed: bool| {
        apps.iter().position(|(name, open)| {
            let known = |w: &String| !COMMON.contains(&w.as_str()) && is(w);
            (closed || *open) && name.iter().any(known)
        })
    };
    let alike = |name: &str| {
        let sounds = HEARD.iter().find(|(of, _)| *of == name);
        sounds.is_some_and(|(_, list)| list.contains(&word.as_str()))
    };
    let known = is_filler(word) || places(word).is_some();
    let near = |name: &str| !known && word.len() > 4 && name.len() > 4 && one_apart(name, word);
    by(&|name| name == word, true)
        .or_else(|| by(&alike, true))
        .or_else(|| by(&near, false))
        .map(|at| (at, 1))
}

/// Its whole name; also split or joined by the dictation («whats app»).
pub fn whole_app_at(said: &[String], apps: &Names) -> Option<(usize, usize)> {
    (1..=said.len().min(4)).rev().find_map(|count| {
        let joined = said[..count].concat();
        let at = apps.iter().position(|(name, _)| name.concat() == joined);
        at.map(|at| (at, count))
    })
}

/// What the words name, in order.
pub fn items(said: &[String], apps: &Names) -> Vec<Item> {
    let spots = spots(said, apps).into_iter();
    spots.map(|(item, _, _)| item).collect()
}

/// The same, with the word each one begins at and how many it takes.
pub fn spots(said: &[String], apps: &Names) -> Vec<(Item, usize, usize)> {
    const OUT: &[&str] = &[
        "quita", "quitar", "quitale", "sal", "salir", "saca", "sacar", "sin", "exit", "leave",
        "out",
    ];
    const FROM: &[&str] = &["de", "del", "desde", "from"];
    let mut items: Vec<(Item, usize, usize)> = Vec::new();
    let mut at = 0;
    while at < said.len() {
        let rest = &said[at..];
        let phrase = PHRASES.iter().find_map(|(text, item)| {
            let count = text.split(' ').count();
            let is = rest.len() >= count && text.split(' ').eq(&rest[..count]);
            is.then_some((*item, count))
        });
        let before = |near: usize, list: &[&str]| {
            let from = at.saturating_sub(near);
            said[from..at].iter().any(|w| list.contains(&w.as_str()))
        };
        let (item, count) = match phrase {
            Some((Item::How(How::Full), count)) if before(4, OUT) => {
                (Some(Item::How(How::Fill)), count)
            }
            Some((Item::Side { to, .. }, count)) => {
                let from = before(2, FROM);
                (Some(Item::Side { to, from }), count)
            }
            Some((item, count)) => (Some(item), count),
            None => match app_at(rest, apps) {
                Some((app, count)) => {
                    // «All the windows of Edge».
                    let all = items
                        .last()
                        .is_some_and(|i| i.0 == Item::Who(Who::Everything));
                    if all {
                        items.pop();
                    }
                    (Some(Item::Who(Who::App { at: app, all })), count)
                }
                None => match places(&rest[0]) {
                    Some(it) => (it.then_some(Item::It), 1),
                    None if is_filler(&rest[0]) => (None, 1),
                    None => (Some(Item::Unknown(at)), 1),
                },
            },
        };
        items.extend(item.map(|item| (item, at, count)));
        at += count;
    }
    items
}

/// Where a phrase puts the windows. When it says nothing clear, the word that is not known.
pub fn understand(said: &[String], apps: &Names) -> Result<Wish, Option<String>> {
    let items = items(said, apps);
    if let Some(Item::Unknown(at)) = items.iter().find(|i| matches!(i, Item::Unknown(_))) {
        return Err(said.get(*at).cloned());
    }
    place(items).ok_or(None)
}

pub fn place(mut items: Vec<Item>) -> Option<Wish> {
    if items.contains(&Item::Swap) {
        return Some(Wish::Swap);
    }
    // «From the Mac to the TV»: only the second one is where it goes.
    let mut at = 0;
    while at + 1 < items.len() {
        let next = matches!(items[at + 1], Item::Side { .. });
        if next && matches!(items[at], Item::Side { from: true, .. }) {
            items.remove(at);
        } else {
            at += 1;
        }
    }
    if !items.iter().any(|i| matches!(i, Item::Who(_))) {
        // «Send it to the TV», «full screen»: the one in front.
        let says = |i: &Item| matches!(i, Item::It | Item::How(_));
        if !items.iter().any(says) {
            return None;
        }
        items.insert(0, Item::Who(Who::Front));
    }
    items.retain(|i| *i != Item::It);

    // «On the TV Edge and on the Mac Brave», or «Edge on the TV and Brave on the Mac».
    let ahead = items.iter().find(|i| !matches!(i, Item::How(_)));
    let side_first = matches!(ahead, Some(Item::Side { .. }));
    let mut steps: Vec<Step> = Vec::new();
    let mut side = None;
    // The first step still without a side, and a how said before any window.
    let (mut open, mut early) = (0, None);
    let last = items.len().saturating_sub(1);
    for (i, item) in items.into_iter().enumerate() {
        match item {
            Item::Who(who) => steps.push(Step {
                who,
                to: side.filter(|_| side_first),
                how: early.take(),
            }),
            Item::Side { to, .. } => {
                side = Some(to);
                if !side_first {
                    steps[open..].iter_mut().for_each(|s| s.to = side);
                } else if i == last && steps.len() > 1 {
                    // «On the TV Edge and Brave on the Mac».
                    steps.last_mut()?.to = side;
                }
                open = steps.len();
            }
            Item::How(how) => match steps.last_mut() {
                Some(step) => step.how = Some(how),
                None => early = Some(how),
            },
            Item::It | Item::Swap | Item::Unknown(_) => {}
        }
    }
    // «Edge on the TV and Brave too».
    if !side_first {
        let bare = |s: &&mut Step| s.how.is_none();
        steps[open..]
            .iter_mut()
            .filter(bare)
            .for_each(|s| s.to = side);
    }

    let mut merged: Vec<Step> = Vec::new();
    for step in steps {
        match merged.iter_mut().find(|s| s.who == step.who) {
            Some(same) => {
                same.to = step.to.or(same.to);
                same.how = step.how.or(same.how);
            }
            None => merged.push(step),
        }
    }
    merged.retain(|s| s.to.is_some() || s.how.is_some());
    share(&mut merged);
    (!merged.is_empty()).then_some(Wish::Steps(merged))
}

/// Two apps for the same screen go side by side, unless it was said how.
fn share(steps: &mut [Step]) {
    for side in [Side::Tv, Side::Computer] {
        let mut same: Vec<&mut Step> = steps.iter_mut().filter(|s| s.to == Some(side)).collect();
        if let [a, b] = same.as_mut_slice() {
            let plain = |s: &Step| s.how.is_none() && matches!(s.who, Who::App { all: false, .. });
            if plain(a) && plain(b) {
                (a.how, b.how) = (Some(How::Left), Some(How::Right));
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub use mac::{do_it, leave_full, seen, side_of};

#[cfg(target_os = "macos")]
mod mac {
    use std::thread::sleep;
    use std::time::{Duration, Instant};

    use super::{Frame, How, Side, Step, Who, Wish};
    use crate::switcher::mac::Window;
    use crate::switcher::{self, AppInfo};
    use crate::tv::screens::{self, Shared};

    struct Desk<'a> {
        computer: Frame,
        /// Only when it is one more screen.
        tv: Option<Frame>,
        apps: &'a [AppInfo],
    }

    impl Desk<'_> {
        fn frame(&self, side: Side) -> Result<Frame, String> {
            match side {
                Side::Computer => Ok(self.computer),
                Side::Tv => self.tv.ok_or_else(|| t!("arrange.no_tv").to_string()),
            }
        }

        fn side_of(&self, window: &Frame) -> Side {
            let there = self.tv.is_some_and(|tv| tv.holds_middle_of(window));
            if there { Side::Tv } else { Side::Computer }
        }

        /// Puts a window on a side. Without a how, one that is there already stays as it is.
        fn put(&self, window: &Window, to: Option<Side>, how: Option<How>) -> Result<bool, String> {
            let Some(now) = window.frame() else {
                return Ok(false);
            };
            let from = self.side_of(&now);
            let to = to.unwrap_or(from);
            let full = window.is_full();
            if from == to && (how.is_none() || (full && how == Some(How::Full))) {
                return Ok(true);
            }
            let screen = self.frame(to)?;
            if full {
                leave_full(window);
            }
            let goal = screen.placed(how.unwrap_or(How::Fill));
            Ok(self.place(window, &goal, &screen)
                && (how != Some(How::Full) || window.set_full(true)))
        }

        /// Moves it keeping the part of the screen it takes.
        fn carry(&self, window: &Window, to: Side) -> Result<bool, String> {
            let Some(now) = window.frame() else {
                return Ok(false);
            };
            let from = self.side_of(&now);
            if from == to {
                return Ok(true);
            }
            let screen = self.frame(to)?;
            let goal = if window.is_full() {
                leave_full(window);
                screen
            } else {
                now.moved(&self.frame(from)?, &screen)
            };
            Ok(self.place(window, &goal, &screen))
        }

        fn place(&self, window: &Window, goal: &Frame, screen: &Frame) -> bool {
            // An app may limit the size by the screen it is leaving: once there, again.
            for _ in 0..3 {
                window.set_frame(goal);
                sleep(Duration::from_millis(150));
                let near = |now: Frame| {
                    let off = [
                        now.x - goal.x,
                        now.y - goal.y,
                        now.w - goal.w,
                        now.h - goal.h,
                    ];
                    off.iter().all(|d| d.abs() < 3.0)
                };
                if window.frame().is_some_and(near) {
                    break;
                }
            }
            // Some do not take any size, but they are there.
            window
                .frame()
                .is_some_and(|now| screen.holds_middle_of(&now))
        }
    }

    pub fn leave_full(window: &Window) {
        window.set_full(false);
        let limit = Instant::now() + Duration::from_secs(4);
        while window.is_full() && Instant::now() < limit {
            sleep(Duration::from_millis(100));
        }
        // The animation still runs, and moves the window at its end.
        sleep(Duration::from_millis(900));
    }

    /// The windows of an app, the last used first; it opens when it is closed.
    fn windows_of(app: &AppInfo) -> Result<Vec<Window>, String> {
        let gone = || t!("arrange.no_window", app = app.name);
        let mut pid = app.pid;
        if app.is_closed() {
            switcher::open(&app.path)?;
        } else {
            let list = Window::of(pid);
            if !list.is_empty() {
                return Ok(list);
            }
            // In another space, or closed: at the front they can be seen.
            switcher::open(&app.path)?;
        }
        let limit = Instant::now() + Duration::from_secs(12);
        while Instant::now() < limit {
            sleep(Duration::from_millis(300));
            pid = switcher::mac::pid_of(&app.bundle).unwrap_or(pid);
            let list = Window::of(pid);
            if !list.is_empty() {
                sleep(Duration::from_millis(400));
                return Ok(list);
            }
        }
        Err(gone())
    }

    /// Its windows that are not in the Dock.
    pub fn seen(app: &AppInfo) -> Vec<Window> {
        let mut list = Window::of(app.pid);
        list.retain(|w| !w.is_minimized());
        list
    }

    /// The screen a window is on.
    pub fn side_of(window: &Window) -> Side {
        let there = |now| {
            let (_, tv) = screens::frames()?;
            Some(tv?.holds_middle_of(&now))
        };
        match window.frame().and_then(there) {
            Some(true) => Side::Tv,
            _ => Side::Computer,
        }
    }

    /// Places the windows. The first `open` apps are the ones open. Returns what was done.
    pub fn do_it(wish: &Wish, apps: &[AppInfo], open: usize) -> Result<String, String> {
        let needs_tv = match wish {
            Wish::Swap => true,
            Wish::Steps(steps) => steps.iter().any(|s| s.to == Some(Side::Tv)),
        };
        // Mirrored, both show the same: there is no other place to go.
        if needs_tv && matches!(screens::now(), Some(Shared::SameTv | Shared::SameComputer)) {
            if !screens::share(Shared::More) {
                return Err(crate::tv::Error::Unshared.text().into());
            }
            crate::tv::look_shared();
            sleep(Duration::from_millis(1500));
        }
        let (computer, tv) = screens::frames().ok_or_else(|| t!("arrange.no_tv").to_string())?;
        let desk = Desk { computer, tv, apps };
        if needs_tv && desk.tv.is_none() {
            return Err(t!("arrange.no_tv").into());
        }
        match wish {
            Wish::Swap => {
                let mut all = Vec::new();
                for app in &desk.apps[..open] {
                    all.extend(seen(app));
                }
                for window in all {
                    let Some(now) = window.frame() else { continue };
                    let to = match desk.side_of(&now) {
                        Side::Tv => Side::Computer,
                        Side::Computer => Side::Tv,
                    };
                    desk.carry(&window, to)?;
                }
                Ok(t!("arrange.swapped").into())
            }
            Wish::Steps(steps) => follow(&desk, steps, open),
        }
    }

    fn follow(desk: &Desk, steps: &[Step], open: usize) -> Result<String, String> {
        let front = switcher::frontmost().map(|(pid, _)| pid);
        let mut told = Vec::new();
        let mut stuck = Vec::new();
        for step in steps {
            let (name, done) = match step.who {
                Who::App { at, all } => {
                    let app = &desk.apps[at];
                    let list = windows_of(app)?;
                    let count = if all { list.len() } else { 1 };
                    let mut done = true;
                    // The last used one ends on top.
                    for window in list[..count].iter().rev() {
                        window.show();
                        done &= desk.put(window, step.to, step.how)?;
                        window.raise();
                    }
                    (app.name.clone(), done)
                }
                Who::Front => {
                    let app = desk.apps.iter().find(|a| Some(a.pid) == front);
                    let app = app.ok_or_else(|| t!("arrange.no_front").to_string())?;
                    let list = seen(app);
                    let window = list.first();
                    let window = window.ok_or_else(|| t!("arrange.no_window", app = app.name))?;
                    (app.name.clone(), desk.put(window, step.to, step.how)?)
                }
                Who::Everything | Who::Rest => {
                    let named = |i: usize| {
                        let is = |s: &Step| matches!(s.who, Who::App { at, .. } if at == i);
                        steps.iter().any(is)
                    };
                    for (_, app) in desk.apps[..open]
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| !named(*i))
                    {
                        for window in seen(app) {
                            match step.how {
                                // One that does not let itself be moved does not stop the others.
                                None => desk.carry(&window, step.to.unwrap_or(Side::Computer))?,
                                how => desk.put(&window, step.to, how)?,
                            };
                        }
                    }
                    let rest = step.who == Who::Rest;
                    let name = if rest {
                        t!("arrange.rest")
                    } else {
                        t!("arrange.everything")
                    };
                    (name.to_string(), true)
                }
            };
            if !done {
                stuck.push(name);
                continue;
            }
            let to = step.to.map(|to| match to {
                Side::Tv => t!("arrange.on_tv"),
                Side::Computer => t!("arrange.on_computer"),
            });
            let how = step.how.map(|how| match how {
                How::Fill => t!("arrange.fill"),
                How::Left => t!("arrange.left"),
                How::Right => t!("arrange.right"),
                How::Full => t!("arrange.full"),
            });
            let place: Vec<_> = to.into_iter().chain(how).collect();
            told.push(format!("{name} → {}", place.join(", ")));
        }
        if stuck.is_empty() {
            Ok(told.join(" · "))
        } else {
            Err(t!("arrange.stuck", app = stuck.join(", ")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const APPS: &[(&str, bool)] = &[
        ("Microsoft Edge", true),
        ("Brave Browser", true),
        ("Orca", true),
        ("WhatsApp", true),
        ("Microsoft Word", true),
        ("Notas", true),
        ("TV", false),
        ("Google Chrome", false),
        ("Visual Studio Code", false),
    ];
    const EDGE: usize = 0;
    const BRAVE: usize = 1;
    const ORCA: usize = 2;

    fn app(at: usize, to: Side, how: Option<How>) -> Step {
        let who = Who::App { at, all: false };
        Step {
            who,
            to: Some(to),
            how,
        }
    }

    fn hear(text: &str) -> Result<Wish, Option<String>> {
        let names: Vec<_> = APPS.iter().map(|(n, on)| (words(n), *on)).collect();
        understand(&words(text), &names)
    }

    fn steps(text: &str) -> Vec<Step> {
        match hear(text) {
            Ok(Wish::Steps(steps)) => steps,
            other => panic!("{text}: {other:?}"),
        }
    }

    #[test]
    fn each_app_goes_where_it_was_said() {
        let both = [app(EDGE, Side::Tv, None), app(BRAVE, Side::Computer, None)];
        for text in [
            "Quiero que Edge lo envíes al televisor, que Brave quede en el Mac.",
            "Edge al televisor y Brave en el Mac",
            "En la tele pon Edge y en el computador Brave.",
            "En el televisor Edge y Brave en el Mac",
            "Pásame Microsoft Edge a la tele y breve al Mac",
            "Manda el edch a la otra pantalla y deja Brave en mi MacBook",
            "Pasa Edge del Mac a la tele y Brave de la tele al Mac",
            "Put Edge on the TV and Brave on the Mac",
        ] {
            assert_eq!(steps(text), both, "{text}");
        }
    }

    #[test]
    fn two_on_the_same_screen_share_it() {
        let shared = [
            app(EDGE, Side::Tv, Some(How::Left)),
            app(ORCA, Side::Tv, Some(How::Right)),
        ];
        for text in [
            "Edge y Orca en la tele",
            "Pon Edge en la tele y Orca también",
            "En la tele Edge a la izquierda y Orca a la derecha",
            "Edge a la izquierda y Orca a la derecha en la tele",
        ] {
            assert_eq!(steps(text), shared, "{text}");
        }
    }

    #[test]
    fn says_how_it_is_seen() {
        let full = [app(EDGE, Side::Tv, Some(How::Full))];
        assert_eq!(steps("Edge en pantalla completa en la tele"), full);
        assert_eq!(steps("Edge on the TV full screen"), full);
        let out = Step {
            who: Who::App {
                at: EDGE,
                all: false,
            },
            to: None,
            how: Some(How::Fill),
        };
        assert_eq!(steps("Quítale la pantalla completa a Edge").len(), 1);
        assert_eq!(steps("Saca Edge de pantalla completa"), [out]);
    }

    #[test]
    fn the_one_in_front_and_all_of_them() {
        let whole = |who, to| Step {
            who,
            to: Some(to),
            how: None,
        };
        for text in [
            "Pásala a la tele",
            "Pasa esta ventana al televisor",
            "Send this to the TV",
        ] {
            assert_eq!(steps(text), [whole(Who::Front, Side::Tv)], "{text}");
        }
        let home = [whole(Who::Everything, Side::Computer)];
        assert_eq!(steps("Trae todo al Mac"), home);
        assert_eq!(steps("Trae todo lo de la tele al Mac"), home);
        let rest = [app(EDGE, Side::Tv, None), whole(Who::Rest, Side::Computer)];
        assert_eq!(steps("Edge en la tele y todo lo demás en el Mac"), rest);
        let all = Who::App {
            at: EDGE,
            all: true,
        };
        assert_eq!(
            steps("Todas las ventanas de Edge a la tele"),
            [whole(all, Side::Tv)]
        );
        assert_eq!(hear("Intercambia las ventanas"), Ok(Wish::Swap));
    }

    #[test]
    fn hears_split_names_and_closed_apps() {
        assert_eq!(steps("whats app en la tele"), [app(3, Side::Tv, None)]);
        assert_eq!(steps("Chrome a la tele"), [app(7, Side::Tv, None)]);
        assert_eq!(
            steps("Visual Studio Code al Mac"),
            [app(8, Side::Computer, None)]
        );
    }

    #[test]
    fn what_is_not_clear_moves_nothing() {
        for (text, word) in [
            ("Firefox a la tele", Some("firefox")),
            ("Edge y Firefox a la tele", Some("firefox")),
            ("Google a la tele", Some("google")),
            ("Hola, ¿cómo estás?", Some("hola")),
            ("Edge", None),
            ("", None),
            ("la tele", None),
        ] {
            assert_eq!(hear(text), Err(word.map(str::to_string)), "{text}");
        }
    }

    #[test]
    fn without_a_name_it_is_the_one_in_front() {
        for (text, how) in [
            ("Ponla en pantalla completa", How::Full),
            ("Pantalla completa", How::Full),
            ("Sal de pantalla completa", How::Fill),
            ("Maximiza", How::Fill),
            ("a la izquierda", How::Left),
        ] {
            let front = Step {
                who: Who::Front,
                to: None,
                how: Some(how),
            };
            assert_eq!(steps(text), [front], "{text}");
        }
    }

    #[test]
    fn keeps_its_part_of_the_screen() {
        let mac = Frame {
            x: 0.0,
            y: 30.0,
            w: 1000.0,
            h: 800.0,
        };
        let tv = Frame {
            x: 1000.0,
            y: 0.0,
            w: 2000.0,
            h: 1000.0,
        };
        assert_eq!(mac.moved(&mac, &tv), tv);
        let half = mac.placed(How::Right);
        assert_eq!(half.moved(&mac, &tv), tv.placed(How::Right));
        assert!(tv.holds_middle_of(&tv.placed(How::Left)));
        assert!(!mac.holds_middle_of(&tv));
    }
}
