//! The button map: profiles of bindings (button → action), editable in the app and saved as JSON
//! in `profiles.json` next to the other settings. Keys are stored by name ("a", "return", "f5") so
//! the file is readable and portable; they are turned into key presses when a button fires.
//!
//! No translated text is stored: the shipped profiles keep an English id for their names, their
//! descriptions and their bindings' labels (`preset`, `label_id`), and each text is looked up in
//! the current language when drawn. A text the user typed is stored as typed. Files written by
//! earlier versions, which stored the Spanish defaults, are recognised on load (see [`parse`]).

use serde::{Deserialize, Serialize};

use crate::i18n::{Lang, text_in};
use crate::input::Control;

/// Modifiers by role. Primary is ⌘ on macOS and Ctrl elsewhere.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mod {
    Primary,
    Shift,
    Ctrl,
    Alt,
}

impl Mod {
    pub const ALL: [Mod; 4] = [Mod::Primary, Mod::Ctrl, Mod::Alt, Mod::Shift];

    /// Shown as words: the menu-bar symbols for Control, Option and Shift are missing from the
    /// app's font.
    pub fn symbol(self) -> &'static str {
        match self {
            Mod::Primary if cfg!(target_os = "macos") => "Cmd",
            Mod::Primary | Mod::Ctrl => "Ctrl",
            Mod::Shift => "Shift",
            Mod::Alt if cfg!(target_os = "macos") => "Opt",
            Mod::Alt => "Alt",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Click {
    Left,
    Right,
    Middle,
}

/// What a button does.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Act {
    /// One key, with modifiers held around it (a shortcut).
    Key {
        key: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        mods: Vec<Mod>,
    },
    /// Keys pressed one after the other.
    Seq { keys: Vec<String> },
    /// Types a text, optionally pressing Enter after it.
    Text {
        text: String,
        #[serde(default)]
        enter: bool,
    },
    /// A mouse button; held while the pad button is held (so it can drag).
    Click { button: Click },
    /// macOS Dictation through its custom shortcut (⌃⌥D).
    Dictation,
    /// Say what the Mac has to do, and it does it.
    Order,
    /// macOS Voice Control on or off (⌥⌘F5).
    VoiceControl,
    /// Claude Code voice: one press starts holding Space, the next lets go.
    VoiceToggle,
    /// ⌘Tab (Alt+Tab elsewhere).
    AppSwitch,
    /// ⌘` (the next window of the same app).
    WindowCycle,
    /// Jump mode on or off: the d-pad jumps between clickable elements, A clicks.
    JumpMode,
    /// Choose a part of the screen and copy it as a picture.
    Screenshot,
}

/// The kinds of action, in the order the editor offers them: `(id, catalog key of its name)`.
pub const KINDS: [(&str, &str); 14] = [
    ("key", "keymap.kind_key"),
    ("seq", "keymap.kind_seq"),
    ("text", "keymap.kind_text"),
    ("click_left", "keymap.kind_click_left"),
    ("click_right", "keymap.kind_click_right"),
    ("click_middle", "keymap.kind_click_middle"),
    ("app_switch", "keymap.kind_app_switch"),
    ("window_cycle", "keymap.kind_window_cycle"),
    ("jump", "keymap.kind_jump"),
    ("screenshot", "keymap.kind_screenshot"),
    ("voice_toggle", "keymap.kind_voice_toggle"),
    ("dictation", "keymap.kind_dictation"),
    ("order", "keymap.kind_order"),
    ("voice_control", "keymap.kind_voice_control"),
];

/// The name of a kind of action in `lang` (empty for an unknown kind).
pub fn kind_label_in(lang: Lang, kind: &str) -> &'static str {
    KINDS
        .iter()
        .find(|(id, _)| *id == kind)
        .map_or("", |(_, key)| text_in(lang, key))
}

/// The name of a kind of action in the current language.
pub fn kind_label(kind: &str) -> &'static str {
    kind_label_in(crate::i18n::lang(), kind)
}

impl Act {
    pub fn kind(&self) -> &'static str {
        match self {
            Act::Key { .. } => "key",
            Act::Seq { .. } => "seq",
            Act::Text { .. } => "text",
            Act::Click {
                button: Click::Left,
            } => "click_left",
            Act::Click {
                button: Click::Right,
            } => "click_right",
            Act::Click {
                button: Click::Middle,
            } => "click_middle",
            Act::AppSwitch => "app_switch",
            Act::WindowCycle => "window_cycle",
            Act::JumpMode => "jump",
            Act::Screenshot => "screenshot",
            Act::VoiceToggle => "voice_toggle",
            Act::Dictation => "dictation",
            Act::Order => "order",
            Act::VoiceControl => "voice_control",
        }
    }

    /// A fresh action of a kind (what the editor switches to when the kind changes).
    pub fn of_kind(kind: &str) -> Act {
        match kind {
            "seq" => Act::Seq { keys: Vec::new() },
            "text" => Act::Text {
                text: String::new(),
                enter: false,
            },
            "click_left" => Act::Click {
                button: Click::Left,
            },
            "click_right" => Act::Click {
                button: Click::Right,
            },
            "click_middle" => Act::Click {
                button: Click::Middle,
            },
            "app_switch" => Act::AppSwitch,
            "window_cycle" => Act::WindowCycle,
            "jump" => Act::JumpMode,
            "screenshot" => Act::Screenshot,
            "voice_toggle" => Act::VoiceToggle,
            "dictation" => Act::Dictation,
            "order" => Act::Order,
            "voice_control" => Act::VoiceControl,
            _ => Act::Key {
                key: "return".into(),
                mods: Vec::new(),
            },
        }
    }

    /// A short human description in the current language («Cmd+Shift+]», «Esc Esc»,
    /// «Types "/compact"»).
    pub fn describe(&self) -> String {
        self.describe_in(crate::i18n::lang())
    }

    /// [`Act::describe`] in `lang`.
    pub fn describe_in(&self, lang: Lang) -> String {
        match self {
            Act::Key { key, mods } => chord_label_in(lang, key, mods),
            Act::Seq { keys } if keys.is_empty() => text_in(lang, "keymap.empty_sequence").into(),
            Act::Seq { keys } => keys
                .iter()
                .map(|k| key_label_in(lang, k))
                .collect::<Vec<_>>()
                .join(" "),
            Act::Text { text, enter } => {
                let typed = text_in(lang, "keymap.types_text").replace("{text}", text);
                if *enter {
                    format!("{typed} + Enter")
                } else {
                    typed
                }
            }
            other => kind_label_in(lang, other.kind()).to_string(),
        }
    }
}

fn chord_label_in(lang: Lang, key: &str, mods: &[Mod]) -> String {
    let mut parts: Vec<String> = Mod::ALL
        .iter()
        .filter(|m| mods.contains(m))
        .map(|m| m.symbol().to_string())
        .collect();
    parts.push(key_label_in(lang, key));
    parts.join("+")
}

/// The labels of the shipped bindings: `(id stored in profiles.json, catalog key)`.
const LABELS: [(&str, &str); 28] = [
    ("arrow_up", "keymap.label_arrow_up"),
    ("arrow_down", "keymap.label_arrow_down"),
    ("arrow_left", "keymap.label_arrow_left"),
    ("arrow_right", "keymap.label_arrow_right"),
    ("enter_send", "keymap.label_enter_send"),
    ("esc_interrupt", "keymap.label_esc_interrupt"),
    ("voice_dictation", "keymap.label_voice_dictation"),
    ("voice_order", "keymap.label_voice_order"),
    ("claude_voice", "keymap.label_claude_voice"),
    ("shift_tab_switcher", "keymap.label_shift_tab_switcher"),
    ("tab_complete", "keymap.label_tab_complete"),
    ("slash_commands", "keymap.label_slash_commands"),
    ("esc_esc_rewind", "keymap.label_esc_esc_rewind"),
    ("click_drag", "keymap.label_click_drag"),
    ("jump_mode", "keymap.label_jump_mode"),
    ("paste", "keymap.label_paste"),
    ("voice_control", "keymap.label_voice_control"),
    ("copy", "keymap.label_copy"),
    ("erase_word", "keymap.label_erase_word"),
    ("screenshot", "keymap.label_screenshot"),
    ("ctrl_c_cancel", "keymap.label_ctrl_c_cancel"),
    ("approve_option_1", "keymap.label_approve_option_1"),
    ("page_up", "keymap.label_page_up"),
    ("page_down", "keymap.label_page_down"),
    ("previous_tab", "keymap.label_previous_tab"),
    ("next_tab", "keymap.label_next_tab"),
    ("app_switch", "keymap.label_app_switch"),
    ("window_cycle", "keymap.label_window_cycle"),
];

fn label_key(id: &str) -> Option<&'static str> {
    LABELS.iter().find(|(i, _)| *i == id).map(|(_, key)| *key)
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Binding {
    pub control: Control,
    /// A label the user typed; empty means the default one (from `label_id`, or else the action).
    #[serde(default)]
    pub label: String,
    /// A shipped label, as an id that is translated when drawn (see `LABELS`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_id: Option<String>,
    pub act: Act,
}

impl Binding {
    /// A binding with a label the user typed (shown as is in every language).
    pub fn custom(control: Control, label: &str, act: Act) -> Self {
        Self {
            control,
            label: label.to_string(),
            label_id: None,
            act,
        }
    }

    /// A binding whose label follows its action.
    pub fn plain(control: Control, act: Act) -> Self {
        Self::custom(control, "", act)
    }

    /// The text shown for this binding in `lang`.
    pub fn label_in(&self, lang: Lang) -> String {
        if !self.label.trim().is_empty() {
            return self.label.clone();
        }
        match self.label_id.as_deref().and_then(label_key) {
            Some(key) => text_in(lang, key).to_string(),
            None => self.act.describe_in(lang),
        }
    }

    /// The text shown for this binding in the current language.
    pub fn display_label(&self) -> String {
        self.label_in(crate::i18n::lang())
    }

    /// What usage stats count this binding under, the same in every language: the label the
    /// user typed, the shipped label's id, or else the action described in English.
    pub fn activity_key(&self) -> String {
        if !self.label.trim().is_empty() {
            return self.label.clone();
        }
        self.label_id
            .clone()
            .unwrap_or_else(|| self.act.describe_in(Lang::En))
    }

    /// Turns a label saved by an earlier version (the Spanish default text) into its id.
    fn normalize(&mut self) {
        if self.label.is_empty() {
            return;
        }
        let shipped = LABELS
            .iter()
            .find(|(_, key)| text_in(Lang::Es, key) == self.label);
        if let Some((id, _)) = shipped {
            self.label_id = Some((*id).to_string());
            self.label.clear();
        } else if self.label_id.is_none() && self.label == self.act.describe_in(Lang::Es) {
            self.label.clear();
        }
    }
}

/// The id of the shipped label recorded as `stored`: its id, or its Spanish text from versions
/// that counted usage by the shown label.
pub fn shipped_label_id(stored: &str) -> Option<&'static str> {
    LABELS
        .iter()
        .find(|(id, key)| *id == stored || text_in(Lang::Es, key) == stored)
        .map(|(id, _)| *id)
}

/// The shipped label recorded as `stored`, in the current language.
pub fn shipped_label(stored: &str) -> Option<&'static str> {
    let id = shipped_label_id(stored)?;
    label_key(id).map(crate::i18n::text)
}

/// The profiles PadLab ships with: `(id, catalog key of the name, of the description)`.
const PRESETS: [(&str, &str, &str); 2] = [
    (
        // Its id in the saved settings, from when it was also for another app.
        "claude_orca",
        "keymap.profile_claude",
        "keymap.profile_claude_description",
    ),
    (
        "mouse_only",
        "keymap.profile_mouse_only",
        "keymap.profile_mouse_only_description",
    ),
];

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Profile {
    /// A name the user typed; empty means the preset's name.
    #[serde(default)]
    pub name: String,
    /// A description of the user's own; empty means the preset's description.
    #[serde(default)]
    pub description: String,
    /// The shipped profile this one is (or was copied from), by id (see `PRESETS`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    #[serde(default)]
    pub base: Vec<Binding>,
    /// Bindings while LT is held; a button missing here falls back to its base binding.
    #[serde(default)]
    pub layer: Vec<Binding>,
}

impl Profile {
    fn preset_keys(&self) -> Option<(&'static str, &'static str)> {
        let id = self.preset.as_deref()?;
        PRESETS
            .iter()
            .find(|(i, _, _)| *i == id)
            .map(|(_, name, description)| (*name, *description))
    }

    /// The name shown in `lang`.
    pub fn name_in(&self, lang: Lang) -> String {
        match self.preset_keys() {
            Some((key, _)) if self.name.trim().is_empty() => text_in(lang, key).to_string(),
            _ => self.name.clone(),
        }
    }

    /// The shipped name of this profile's preset in the current language, if it has one.
    pub fn default_name(&self) -> Option<String> {
        self.preset_keys()
            .map(|(key, _)| crate::i18n::text(key).to_string())
    }

    /// The name shown in the current language.
    pub fn display_name(&self) -> String {
        self.name_in(crate::i18n::lang())
    }

    /// The description shown in `lang`.
    pub fn description_in(&self, lang: Lang) -> String {
        match self.preset_keys() {
            Some((_, key)) if self.description.trim().is_empty() => text_in(lang, key).to_string(),
            _ => self.description.clone(),
        }
    }

    /// The description shown in the current language.
    pub fn display_description(&self) -> String {
        self.description_in(crate::i18n::lang())
    }

    /// Still the shipped profile under its own name, so it can be reset to factory values.
    pub fn is_preset(&self) -> bool {
        self.preset_keys().is_some() && self.name.trim().is_empty()
    }

    /// Recognises the Spanish default texts an earlier version saved and stores ids instead.
    fn normalize(&mut self) {
        for (id, name_key, description_key) in PRESETS {
            let mine = self.preset.as_deref().is_none_or(|p| p == id);
            if mine && !self.name.is_empty() && self.name == text_in(Lang::Es, name_key) {
                self.preset = Some(id.to_string());
                self.name.clear();
            }
            let mine = self.preset.as_deref().is_none_or(|p| p == id);
            if mine
                && !self.description.is_empty()
                && self.description == text_in(Lang::Es, description_key)
            {
                self.preset = Some(id.to_string());
                self.description.clear();
            }
        }
        for binding in self.base.iter_mut().chain(self.layer.iter_mut()) {
            binding.normalize();
        }
    }

    /// Version 1 had copy on LT+Menu and nothing to erase. Shipped profiles whose LT buttons
    /// were not changed get the new ones.
    fn gather_editing(&mut self) {
        if !self.is_preset() {
            return;
        }
        let has = |control, act: Act| {
            let mut layer = self.layer.iter();
            layer.any(|b| b.control == control && b.act == act)
        };
        let untouched = has(Control::X, Act::VoiceControl)
            && has(Control::Y, option_1())
            && has(Control::Menu, key("c", &[Mod::Primary]))
            && has(Control::A, key("v", &[Mod::Primary]))
            && !self.layer.iter().any(|b| b.control == Control::View);
        if !untouched && !self.layer.is_empty() {
            return;
        }
        if untouched {
            self.layer.retain(|b| {
                !matches!(
                    b.control,
                    Control::A | Control::X | Control::Y | Control::Menu
                )
            });
            self.layer.extend([
                bind(Control::Menu, "approve_option_1", option_1()),
                bind(Control::View, "voice_control", Act::VoiceControl),
            ]);
        }
        self.layer.splice(0..0, editing());
    }

    /// Version 2 had no screenshots. LT + RT was the same as RT alone.
    fn add_screenshot(&mut self) {
        if self.is_preset() && !self.layer.iter().any(|b| b.control == Control::Rt) {
            self.layer
                .push(bind(Control::Rt, "screenshot", Act::Screenshot));
        }
    }

    /// Up to version 3, X dictated in any app and Y held Space for Claude's terminal. Shipped
    /// profiles that kept both talk with Y everywhere, as the panel does.
    fn join_voices(&mut self) {
        let talks = |control, act: Act| {
            let mut base = self.base.iter();
            base.any(|b| b.control == control && b.act == act)
        };
        if self.is_preset()
            && talks(Control::X, Act::Dictation)
            && talks(Control::Y, Act::VoiceToggle)
        {
            self.base.retain(|b| b.control != Control::X);
            self.set(false, bind(Control::Y, "voice_dictation", Act::Dictation));
        }
    }

    /// Up to version 4, X did nothing by itself.
    fn add_orders(&mut self) {
        let talks = self.preset.as_deref() == Some("claude_orca");
        if talks && self.is_preset() && self.action(Control::X, false).is_none() {
            self.base.push(bind(Control::X, "voice_order", Act::Order));
        }
    }

    pub fn action(&self, control: Control, layer: bool) -> Option<&Binding> {
        let in_layer = if layer {
            self.layer.iter().find(|b| b.control == control)
        } else {
            None
        };
        in_layer.or_else(|| self.base.iter().find(|b| b.control == control))
    }

    pub fn list_mut(&mut self, layer: bool) -> &mut Vec<Binding> {
        if layer {
            &mut self.layer
        } else {
            &mut self.base
        }
    }

    /// Puts a binding in a layer, replacing the one the control had there.
    pub fn set(&mut self, layer: bool, binding: Binding) {
        let list = self.list_mut(layer);
        match list.iter_mut().find(|b| b.control == binding.control) {
            Some(slot) => *slot = binding,
            None => list.push(binding),
        }
    }

    pub fn remove(&mut self, layer: bool, control: Control) {
        self.list_mut(layer).retain(|b| b.control != control);
    }
}

/// Controls the map cannot take: LT is the layer key. (LB keeps its tap binding; holding it
/// opens the switcher.)
pub const RESERVED: [Control; 1] = [Control::Lt];

/// A shipped binding with a translated label (`id` from `LABELS`).
fn bind(control: Control, id: &str, act: Act) -> Binding {
    debug_assert!(label_key(id).is_some(), "unknown label id {id}");
    Binding {
        control,
        label: String::new(),
        label_id: Some(id.to_string()),
        act,
    }
}

fn key(name: &str, mods: &[Mod]) -> Act {
    Act::Key {
        key: name.into(),
        mods: mods.to_vec(),
    }
}

fn click(button: Click) -> Act {
    Act::Click { button }
}

fn arrows() -> Vec<Binding> {
    vec![
        bind(Control::Up, "arrow_up", key("up", &[])),
        bind(Control::Down, "arrow_down", key("down", &[])),
        bind(Control::Left, "arrow_left", key("left", &[])),
        bind(Control::Right, "arrow_right", key("right", &[])),
    ]
}

/// Copy, paste, erase and take a screenshot, on LT.
fn editing() -> Vec<Binding> {
    // By words, which terminals understand too. In other systems that is Ctrl+Backspace.
    let word = if cfg!(target_os = "macos") {
        Mod::Alt
    } else {
        Mod::Ctrl
    };
    vec![
        bind(Control::A, "paste", key("v", &[Mod::Primary])),
        bind(Control::Y, "copy", key("c", &[Mod::Primary])),
        bind(Control::X, "erase_word", key("backspace", &[word])),
        bind(Control::Rt, "screenshot", Act::Screenshot),
    ]
}

fn option_1() -> Act {
    Act::Seq {
        keys: vec!["1".into()],
    }
}

/// The profiles PadLab ships with (and that «Reset» brings back).
pub fn default_profiles() -> Vec<Profile> {
    let mut claude = vec![
        bind(Control::A, "enter_send", key("return", &[])),
        bind(Control::B, "esc_interrupt", key("escape", &[])),
        bind(Control::Y, "voice_dictation", Act::Dictation),
        bind(Control::X, "voice_order", Act::Order),
    ];
    claude.extend(arrows());
    claude.extend([
        bind(Control::Lb, "shift_tab_switcher", key("tab", &[Mod::Shift])),
        bind(Control::Rb, "tab_complete", key("tab", &[])),
        bind(
            Control::Menu,
            "slash_commands",
            Act::Seq {
                keys: vec!["/".into()],
            },
        ),
        bind(
            Control::View,
            "esc_esc_rewind",
            Act::Seq {
                keys: vec!["escape".into(), "escape".into()],
            },
        ),
        bind(Control::Rt, "click_drag", click(Click::Left)),
        bind(Control::R3, "jump_mode", Act::JumpMode),
        Binding::plain(Control::L3, click(Click::Right)),
    ]);
    let mut claude_layer = editing();
    claude_layer.extend([
        bind(Control::B, "ctrl_c_cancel", key("c", &[Mod::Ctrl])),
        bind(Control::Menu, "approve_option_1", option_1()),
        bind(Control::View, "voice_control", Act::VoiceControl),
        bind(Control::Up, "page_up", key("page_up", &[])),
        bind(Control::Down, "page_down", key("page_down", &[])),
        bind(
            Control::Left,
            "previous_tab",
            key("[", &[Mod::Primary, Mod::Shift]),
        ),
        bind(
            Control::Right,
            "next_tab",
            key("]", &[Mod::Primary, Mod::Shift]),
        ),
        bind(Control::Rb, "app_switch", Act::AppSwitch),
        bind(Control::Lb, "window_cycle", Act::WindowCycle),
    ]);
    let mut mouse = vec![
        Binding::plain(Control::A, click(Click::Left)),
        Binding::plain(Control::B, click(Click::Right)),
        bind(Control::Rt, "click_drag", click(Click::Left)),
        Binding::plain(Control::Y, key("return", &[])),
        Binding::plain(Control::X, key("escape", &[])),
    ];
    mouse.extend(arrows());
    mouse.extend([
        bind(Control::Rb, "app_switch", Act::AppSwitch),
        bind(Control::R3, "jump_mode", Act::JumpMode),
    ]);
    vec![
        Profile {
            name: String::new(),
            description: String::new(),
            preset: Some("claude_orca".into()),
            base: claude,
            layer: claude_layer,
        },
        Profile {
            name: String::new(),
            description: String::new(),
            preset: Some("mouse_only".into()),
            base: mouse,
            layer: editing(),
        },
    ]
}

fn path() -> Option<std::path::PathBuf> {
    crate::controller::settings_dir().map(|d| d.join("profiles.json"))
}

/// Where the map is saved (to open it in an editor).
pub fn file() -> Option<std::path::PathBuf> {
    path()
}

#[derive(Serialize, Deserialize)]
struct Saved {
    /// 2 since copy, paste and erase are together on LT.
    version: u32,
    profiles: Vec<Profile>,
}

/// The saved profiles, or the defaults when there is no file (or it does not parse).
pub fn load() -> Vec<Profile> {
    let text = path().and_then(|p| std::fs::read_to_string(p).ok());
    let Some((saved, version)) = text.as_deref().and_then(read) else {
        return default_profiles();
    };
    if version < VERSION {
        save(&saved);
    }
    saved
}

/// Reads `profiles.json`. Files from earlier versions stored the Spanish default names, labels
/// and descriptions as text; those are recognised and turned into ids, so they are translated.
pub fn parse(text: &str) -> Option<Vec<Profile>> {
    read(text).map(|(profiles, _)| profiles)
}

const VERSION: u32 = 5;

/// The profiles in a file, and the version that wrote it.
fn read(text: &str) -> Option<(Vec<Profile>, u32)> {
    let mut saved: Saved = serde_json::from_str(text).ok()?;
    for profile in &mut saved.profiles {
        profile.normalize();
        if saved.version < 2 {
            profile.gather_editing();
        }
        if saved.version < 3 {
            profile.add_screenshot();
        }
        if saved.version < 4 {
            profile.join_voices();
        }
        if saved.version < 5 {
            profile.add_orders();
        }
    }
    (!saved.profiles.is_empty()).then_some((saved.profiles, saved.version))
}

pub fn to_json(profiles: &[Profile]) -> String {
    let saved = Saved {
        version: VERSION,
        profiles: profiles.to_vec(),
    };
    serde_json::to_string_pretty(&saved).unwrap_or_default()
}

pub fn save(profiles: &[Profile]) {
    let Some(path) = path() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, to_json(profiles));
}

/// Every key the map knows: stored name, label shown, macOS virtual key code. Keys whose name
/// is a word in the interface (Space, Home…) are translated in [`key_label`]; the label here is
/// the English fallback.
pub const KEYS: &[(&str, &str, u16)] = &[
    ("return", "Enter", 36),
    ("escape", "Esc", 53),
    ("space", "Space", 49),
    ("tab", "Tab", 48),
    ("backspace", "Backspace", 51),
    ("delete", "Delete", 117),
    ("up", "↑", 126),
    ("down", "↓", 125),
    ("left", "←", 123),
    ("right", "→", 124),
    ("page_up", "Page Up", 116),
    ("page_down", "Page Down", 121),
    ("home", "Home", 115),
    ("end", "End", 119),
    ("a", "A", 0),
    ("b", "B", 11),
    ("c", "C", 8),
    ("d", "D", 2),
    ("e", "E", 14),
    ("f", "F", 3),
    ("g", "G", 5),
    ("h", "H", 4),
    ("i", "I", 34),
    ("j", "J", 38),
    ("k", "K", 40),
    ("l", "L", 37),
    ("m", "M", 46),
    ("n", "N", 45),
    ("o", "O", 31),
    ("p", "P", 35),
    ("q", "Q", 12),
    ("r", "R", 15),
    ("s", "S", 1),
    ("t", "T", 17),
    ("u", "U", 32),
    ("v", "V", 9),
    ("w", "W", 13),
    ("x", "X", 7),
    ("y", "Y", 16),
    ("z", "Z", 6),
    ("0", "0", 29),
    ("1", "1", 18),
    ("2", "2", 19),
    ("3", "3", 20),
    ("4", "4", 21),
    ("5", "5", 23),
    ("6", "6", 22),
    ("7", "7", 26),
    ("8", "8", 28),
    ("9", "9", 25),
    ("-", "-", 27),
    ("=", "=", 24),
    ("[", "[", 33),
    ("]", "]", 30),
    ("\\", "\\", 42),
    (";", ";", 41),
    ("'", "'", 39),
    (",", ",", 43),
    (".", ".", 47),
    ("/", "/", 44),
    ("`", "`", 50),
    ("f1", "F1", 122),
    ("f2", "F2", 120),
    ("f3", "F3", 99),
    ("f4", "F4", 118),
    ("f5", "F5", 96),
    ("f6", "F6", 97),
    ("f7", "F7", 98),
    ("f8", "F8", 100),
    ("f9", "F9", 101),
    ("f10", "F10", 109),
    ("f11", "F11", 103),
    ("f12", "F12", 111),
];

/// How a key is shown in the current language («Enter», «Space», «F5»).
pub fn key_label(name: &str) -> String {
    key_label_in(crate::i18n::lang(), name)
}

/// [`key_label`] in `lang`.
pub fn key_label_in(lang: Lang, name: &str) -> String {
    let translated = match name {
        "space" => Some(text_in(lang, "keymap.key_space")),
        "backspace" => Some(text_in(lang, "keymap.key_backspace")),
        "delete" => Some(text_in(lang, "keymap.key_delete")),
        "page_up" => Some(text_in(lang, "keymap.key_page_up")),
        "page_down" => Some(text_in(lang, "keymap.key_page_down")),
        "home" => Some(text_in(lang, "keymap.key_home")),
        "end" => Some(text_in(lang, "keymap.key_end")),
        _ => None,
    };
    if let Some(label) = translated {
        return label.to_string();
    }
    KEYS.iter()
        .find(|(n, _, _)| *n == name)
        .map_or_else(|| name.to_uppercase(), |(_, label, _)| (*label).to_string())
}

/// The key to press for a stored name. On macOS every key is a raw virtual key code: enigo's
/// character lookup asks the input-source manager, which macOS only allows on the main thread
/// (the controller mode engine runs on its own and crashed with a dispatch queue assertion).
pub fn to_key(name: &str) -> Option<enigo::Key> {
    use enigo::Key;
    let (_, _, code) = KEYS.iter().find(|(n, _, _)| *n == name)?;
    if cfg!(target_os = "macos") {
        return Some(Key::Other(u32::from(*code)));
    }
    Some(match name {
        "return" => Key::Return,
        "escape" => Key::Escape,
        "space" => Key::Space,
        "tab" => Key::Tab,
        "backspace" => Key::Backspace,
        "delete" => Key::Delete,
        "up" => Key::UpArrow,
        "down" => Key::DownArrow,
        "left" => Key::LeftArrow,
        "right" => Key::RightArrow,
        "page_up" => Key::PageUp,
        "page_down" => Key::PageDown,
        "home" => Key::Home,
        "end" => Key::End,
        "f1" => Key::F1,
        "f2" => Key::F2,
        "f3" => Key::F3,
        "f4" => Key::F4,
        "f5" => Key::F5,
        "f6" => Key::F6,
        "f7" => Key::F7,
        "f8" => Key::F8,
        "f9" => Key::F9,
        "f10" => Key::F10,
        "f11" => Key::F11,
        "f12" => Key::F12,
        other => Key::Unicode(other.chars().next()?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn layer_falls_back_to_the_base_binding() {
        let profile = &default_profiles()[0];
        assert_eq!(
            profile.action(Control::A, false).map(|b| &b.act),
            Some(&key("return", &[]))
        );
        assert_eq!(
            profile.action(Control::A, true).map(|b| &b.act),
            Some(&key("v", &[Mod::Primary]))
        );
        assert_eq!(
            profile.action(Control::Lb, true).map(|b| &b.act),
            Some(&Act::WindowCycle)
        );
        assert!(profile.action(Control::Home, false).is_none());
    }

    #[test]
    fn every_default_binding_is_valid() {
        for profile in default_profiles() {
            for list in [&profile.base, &profile.layer] {
                let mut seen = HashSet::new();
                for binding in list {
                    assert!(seen.insert(binding.control), "{:?} twice", binding.control);
                    assert!(!RESERVED.contains(&binding.control));
                    let names: Vec<&String> = match &binding.act {
                        Act::Key { key, .. } => vec![key],
                        Act::Seq { keys } => keys.iter().collect(),
                        _ => Vec::new(),
                    };
                    for name in names {
                        assert!(to_key(name).is_some(), "unknown key {name}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_map_survives_a_round_trip_through_json() {
        let profiles = default_profiles();
        assert_eq!(parse(&to_json(&profiles)), Some(profiles));
        assert!(parse("{}").is_none());
        assert!(parse("not json").is_none());
    }

    #[test]
    fn the_json_is_readable() {
        let json = to_json(&default_profiles());
        assert!(json.contains(r#""control": "lb""#));
        assert!(json.contains(r#""type": "key""#));
        assert!(json.contains(r#""mods": ["#));
    }

    #[test]
    fn old_files_get_copy_paste_and_erase_unless_you_changed_them() {
        let old = |x: &str| {
            format!(
                r#"{{"version": 1, "profiles": [{{"preset": "claude_orca", "layer": [
                {{"control": "a", "act": {{"type": "key", "key": "v", "mods": ["primary"]}}}},
                {{"control": "x", "act": {{"type": "{x}"}}}},
                {{"control": "y", "act": {{"type": "seq", "keys": ["1"]}}}},
                {{"control": "menu", "act": {{"type": "key", "key": "c", "mods": ["primary"]}}}},
                {{"control": "rb", "act": {{"type": "app_switch"}}}}]}},
                {{"preset": "mouse_only"}}]}}"#
            )
        };
        let act = |p: &Profile, c| p.action(c, true).map(|b| b.act.clone());
        let new = parse(&old("voice_control")).unwrap_or_default();
        let shipped = default_profiles();
        for control in [
            Control::A,
            Control::X,
            Control::Y,
            Control::Menu,
            Control::Rb,
            Control::Rt,
        ] {
            assert_eq!(act(&new[0], control), act(&shipped[0], control));
        }
        assert_eq!(act(&new[0], Control::View), Some(Act::VoiceControl));
        assert_eq!(act(&new[1], Control::X), act(&shipped[1], Control::X));
        let mine = parse(&old("dictation")).unwrap_or_default();
        assert_eq!(act(&mine[0], Control::X), Some(Act::Dictation));
        assert_eq!(act(&mine[0], Control::Y), Some(option_1()));
    }

    #[test]
    fn old_files_talk_with_y_unless_you_changed_them() {
        let old = |y: &str| {
            format!(
                r#"{{"version": 3, "profiles": [{{"preset": "claude_orca", "base": [
                {{"control": "x", "act": {{"type": "dictation"}}}},
                {{"control": "y", "act": {{"type": "{y}"}}}}]}}]}}"#
            )
        };
        let act = |p: &Profile, c| p.action(c, false).map(|b| b.act.clone());
        let new = parse(&old("voice_toggle")).unwrap_or_default();
        assert_eq!(act(&new[0], Control::Y), Some(Act::Dictation));
        assert_eq!(act(&new[0], Control::X), Some(Act::Order));
        let shipped = default_profiles();
        assert_eq!(act(&shipped[0], Control::Y), Some(Act::Dictation));
        assert_eq!(act(&shipped[0], Control::X), Some(Act::Order));
        let mine = parse(&old("jump_mode")).unwrap_or_default();
        assert_eq!(act(&mine[0], Control::X), Some(Act::Dictation));
        assert_eq!(act(&mine[0], Control::Y), Some(Act::JumpMode));
    }

    #[test]
    fn set_replaces_and_remove_drops() {
        let mut profile = default_profiles().remove(1);
        profile.set(
            false,
            Binding::custom(Control::A, "Escape", key("escape", &[])),
        );
        assert_eq!(
            profile
                .action(Control::A, false)
                .map(Binding::display_label),
            Some("Escape".to_string())
        );
        assert_eq!(
            profile
                .base
                .iter()
                .filter(|b| b.control == Control::A)
                .count(),
            1
        );
        profile.remove(false, Control::A);
        assert!(profile.action(Control::A, false).is_none());
    }

    #[test]
    fn descriptions_read_like_shortcuts() {
        let shortcut = key("]", &[Mod::Shift, Mod::Primary]);
        if cfg!(target_os = "macos") {
            assert_eq!(shortcut.describe(), "Cmd+Shift+]");
        }
        let seq = Act::Seq {
            keys: vec!["escape".into(), "escape".into()],
        };
        assert_eq!(seq.describe(), "Esc Esc");
        for (kind, _) in KINDS {
            assert_eq!(Act::of_kind(kind).kind(), kind);
        }
    }

    #[test]
    fn every_shipped_text_exists_in_both_languages() {
        let keys = LABELS
            .iter()
            .map(|(_, key)| *key)
            .chain(KINDS.iter().map(|(_, key)| *key))
            .chain(
                PRESETS
                    .iter()
                    .flat_map(|(_, name, description)| [*name, *description]),
            );
        for key in keys {
            for lang in Lang::ALL {
                assert_ne!(text_in(lang, key), key, "{key} missing in {lang:?}");
            }
        }
        for name in [
            "space",
            "backspace",
            "delete",
            "page_up",
            "page_down",
            "home",
            "end",
        ] {
            assert_ne!(key_label_in(Lang::En, name), key_label_in(Lang::Es, name));
        }
    }

    #[test]
    fn shipped_texts_are_ids_translated_when_shown() {
        let profiles = default_profiles();
        let claude = &profiles[0];
        assert_eq!(claude.name_in(Lang::Es), "Claude Code");
        assert_eq!(claude.name_in(Lang::En), "Claude Code");
        assert!(claude.is_preset());
        let mouse = &profiles[1];
        assert_eq!(mouse.name_in(Lang::Es), "Solo mouse");
        assert_eq!(mouse.name_in(Lang::En), "Mouse only");
        let window = claude.action(Control::Lb, true);
        assert_eq!(
            window.map(|b| b.label_in(Lang::Es)).as_deref(),
            Some("Cambiar de ventana")
        );
        assert_eq!(
            window.map(|b| b.label_in(Lang::En)).as_deref(),
            Some("Switch window")
        );
        // No shipped text is written to disk, only ids.
        let json = to_json(&profiles);
        assert!(!json.contains("Cambiar de ventana"), "{json}");
        assert!(json.contains(r#""label_id": "window_cycle""#));
        assert!(json.contains(r#""preset": "mouse_only""#));
    }

    /// A `profiles.json` written before the interface was translated stored the Spanish
    /// defaults as text: it still loads, its defaults show in English, and typed texts stay.
    #[test]
    fn old_files_with_spanish_defaults_load_and_translate() {
        let old = r#"{
          "version": 1,
          "profiles": [
            {
              "name": "Solo mouse",
              "description": "El control como mouse: stick derecho para mover, A clic, B clic derecho, stick izquierdo para scroll.",
              "base": [
                { "control": "a", "label": "Clic", "act": { "type": "click", "button": "left" } },
                { "control": "rt", "label": "Clic (mantén para arrastrar)", "act": { "type": "click", "button": "left" } },
                { "control": "rb", "label": "Cambiar de app", "act": { "type": "app_switch" } },
                { "control": "up", "label": "Flecha arriba", "act": { "type": "key", "key": "up" } },
                { "control": "y", "label": "Escribe «/compact»", "act": { "type": "text", "text": "/compact" } },
                { "control": "x", "label": "Mi atajo", "act": { "type": "key", "key": "escape" } }
              ],
              "layer": []
            },
            {
              "name": "Mi perfil",
              "description": "",
              "base": [
                { "control": "a", "label": "Re Pág", "act": { "type": "key", "key": "page_up" } }
              ]
            }
          ]
        }"#;
        let profiles = parse(old).unwrap_or_default();
        assert_eq!(profiles.len(), 2);
        let mouse = &profiles[0];
        assert_eq!(mouse.name_in(Lang::En), "Mouse only");
        assert_eq!(mouse.name_in(Lang::Es), "Solo mouse");
        assert!(
            mouse.is_preset(),
            "a saved default profile can still be reset"
        );
        assert!(
            mouse
                .description_in(Lang::En)
                .starts_with("The pad as a mouse")
        );
        let label = |control, lang| {
            mouse
                .action(control, false)
                .map(|b| b.label_in(lang))
                .unwrap_or_default()
        };
        assert_eq!(label(Control::A, Lang::En), "Click");
        assert_eq!(label(Control::Rt, Lang::En), "Click (hold to drag)");
        assert_eq!(label(Control::Rt, Lang::Es), "Clic (mantén para arrastrar)");
        assert_eq!(label(Control::Rb, Lang::En), "Switch app");
        assert_eq!(label(Control::Up, Lang::En), "Up arrow");
        assert_eq!(label(Control::Y, Lang::En), "Types «/compact»");
        assert_eq!(label(Control::X, Lang::En), "Mi atajo");
        let mine = &profiles[1];
        assert_eq!(mine.name_in(Lang::En), "Mi perfil");
        assert!(!mine.is_preset());
        assert_eq!(
            mine.action(Control::A, false).map(|b| b.label_in(Lang::En)),
            Some("Page Up".to_string())
        );
        // Saved again, it keeps loading the same way.
        assert_eq!(parse(&to_json(&profiles)), Some(profiles));
    }
}
