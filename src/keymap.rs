//! The button map: profiles of bindings (button → action), editable in the app and saved as JSON
//! in `profiles.json` next to the other settings. Keys are stored by name ("a", "return", "f5") so
//! the file is readable and portable; they are turned into key presses when a button fires.

use serde::{Deserialize, Serialize};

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
}

/// The kinds of action, in the order the editor offers them.
pub const KINDS: [(&str, &str); 12] = [
    ("key", "Tecla o atajo"),
    ("seq", "Secuencia de teclas"),
    ("text", "Escribir un texto"),
    ("click_left", "Clic"),
    ("click_right", "Clic derecho"),
    ("click_middle", "Clic central"),
    ("app_switch", "Cambiar de app (Cmd+Tab)"),
    ("window_cycle", "Cambiar de ventana (Cmd+`)"),
    ("jump", "Modo salto"),
    ("voice_toggle", "Voz de Claude (mantener Espacio)"),
    ("dictation", "Dictado de macOS"),
    ("voice_control", "Control por voz de macOS"),
];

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
            Act::VoiceToggle => "voice_toggle",
            Act::Dictation => "dictation",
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
            "voice_toggle" => Act::VoiceToggle,
            "dictation" => Act::Dictation,
            "voice_control" => Act::VoiceControl,
            _ => Act::Key {
                key: "return".into(),
                mods: Vec::new(),
            },
        }
    }

    /// A short human description («Cmd+Shift+]», «Esc Esc», «Escribe "/compact"»).
    pub fn describe(&self) -> String {
        match self {
            Act::Key { key, mods } => chord_label(key, mods),
            Act::Seq { keys } if keys.is_empty() => "Secuencia vacía".into(),
            Act::Seq { keys } => keys
                .iter()
                .map(|k| key_label(k))
                .collect::<Vec<_>>()
                .join(" "),
            Act::Text { text, enter } => {
                let enter = if *enter { " + Enter" } else { "" };
                format!("Escribe «{text}»{enter}")
            }
            other => KINDS
                .iter()
                .find(|(id, _)| *id == other.kind())
                .map_or_else(String::new, |(_, label)| (*label).to_string()),
        }
    }
}

pub fn chord_label(key: &str, mods: &[Mod]) -> String {
    let mut parts: Vec<String> = Mod::ALL
        .iter()
        .filter(|m| mods.contains(m))
        .map(|m| m.symbol().to_string())
        .collect();
    parts.push(key_label(key));
    parts.join("+")
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Binding {
    pub control: Control,
    pub label: String,
    pub act: Act,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub base: Vec<Binding>,
    /// Bindings while LT is held; a button missing here falls back to its base binding.
    #[serde(default)]
    pub layer: Vec<Binding>,
}

impl Profile {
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

fn bind(control: Control, label: &str, act: Act) -> Binding {
    Binding {
        control,
        label: label.into(),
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
        bind(Control::Up, "Flecha arriba", key("up", &[])),
        bind(Control::Down, "Flecha abajo", key("down", &[])),
        bind(Control::Left, "Flecha izquierda", key("left", &[])),
        bind(Control::Right, "Flecha derecha", key("right", &[])),
    ]
}

/// The profiles PadLab ships with (and that «Restablecer» brings back).
pub fn default_profiles() -> Vec<Profile> {
    let mut claude = vec![
        bind(Control::A, "Enter · enviar o aceptar", key("return", &[])),
        bind(
            Control::B,
            "Esc · interrumpir o cancelar",
            key("escape", &[]),
        ),
        bind(Control::X, "Dictado por voz", Act::Dictation),
        bind(
            Control::Y,
            "Voz de Claude: escuchar / parar",
            Act::VoiceToggle,
        ),
    ];
    claude.extend(arrows());
    claude.extend([
        bind(
            Control::Lb,
            "Shift+Tab · mantener: cambiar app, ventana o pestaña",
            key("tab", &[Mod::Shift]),
        ),
        bind(Control::Rb, "Tab · autocompletar", key("tab", &[])),
        bind(
            Control::Menu,
            "/ · comandos",
            Act::Seq {
                keys: vec!["/".into()],
            },
        ),
        bind(
            Control::View,
            "Esc Esc · volver a un mensaje",
            Act::Seq {
                keys: vec!["escape".into(), "escape".into()],
            },
        ),
        bind(
            Control::Rt,
            "Clic (mantén para arrastrar)",
            click(Click::Left),
        ),
        bind(
            Control::R3,
            "Modo salto: la cruceta salta entre botones y enlaces",
            Act::JumpMode,
        ),
        bind(Control::L3, "Clic derecho", click(Click::Right)),
    ]);
    let claude_layer = vec![
        bind(Control::A, "Pegar", key("v", &[Mod::Primary])),
        bind(
            Control::X,
            "Órdenes por voz (Control por voz)",
            Act::VoiceControl,
        ),
        bind(Control::Menu, "Copiar", key("c", &[Mod::Primary])),
        bind(Control::B, "Ctrl+C · cancelar", key("c", &[Mod::Ctrl])),
        bind(
            Control::Y,
            "1 · aprobar (opción 1)",
            Act::Seq {
                keys: vec!["1".into()],
            },
        ),
        bind(Control::Up, "Página arriba", key("page_up", &[])),
        bind(Control::Down, "Página abajo", key("page_down", &[])),
        bind(
            Control::Left,
            "Pestaña anterior (Cmd+Shift+[)",
            key("[", &[Mod::Primary, Mod::Shift]),
        ),
        bind(
            Control::Right,
            "Pestaña siguiente (Cmd+Shift+])",
            key("]", &[Mod::Primary, Mod::Shift]),
        ),
        bind(Control::Rb, "Cambiar de app", Act::AppSwitch),
        bind(Control::Lb, "Cambiar de ventana", Act::WindowCycle),
    ];
    let mut mouse = vec![
        bind(Control::A, "Clic", click(Click::Left)),
        bind(Control::B, "Clic derecho", click(Click::Right)),
        bind(
            Control::Rt,
            "Clic (mantén para arrastrar)",
            click(Click::Left),
        ),
        bind(Control::Y, "Enter", key("return", &[])),
        bind(Control::X, "Esc", key("escape", &[])),
    ];
    mouse.extend(arrows());
    mouse.extend([
        bind(Control::Rb, "Cambiar de app", Act::AppSwitch),
        bind(
            Control::R3,
            "Modo salto: la cruceta salta entre botones y enlaces",
            Act::JumpMode,
        ),
    ]);
    vec![
        Profile {
            name: "Claude Code + Orca".into(),
            description: "Teclas de Claude Code en la terminal; mouse y atajos del sistema para moverte por Orca.".into(),
            base: claude,
            layer: claude_layer,
        },
        Profile {
            name: "Solo mouse".into(),
            description: "El control como mouse: stick derecho para mover, A clic, B clic derecho, stick izquierdo para scroll.".into(),
            base: mouse,
            layer: Vec::new(),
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
    version: u32,
    profiles: Vec<Profile>,
}

/// The saved profiles, or the defaults when there is no file (or it does not parse).
pub fn load() -> Vec<Profile> {
    path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|text| parse(&text))
        .unwrap_or_else(default_profiles)
}

pub fn parse(text: &str) -> Option<Vec<Profile>> {
    let saved: Saved = serde_json::from_str(text).ok()?;
    (!saved.profiles.is_empty()).then_some(saved.profiles)
}

pub fn to_json(profiles: &[Profile]) -> String {
    let saved = Saved {
        version: 1,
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

/// Every key the map knows: stored name, label shown, macOS virtual key code.
pub const KEYS: &[(&str, &str, u16)] = &[
    ("return", "Enter", 36),
    ("escape", "Esc", 53),
    ("space", "Espacio", 49),
    ("tab", "Tab", 48),
    ("backspace", "Borrar", 51),
    ("delete", "Supr", 117),
    ("up", "↑", 126),
    ("down", "↓", 125),
    ("left", "←", 123),
    ("right", "→", 124),
    ("page_up", "Re Pág", 116),
    ("page_down", "Av Pág", 121),
    ("home", "Inicio", 115),
    ("end", "Fin", 119),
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

pub fn key_label(name: &str) -> String {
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
    fn set_replaces_and_remove_drops() {
        let mut profile = default_profiles().remove(1);
        profile.set(false, bind(Control::A, "Escape", key("escape", &[])));
        assert_eq!(
            profile.action(Control::A, false).map(|b| b.label.as_str()),
            Some("Escape")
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
}
