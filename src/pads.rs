//! The pad in the hand: which buttons it has, what is printed on them and how to reach the ones it
//! lacks. PadLab works with the 17 controls of [`Control`]; this says how each looks on this pad.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use serde::{Deserialize, Serialize};

use crate::input::Control;

/// Where the sticks and the d-pad go in the drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// The left stick above the d-pad, as on Xbox.
    Offset,
    /// The d-pad above, as on PlayStation and on pads without sticks.
    Level,
}

/// How the four face buttons are painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Faces {
    /// The colors PadLab gives each one.
    Own,
    /// × ○ □ △.
    Shapes,
    /// Letters without color.
    Plain,
}

/// A kind of pad PadLab knows.
#[derive(Debug)]
pub struct Model {
    pub id: &'static str,
    pub name: &'static str,
    /// USB vendor and product.
    pub ids: &'static [(u16, u16)],
    /// What is printed on A, B, X, Y, LB, RB, LT, RT, L3, R3, View, Menu and Home, by position.
    /// Empty: the word in the language of the interface.
    printed: [&'static str; 13],
    lacks: &'static [Control],
    pub sticks: u8,
    pub layout: Layout,
    pub faces: Faces,
}

const NAMED: [Control; 13] = [
    Control::A,
    Control::B,
    Control::X,
    Control::Y,
    Control::Lb,
    Control::Rb,
    Control::Lt,
    Control::Rt,
    Control::L3,
    Control::R3,
    Control::View,
    Control::Menu,
    Control::Home,
];
pub const ARROWS: [Control; 4] = [Control::Up, Control::Down, Control::Left, Control::Right];

/// A PlayStation pad, whose two small buttons change their name with each generation.
const fn playstation(
    id: &'static str,
    name: &'static str,
    ids: &'static [(u16, u16)],
    small: [&'static str; 2],
) -> Model {
    Model {
        id,
        name,
        ids,
        printed: [
            "×", "○", "□", "△", "L1", "R1", "L2", "R2", "L3", "R3", small[0], small[1], "PS",
        ],
        lacks: &[],
        sticks: 2,
        layout: Layout::Level,
        faces: Faces::Shapes,
    }
}

const fn nintendo(id: &'static str, name: &'static str, ids: &'static [(u16, u16)]) -> Model {
    Model {
        id,
        name,
        ids,
        printed: [
            "B", "A", "Y", "X", "L", "R", "ZL", "ZR", "L3", "R3", "-", "+", "HOME",
        ],
        lacks: &[],
        sticks: 2,
        layout: Layout::Offset,
        faces: Faces::Plain,
    }
}

/// Half of a Joy-Con pair, held sideways.
const fn joycon(
    id: &'static str,
    name: &'static str,
    ids: &'static [(u16, u16)],
    faces: [&'static str; 4],
    small: [&'static str; 2],
) -> Model {
    Model {
        id,
        name,
        ids,
        printed: [
            faces[0], faces[1], faces[2], faces[3], "SL", "SR", "", "", "L3", "", small[0],
            small[1], "",
        ],
        lacks: &[
            Control::Lt,
            Control::Rt,
            Control::R3,
            Control::Home,
            Control::Up,
            Control::Down,
            Control::Left,
            Control::Right,
        ],
        sticks: 1,
        layout: Layout::Offset,
        faces: Faces::Plain,
    }
}

/// The pads PadLab knows; the first one is what any other is taken for.
pub static MODELS: [Model; 16] = [
    Model {
        id: "xbox",
        name: "Xbox",
        ids: &[],
        printed: [
            "A", "B", "X", "Y", "LB", "RB", "LT", "RT", "L3", "R3", "", "", "Home",
        ],
        lacks: &[],
        sticks: 2,
        layout: Layout::Offset,
        faces: Faces::Own,
    },
    playstation(
        "ps5",
        "PlayStation 5 · DualSense",
        &[(0x054c, 0x0ce6), (0x054c, 0x0df2)],
        ["CREATE", "OPTIONS"],
    ),
    playstation(
        "ps4",
        "PlayStation 4 · DualShock 4",
        &[(0x054c, 0x05c4), (0x054c, 0x09cc)],
        ["SHARE", "OPTIONS"],
    ),
    playstation(
        "ps3",
        "PlayStation 3 · DualShock 3",
        &[(0x054c, 0x0268)],
        ["SELECT", "START"],
    ),
    nintendo("switch-pro", "Nintendo Switch Pro", &[(0x057e, 0x2009)]),
    nintendo("switch2-pro", "Nintendo Switch 2 Pro", &[(0x057e, 0x2069)]),
    joycon(
        "joycon-l",
        "Joy-Con (L)",
        &[(0x057e, 0x2006)],
        ["←", "↓", "↑", "→"],
        ["CAPTURE", "-"],
    ),
    joycon(
        "joycon-r",
        "Joy-Con (R)",
        &[(0x057e, 0x2007)],
        ["A", "X", "B", "Y"],
        ["HOME", "+"],
    ),
    Model {
        id: "snes",
        name: "Super Nintendo",
        ids: &[(0x057e, 0x2017)],
        printed: [
            "B", "A", "Y", "X", "L", "R", "ZL", "ZR", "", "", "SELECT", "START", "",
        ],
        lacks: &[Control::L3, Control::R3, Control::Home],
        sticks: 0,
        layout: Layout::Level,
        faces: Faces::Plain,
    },
    Model {
        id: "n64",
        name: "Nintendo 64",
        ids: &[(0x057e, 0x2019)],
        printed: [
            "A", "B", "", "", "L", "R", "Z", "ZR", "", "", "", "START", "HOME",
        ],
        lacks: &[
            Control::X,
            Control::Y,
            Control::L3,
            Control::R3,
            Control::View,
        ],
        sticks: 2,
        layout: Layout::Level,
        faces: Faces::Plain,
    },
    Model {
        id: "gamecube",
        name: "GameCube",
        ids: &[(0x057e, 0x2073)],
        printed: [
            "A", "X", "B", "Y", "ZL", "Z", "L", "R", "", "", "", "START", "HOME",
        ],
        lacks: &[Control::L3, Control::R3, Control::View],
        sticks: 2,
        layout: Layout::Offset,
        faces: Faces::Plain,
    },
    Model {
        id: "nes",
        name: "NES",
        ids: &[(0x1292, 0x464b)],
        printed: [
            "A", "B", "", "", "", "", "", "", "", "", "SELECT", "START", "",
        ],
        lacks: &[
            Control::X,
            Control::Y,
            Control::Lb,
            Control::Rb,
            Control::Lt,
            Control::Rt,
            Control::L3,
            Control::R3,
            Control::Home,
        ],
        sticks: 0,
        layout: Layout::Level,
        faces: Faces::Plain,
    },
    Model {
        id: "megadrive",
        name: "Mega Drive · Genesis",
        ids: &[(0x1292, 0x4745)],
        printed: [
            "A", "B", "X", "Y", "", "Z", "MODE", "C", "", "", "", "START", "",
        ],
        lacks: &[
            Control::Lb,
            Control::L3,
            Control::R3,
            Control::View,
            Control::Home,
        ],
        sticks: 0,
        layout: Layout::Level,
        faces: Faces::Plain,
    },
    Model {
        id: "sn30-pro",
        name: "8BitDo SN30 Pro",
        ids: &[
            (0x2dc8, 0x6001),
            (0x2dc8, 0x6101),
            (0x2dc8, 0x6002),
            (0x2dc8, 0x6102),
        ],
        printed: [
            "B", "A", "Y", "X", "L", "R", "L2", "R2", "L3", "R3", "SELECT", "START", "HOME",
        ],
        lacks: &[],
        sticks: 2,
        layout: Layout::Level,
        faces: Faces::Plain,
    },
    Model {
        id: "stadia",
        name: "Google Stadia",
        ids: &[(0x18d1, 0x9400)],
        printed: [
            "A",
            "B",
            "X",
            "Y",
            "L1",
            "R1",
            "L2",
            "R2",
            "L3",
            "R3",
            "•••",
            "≡",
            "HOME",
        ],
        lacks: &[],
        sticks: 2,
        layout: Layout::Level,
        faces: Faces::Plain,
    },
    Model {
        id: "arcade",
        name: "Arcade · Hori Fighting Stick",
        ids: &[(0x0f0d, 0x0087), (0x0f0d, 0x0088)],
        printed: [
            "×", "○", "□", "△", "L1", "R1", "L2", "R2", "L3", "R3", "SHARE", "OPTIONS", "PS",
        ],
        lacks: &[],
        sticks: 0,
        layout: Layout::Level,
        faces: Faces::Shapes,
    },
];

pub fn model(id: &str) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.id == id)
}

impl Model {
    /// Its A is where Xbox has B, as on Nintendo's pads.
    pub fn letters_cross(&self) -> bool {
        self.printed[0] == "B" && self.printed[1] == "A"
    }
}

/// A connected pad, as the system describes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub ids: Option<(u16, u16)>,
    /// What its driver says it lacks, when it says it.
    pub lacks: Option<HashSet<Control>>,
}

impl Device {
    /// The model it says it is. Many pads say they are Xbox's, and they work like one.
    pub fn model(&self) -> &'static Model {
        let same = |m: &&Model| self.ids.is_some_and(|ids| m.ids.contains(&ids));
        if let Some(model) = MODELS.iter().find(same) {
            return model;
        }
        let name = self.name.to_lowercase();
        let says = |words: &[&str]| words.iter().any(|w| name.contains(w));
        let id = if says(&["dualsense", "ps5"]) {
            "ps5"
        } else if says(&["dualshock 4", "ps4"]) || self.ids.is_some_and(|(v, _)| v == 0x054c) {
            "ps4"
        } else if says(&["ps3", "playstation(r)3"]) {
            "ps3"
        } else if says(&["switch pro", "pro controller"]) {
            "switch-pro"
        } else {
            "xbox"
        };
        model(id).unwrap_or(&MODELS[0])
    }

    /// What its settings are kept under.
    fn key(&self) -> String {
        match self.ids {
            Some((vendor, product)) => format!("{vendor:04x}:{product:04x}"),
            None => self.name.clone(),
        }
    }
}

/// What the user changed of one button.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Own {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    /// A small PNG, in base64, so the file can be shared in one piece.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

/// The settings of one pad; also what is exported and imported.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// The model chosen by hand; without one, the one detected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// A is the button that says A, not the one below.
    pub by_letter: bool,
    pub buttons: BTreeMap<Control, Own>,
}

impl Prefs {
    /// Without what says nothing.
    fn tidy(mut self) -> Self {
        self.buttons.retain(|_, own| *own != Own::default());
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The model the pad in the hand pretends to be.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub simulate: Option<String>,
    pub pads: BTreeMap<String, Prefs>,
}

/// How a control is reached on this pad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Direct,
    /// Holding this one (only LT, which is held with others).
    Held(Control),
    /// Holding the first and pressing the second.
    Chord(Control, Control),
    None,
}

/// A pad as PadLab shows it and reads it.
#[derive(Debug)]
pub struct Face {
    pub model: &'static Model,
    pub simulated: bool,
    pub by_letter: bool,
    lacks: HashSet<Control>,
    own: BTreeMap<Control, Own>,
    /// Held, it stands for LT.
    pub layer: Option<Control>,
    /// Held, it gives the buttons the pad lacks.
    pub shift: Option<Control>,
    chords: Vec<(Control, Control)>,
}

/// The buttons that do something in PadLab, first the ones that are missed the most, and what goes
/// best with each.
const WANTED: [(Control, Control); 9] = [
    (Control::Lb, Control::Up),
    (Control::X, Control::A),
    (Control::Y, Control::B),
    (Control::Rb, Control::Down),
    (Control::Rt, Control::Right),
    (Control::R3, Control::Left),
    (Control::View, Control::Down),
    (Control::Menu, Control::Down),
    (Control::L3, Control::Up),
];

impl Face {
    pub fn new(model: &'static Model, device: Option<&Device>, prefs: &Prefs) -> Self {
        let told = device.and_then(|d| d.lacks.clone());
        // Xbox's is what everything unknown is taken for: it lacks nothing.
        let lacks = match told {
            Some(told) if model.id != "xbox" => told,
            _ => model.lacks.iter().copied().collect(),
        };
        let mut face = Self {
            model,
            simulated: false,
            by_letter: prefs.by_letter && model.letters_cross(),
            lacks,
            own: prefs.clone().tidy().buttons,
            layer: None,
            shift: None,
            chords: Vec::new(),
        };
        face.stand_in();
        face
    }

    /// Finds how to reach what it lacks.
    fn stand_in(&mut self) {
        if !self.has(Control::Lt) {
            let holders = [Control::View, Control::Rb, Control::L3, Control::Home];
            self.layer = holders.into_iter().find(|c| self.has(*c));
        }
        if WANTED.iter().all(|(c, _)| self.has(*c)) {
            return;
        }
        let holders = [Control::Menu, Control::View, Control::Home, Control::Rb];
        let free = |c: &Control| self.has(*c) && Some(*c) != self.layer;
        self.shift = holders.into_iter().find(free);
        if self.shift.is_none() {
            return;
        }
        // The stick stands for the d-pad.
        let usable = |c: Control| {
            Some(c) != self.shift
                && Some(c) != self.layer
                && (self.has(c) || (ARROWS.contains(&c) && self.model.sticks > 0))
        };
        let others = [Control::X, Control::Y, Control::Rb, Control::Lb];
        let slots = ARROWS.into_iter().chain([Control::A, Control::B]);
        let slots: Vec<Control> = slots.chain(others).filter(|c| usable(*c)).collect();
        let mut chords: Vec<(Control, Control)> = Vec::new();
        for (control, best) in WANTED {
            if self.has(control) {
                continue;
            }
            let open = |c: &Control| !chords.iter().any(|(_, slot)| slot == c);
            // What another one still to come goes best with is left for it.
            let kept = |c: &Control| {
                let mut rest = WANTED.iter().skip_while(|(w, _)| *w != control).skip(1);
                rest.any(|(w, slot)| slot == c && !self.has(*w))
            };
            let slot = Some(best)
                .filter(|c| slots.contains(c) && open(c))
                .or_else(|| slots.iter().copied().find(|c| open(c) && !kept(c)))
                .or_else(|| slots.iter().copied().find(open));
            if let Some(slot) = slot {
                chords.push((control, slot));
            }
        }
        self.chords = chords;
    }

    pub fn has(&self, control: Control) -> bool {
        !self.lacks.contains(&control)
    }

    /// The controls it has, in PadLab's order.
    pub fn controls(&self) -> Vec<Control> {
        let all = Control::ALL.into_iter();
        all.filter(|c| self.has(*c)).collect()
    }

    pub fn has_arrows(&self) -> bool {
        ARROWS.into_iter().all(|c| self.has(c))
    }

    pub fn sticks(&self) -> u8 {
        self.model.sticks
    }

    /// The control the button in this position is, and the other way around.
    pub fn cross(&self, control: Control) -> Control {
        if !self.by_letter {
            return control;
        }
        match control {
            Control::A => Control::B,
            Control::B => Control::A,
            Control::X => Control::Y,
            Control::Y => Control::X,
            other => other,
        }
    }

    pub fn own(&self, position: Control) -> Option<&Own> {
        self.own.get(&position)
    }

    /// What the maker prints on the button in this position.
    pub fn maker(&self, position: Control) -> &'static str {
        let at = NAMED.iter().position(|c| *c == position);
        match at.map(|at| self.model.printed[at]) {
            Some(name) if !name.is_empty() => name,
            _ => position.word(),
        }
    }

    /// What is printed on the button in this position, or the user's name for it.
    pub fn printed(&self, position: Control) -> String {
        let own = self.own(position).map(|o| o.name.trim());
        own.filter(|n| !n.is_empty())
            .unwrap_or_else(|| self.maker(position))
            .to_string()
    }

    pub fn route(&self, control: Control) -> Route {
        if self.has(control) {
            return Route::Direct;
        }
        if control == Control::Lt {
            return self.layer.map_or(Route::None, Route::Held);
        }
        let chord = self.chords.iter().find(|(c, _)| *c == control);
        match (self.shift, chord) {
            (Some(shift), Some((_, slot))) => Route::Chord(shift, *slot),
            _ => Route::None,
        }
    }

    /// What holding `shift` and pressing `slot` gives.
    pub fn chord(&self, slot: Control) -> Option<Control> {
        let of = self.chords.iter().find(|(_, s)| *s == slot);
        of.map(|(control, _)| *control)
    }

    /// The buttons to press for a control.
    pub fn parts(&self, control: Control) -> Vec<Control> {
        match self.route(control) {
            Route::Direct | Route::None => vec![control],
            Route::Held(by) => vec![by],
            Route::Chord(shift, slot) => vec![shift, slot],
        }
    }

    /// How to call a control on this pad: «L1», or «START + A» when it lacks it.
    pub fn spell(&self, control: Control) -> String {
        let parts = self.parts(control);
        let arrow = |c: Control| {
            let at = ARROWS.iter().position(|a| *a == c)?;
            (parts.len() > 1).then(|| ["↑", "↓", "←", "→"][at].to_string())
        };
        let name = |c: &Control| arrow(*c).unwrap_or_else(|| self.printed(self.cross(*c)));
        let names: Vec<String> = parts.iter().map(name).collect();
        names.join(" + ")
    }

    /// What cannot be reached from this pad.
    #[cfg(test)]
    pub fn unreachable(&self) -> Vec<Control> {
        let wanted = WANTED.iter().map(|(c, _)| *c).chain([Control::Lt]);
        let mut lost: Vec<Control> = wanted.filter(|c| self.route(*c) == Route::None).collect();
        if !self.has_arrows() && self.sticks() == 0 {
            lost.push(Control::Up);
        }
        lost.extend(
            [Control::A, Control::B]
                .into_iter()
                .filter(|c| !self.has(*c)),
        );
        lost
    }

    /// The text with every `{LT}` as this pad calls it.
    fn fill(&self, template: &str) -> String {
        let mut out = String::with_capacity(template.len());
        let mut rest = template;
        while let Some(start) = rest.find('{') {
            out.push_str(&rest[..start]);
            rest = &rest[start..];
            let end = rest.find('}').map_or(rest.len(), |e| e + 1);
            match named(rest.get(1..end.saturating_sub(1)).unwrap_or_default()) {
                Some(control) => out.push_str(&self.spell(control)),
                None => out.push_str(&rest[..end]),
            }
            rest = &rest[end..];
        }
        out.push_str(rest);
        out
    }
}

/// The control with this short name, the one the code and the texts use: «A», «LT», «MENU».
fn named(name: &str) -> Option<Control> {
    Control::ALL.into_iter().find(|c| c.token() == name)
}

/// The controls in «A», «AA» (twice) or «LT A» (one held).
pub fn controls_of(token: &str) -> Option<Vec<Control>> {
    if token == "AA" {
        return Some(vec![Control::A, Control::A]);
    }
    token.split(' ').map(named).collect()
}

/// `token` as the pad in the hand calls it.
pub fn spell(token: &str) -> String {
    let face = active();
    match controls_of(token) {
        Some(controls) => {
            let names: Vec<String> = controls.into_iter().map(|c| face.spell(c)).collect();
            let short = names.iter().all(|n| n.chars().count() == 1);
            names.join(if short { "" } else { " " })
        }
        None => token.to_string(),
    }
}

/// A text kept for as long as the app runs. Only the names of buttons, and the texts with them.
fn keep(text: String) -> &'static str {
    static KEPT: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let Ok(mut kept) = KEPT.get_or_init(Mutex::default).lock() else {
        return "";
    };
    if let Some(text) = kept.get(text.as_str()) {
        return text;
    }
    let text: &'static str = Box::leak(text.into_boxed_str());
    kept.insert(text);
    text
}

/// The name of a control on the pad in the hand.
pub fn label(control: Control) -> &'static str {
    keep(active().spell(control))
}

/// A text of the interface with the names of the buttons in it.
pub fn text(template: &'static str) -> &'static str {
    let has = |(at, _): (usize, &str)| {
        let next = template[at + 1..].chars().next();
        next.is_some_and(|c| c.is_ascii_uppercase())
    };
    if !template.match_indices('{').any(has) {
        return template;
    }
    type Filled = (u64, HashMap<&'static str, &'static str>);
    static FILLED: OnceLock<Mutex<Filled>> = OnceLock::new();
    let now = generation();
    let Ok(mut filled) = FILLED.get_or_init(Mutex::default).lock() else {
        return template;
    };
    if filled.0 != now {
        *filled = (now, HashMap::new());
    }
    filled
        .1
        .entry(template)
        .or_insert_with(|| keep(active().fill(template)))
}

#[derive(Default)]
struct State {
    settings: Settings,
    device: Option<Device>,
    /// For a look at it, without keeping anything.
    preview: bool,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(Mutex::default)
}

fn current() -> &'static RwLock<Arc<Face>> {
    static CURRENT: OnceLock<RwLock<Arc<Face>>> = OnceLock::new();
    CURRENT.get_or_init(|| RwLock::new(Arc::new(plain())))
}

fn plain() -> Face {
    Face::new(&MODELS[0], None, &Prefs::default())
}

static GENERATION: AtomicU64 = AtomicU64::new(0);

/// It changes with the pad and with its settings.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
        + if crate::i18n::lang() == crate::i18n::Lang::En {
            1 << 60
        } else {
            0
        }
}

/// The pad in the hand.
pub fn active() -> Arc<Face> {
    current()
        .read()
        .map_or_else(|_| Arc::new(plain()), |f| Arc::clone(&f))
}

fn resolve(state: &State) -> Face {
    let (key, detected) = place(state);
    let prefs = state.settings.pads.get(&key).cloned().unwrap_or_default();
    let simulated = state.settings.simulate.as_deref().and_then(model);
    let chosen = prefs.model.as_deref().and_then(model);
    let face = match simulated {
        Some(model) => Face::new(model, None, &prefs),
        None => {
            // What the driver says it has goes before what the model should have.
            Face::new(chosen.unwrap_or(detected), state.device.as_ref(), &prefs)
        }
    };
    Face {
        simulated: simulated.is_some(),
        ..face
    }
}

/// What the settings in use are kept under, and the model of the pad connected.
fn place(state: &State) -> (String, &'static Model) {
    let detected = state.device.as_ref().map_or(&MODELS[0], Device::model);
    let key = match (&state.settings.simulate, &state.device) {
        (Some(id), _) => format!("model:{id}"),
        (None, Some(device)) => device.key(),
        (None, None) => "none".into(),
    };
    (key, detected)
}

fn refresh(state: &State) {
    if let Ok(mut current) = current().write() {
        *current = Arc::new(resolve(state));
    }
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

fn file() -> Option<std::path::PathBuf> {
    crate::controller::settings_dir().map(|d| d.join("pads.json"))
}

/// Reads the settings. `--pad=ps5` shows another pad this time only.
pub fn init(preview: Option<&str>) {
    let Ok(mut state) = state().lock() else {
        return;
    };
    let saved = file().and_then(|p| std::fs::read_to_string(p).ok());
    let saved = saved.and_then(|text| serde_json::from_str(&text).ok());
    state.settings = saved.unwrap_or_default();
    if let Some(id) = preview.filter(|id| model(id).is_some()) {
        state.settings = Settings {
            simulate: Some(id.into()),
            ..Settings::default()
        };
        state.preview = true;
    }
    refresh(&state);
}

/// The pad in use changed.
pub fn connected(device: Device) {
    let Ok(mut state) = state().lock() else {
        return;
    };
    if state.device.as_ref() != Some(&device) {
        state.device = Some(device);
        refresh(&state);
    }
}

/// The model of the pad connected, whatever is simulated or chosen.
pub fn detected() -> &'static Model {
    state().lock().map_or(&MODELS[0], |s| place(&s).1)
}

pub fn simulated() -> Option<String> {
    state()
        .lock()
        .ok()
        .and_then(|s| s.settings.simulate.clone())
}

pub fn simulate(id: Option<&str>) {
    let Ok(mut state) = state().lock() else {
        return;
    };
    state.settings.simulate = id.map(Into::into);
    save(&state);
    refresh(&state);
}

/// The settings of the pad in use.
pub fn prefs() -> Prefs {
    let Ok(state) = state().lock() else {
        return Prefs::default();
    };
    let key = place(&state).0;
    state.settings.pads.get(&key).cloned().unwrap_or_default()
}

pub fn set_prefs(prefs: Prefs) {
    let Ok(mut state) = state().lock() else {
        return;
    };
    let key = place(&state).0;
    let prefs = prefs.tidy();
    if prefs == Prefs::default() {
        state.settings.pads.remove(&key);
    } else {
        state.settings.pads.insert(key, prefs);
    }
    save(&state);
    refresh(&state);
}

fn save(state: &State) {
    let Some(path) = file().filter(|_| !state.preview) else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(&state.settings) {
        let _ = std::fs::write(path, text);
    }
}

/// The longest side of a button's picture, and the largest file taken.
const IMAGE: u32 = 96;
const FILE: u64 = 20 * 1024 * 1024;

/// The picture in a file, small and ready to be kept with the button.
pub fn image_from(path: &std::path::Path) -> Option<String> {
    if std::fs::metadata(path).ok()?.len() > FILE {
        return None;
    }
    let reader = image::ImageReader::open(path).ok()?;
    let picture = reader.with_guessed_format().ok()?.decode().ok()?;
    let mut png = std::io::Cursor::new(Vec::new());
    let small = picture.thumbnail(IMAGE, IMAGE);
    small.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(to_base64(png.get_ref()))
}

/// The settings in a file someone exported.
pub fn read_prefs(path: &std::path::Path) -> Option<Prefs> {
    if std::fs::metadata(path).ok()?.len() > FILE {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    // Any other JSON would read as empty settings.
    value.get("buttons")?.as_object()?;
    let prefs: Prefs = serde_json::from_value(value).ok()?;
    Some(prefs.tidy())
}

fn to_base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let at = |i: usize| u32::from(three.get(i).copied().unwrap_or(0));
        let bits = at(0) << 16 | at(1) << 8 | at(2);
        for i in 0..4 {
            let letter = ABC[(bits >> (18 - 6 * i)) as usize & 63];
            out.push(if i <= three.len() {
                char::from(letter)
            } else {
                '='
            });
        }
    }
    out
}

#[cfg(test)]
pub fn face(id: &str) -> Face {
    let model = model(id).unwrap_or_else(|| panic!("no model {id}"));
    Face::new(model, None, &Prefs::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The entries of these pads in SDL's database for macOS, which is what reads them.
    const KNOWN: &str = include_str!("../assets/pads/macos.txt");

    /// The vendor, the product and the controls of an entry, and how many sticks.
    fn entry(line: &str) -> ((u16, u16), HashSet<Control>, u8) {
        let mut parts = line.split(',');
        let guid = parts.next().unwrap_or_default();
        let word = |at: usize| {
            let byte = |at: usize| u16::from_str_radix(&guid[at..at + 2], 16).unwrap_or(0);
            byte(at) | byte(at + 2) << 8
        };
        let names: HashSet<&str> = parts
            .skip(1)
            .filter_map(|p| p.split(':').next())
            .map(|n| n.trim_start_matches(['+', '-']))
            .collect();
        let of = [
            ("a", Control::A),
            ("b", Control::B),
            ("x", Control::X),
            ("y", Control::Y),
            ("leftshoulder", Control::Lb),
            ("rightshoulder", Control::Rb),
            ("lefttrigger", Control::Lt),
            ("righttrigger", Control::Rt),
            ("leftstick", Control::L3),
            ("rightstick", Control::R3),
            ("back", Control::View),
            ("start", Control::Menu),
            ("guide", Control::Home),
            ("dpup", Control::Up),
            ("dpdown", Control::Down),
            ("dpleft", Control::Left),
            ("dpright", Control::Right),
        ];
        let has = of.into_iter().filter(|(n, _)| names.contains(n));
        let sticks = ["leftx", "rightx"]
            .into_iter()
            .filter(|n| names.contains(n));
        let sticks = u8::try_from(sticks.count()).unwrap_or(0);
        ((word(8), word(16)), has.map(|(_, c)| c).collect(), sticks)
    }

    #[test]
    fn every_known_pad_has_the_buttons_its_driver_reads() {
        let entries: Vec<_> = KNOWN.lines().filter(|l| !l.is_empty()).map(entry).collect();
        for model in MODELS.iter().skip(1) {
            let of = entries.iter().find(|(ids, ..)| model.ids.contains(ids));
            let Some((ids, has, sticks)) = of else {
                panic!("{} is not in the list", model.id);
            };
            let device = Device {
                ids: Some(*ids),
                ..Device::default()
            };
            assert_eq!(device.model().id, model.id);
            let face = face(model.id);
            let ours: HashSet<Control> = face.controls().into_iter().collect();
            assert_eq!(&ours, has, "{}", model.id);
            assert_eq!(face.sticks(), *sticks, "{}", model.id);
        }
        assert!(MODELS.len() > 10);
    }

    #[test]
    fn everything_can_be_done_from_every_pad() {
        for model in &MODELS {
            let face = face(model.id);
            let lost = face.unreachable();
            // Only a right click, which has no better place.
            let spared: &[Control] = if model.id == "nes" {
                &[Control::L3]
            } else {
                &[]
            };
            assert_eq!(lost, spared, "{}", model.id);
            // Nothing asks for a button that is not there, nor twice for the same.
            let mut asked = HashSet::new();
            for control in Control::ALL {
                // Only LT is held, so its button can also be another one, tapped.
                let held = control == Control::Lt || control == Control::Home;
                if held || lost.contains(&control) {
                    continue;
                }
                let arrows = !face.has_arrows() && ARROWS.contains(&control);
                let parts = face.parts(control);
                for part in &parts {
                    let stick = ARROWS.contains(part) && face.sticks() > 0;
                    assert!(face.has(*part) || stick, "{}: {control:?}", model.id);
                }
                assert!(arrows || asked.insert(parts), "{}: {control:?}", model.id);
            }
        }
    }

    #[test]
    fn the_pad_of_always_stays_as_it_was() {
        let face = plain();
        assert_eq!((face.layer, face.shift), (None, None));
        assert_eq!(face.controls().len(), 17);
        for (token, text) in [
            ("A", "A"),
            ("AA", "AA"),
            ("LT A", "LT A"),
            ("LB LB", "LB LB"),
        ] {
            assert_eq!(spell(token), text);
        }
        assert_eq!(
            face.fill("{LT} + {Y} copiar {count}"),
            "LT + Y copiar {count}"
        );
        // The one that has to be woken says it is Xbox's.
        let device = Device {
            name: "Xbox 360 Controller".into(),
            ids: Some((0x045e, 0x028e)),
            lacks: Some([Control::Home].into()),
        };
        assert_eq!(device.model().id, "xbox");
        let read = Face::new(device.model(), Some(&device), &Prefs::default());
        assert_eq!(read.controls().len(), 17);
    }

    #[test]
    fn texts_name_the_buttons_of_the_pad() {
        let copy = "{LT} + {Y} copy";
        assert_eq!(face("ps5").fill(copy), "L2 + △ copy");
        assert_eq!(face("switch-pro").fill(copy), "ZL + X copy");
        assert_eq!(face("nes").fill(copy), "SELECT + START + B copy");
        assert_eq!(face("gamecube").fill("{VIEW}"), "START + ↓");
    }

    #[test]
    fn on_nintendo_the_place_or_the_letter() {
        let by_place = face("switch-pro");
        assert_eq!(by_place.spell(Control::A), "B");
        let prefs = Prefs {
            by_letter: true,
            ..Prefs::default()
        };
        let switch = model("switch-pro").unwrap_or(&MODELS[0]);
        let by_letter = Face::new(switch, None, &prefs);
        assert_eq!(by_letter.spell(Control::A), "A");
        assert_eq!(by_letter.cross(Control::B), Control::A);
        // Elsewhere there is nothing to cross.
        assert!(!Face::new(&MODELS[0], None, &prefs).by_letter);
    }

    #[test]
    fn a_button_takes_the_name_the_user_gives_it() {
        let own = |name: &str| Own {
            name: name.into(),
            ..Own::default()
        };
        let prefs = Prefs {
            buttons: [(Control::A, own("Fuego")), (Control::B, own(" "))].into(),
            ..Prefs::default()
        };
        let face = Face::new(&MODELS[0], None, &prefs);
        assert_eq!(face.spell(Control::A), "Fuego");
        assert_eq!(face.spell(Control::B), "B");
    }

    #[test]
    fn what_is_exported_can_be_imported() {
        let icon = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/icon/icon-256.png");
        let image = image_from(std::path::Path::new(icon));
        assert!(image.is_some());
        let own = Own {
            name: "Go".into(),
            color: Some([1, 2, 3]),
            image,
        };
        let prefs = Prefs {
            model: Some("ps4".into()),
            by_letter: false,
            buttons: [(Control::Lt, own)].into(),
        };
        let file = std::env::temp_dir().join(format!("padlab-pad-{}.json", std::process::id()));
        let text = serde_json::to_string(&prefs).unwrap_or_default();
        assert!(std::fs::write(&file, text).is_ok());
        assert_eq!(read_prefs(&file), Some(prefs));
        assert!(std::fs::write(&file, "{\"other\": 1}").is_ok());
        assert_eq!(read_prefs(&file), None);
        let _ = std::fs::remove_file(&file);
        assert_eq!(to_base64(b"hi"), "aGk=");
        assert_eq!(to_base64(b"hi!"), "aGkh");
    }
}
