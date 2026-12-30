//! Interface texts in Spanish and English.
//!
//! Every text the user reads lives in `locales/<lang>/<module>.json` (one file per source
//! module, keys relative to it) and is looked up with `t!`:
//!
//! ```ignore
//! t!("switcher_view.open")                       // -> &'static str
//! t!("switcher_view.apps_count", count = n)      // -> String, fills `{count}`
//! ```
//!
//! Code, comments, logs and data keys stay in English; only what is shown is translated. The
//! tests check that both languages have the same keys and placeholders, and that every key the
//! code uses exists.

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

/// A language of the interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Es,
    En,
}

impl Lang {
    /// Every language, in the order the selector shows them.
    pub const ALL: [Self; 2] = [Self::Es, Self::En];

    /// The ISO 639-1 code, also the saved value.
    pub const fn code(self) -> &'static str {
        match self {
            Self::Es => "es",
            Self::En => "en",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| {
            code.get(..2)
                .is_some_and(|c| c.eq_ignore_ascii_case(l.code()))
        })
    }

    /// The language's own name («Español», «English»).
    pub fn name(self) -> &'static str {
        lookup(self, "common.language_name").unwrap_or(self.code())
    }

    const fn index(self) -> usize {
        match self {
            Self::Es => 0,
            Self::En => 1,
        }
    }
}

/// Spanish is the default.
static CURRENT: AtomicU8 = AtomicU8::new(0);

thread_local! {
    /// Whoever answers a person does it in their language, which may not be the one of the app.
    static ANSWERS: Cell<Option<Lang>> = const { Cell::new(None) };
}

/// From here on, the texts of this thread are in this language; with none, in that of the app.
pub fn answer_in(lang: Option<Lang>) {
    ANSWERS.set(lang);
}

/// The language of a phrase, by its small words. None when nothing tells it.
pub fn of(text: &str) -> Option<Lang> {
    const ES: &str = "el la los las un una de del que y en con por para es esta este esto está hoy \
        mi mis tu se no lo al me hay más si sí como cómo cuál qué cuánto dónde quién abre abrir \
        cierra cierre pon ponme dale sube baja busca escribe ve quiero pausa siguiente todo todas \
        abierto cerrado listo hecho";
    const EN: &str = "the a an of and in with for is are this that these today my your to it on at \
        there more if yes what which how where who open close play put turn search write go want \
        next all opened closed done from not was";
    let text = text.to_lowercase();
    let has = |list: &str, word: &str| list.split_whitespace().any(|w| w == word);
    let (mut es, mut en) = (0, 0);
    for word in text.split(|c: char| !c.is_alphanumeric()) {
        es += usize::from(has(ES, word));
        en += usize::from(has(EN, word));
    }
    es += 2 * usize::from(text.contains(['¿', '¡', 'ñ', 'á', 'é', 'í', 'ó', 'ú']));
    match es.cmp(&en) {
        std::cmp::Ordering::Greater => Some(Lang::Es),
        std::cmp::Ordering::Less => Some(Lang::En),
        std::cmp::Ordering::Equal => None,
    }
}

/// The language the interface is shown in, or the one this thread answers in.
pub fn lang() -> Lang {
    if let Some(lang) = ANSWERS.get() {
        return lang;
    }
    if CURRENT.load(Ordering::Relaxed) == 1 {
        Lang::En
    } else {
        Lang::Es
    }
}

/// Switches the interface language (it applies from the next frame) and remembers it.
pub fn set_lang(lang: Lang) {
    CURRENT.store(u8::try_from(lang.index()).unwrap_or(0), Ordering::Relaxed);
    save(lang);
}

/// Loads the saved language at start-up.
pub fn init() {
    let saved = file()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|v| v["language"].as_str().and_then(Lang::from_code));
    if let Some(lang) = saved {
        CURRENT.store(u8::try_from(lang.index()).unwrap_or(0), Ordering::Relaxed);
    }
}

fn file() -> Option<std::path::PathBuf> {
    crate::controller::settings_dir().map(|d| d.join("preferences.json"))
}

fn save(lang: Lang) {
    let Some(path) = file() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let value = serde_json::json!({ "language": lang.code() });
    let _ = std::fs::write(path, value.to_string());
}

macro_rules! catalogs {
    ($($module:literal),* $(,)?) => {
        &[$((
            $module,
            include_str!(concat!("../locales/es/", $module, ".json")),
            include_str!(concat!("../locales/en/", $module, ".json")),
        )),*]
    };
}

/// One JSON file per module and language: `(module, es, en)`.
const CATALOGS: &[(&str, &str, &str)] = catalogs!(
    "common",
    "app",
    "tray",
    "main",
    "controller_view",
    "keymap",
    "guided",
    "report",
    "rumble",
    "input",
    "switcher",
    "switcher_view",
    "controller",
    "measure",
    "media",
    "claude_hooks",
    "dictation_mac",
    "activity_view",
    "activity",
    "activity_mac",
    "pad_view",
    "panel_view",
    "panel",
    "agents",
    "history",
    "changes",
    "console",
    "status",
    "page",
    "commands",
    "shot",
    "arrange",
    "conversation",
    "orders",
    "speech",
    "recap",
    "typing",
    "spaces",
    "voice_view",
    "brain",
    "brain_view",
    "tv",
    "tv_view",
);

type Table = HashMap<String, String>;

fn tables() -> &'static [Table; 2] {
    static TABLES: OnceLock<[Table; 2]> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut es = Table::new();
        let mut en = Table::new();
        for (module, es_json, en_json) in CATALOGS {
            for (json, table) in [(es_json, &mut es), (en_json, &mut en)] {
                for (key, text) in parse(json) {
                    table.insert(format!("{module}.{key}"), text);
                }
            }
        }
        [es, en]
    })
}

/// A catalog file as `(key, text)` pairs; a broken file reads as empty (the tests catch it).
fn parse(json: &str) -> Vec<(String, String)> {
    serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(json)
        .map(|map| {
            map.into_iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

fn lookup(lang: Lang, key: &str) -> Option<&'static str> {
    tables()[lang.index()].get(key).map(String::as_str)
}

/// The text for `key` in the current language; Spanish when missing, else the key itself.
pub fn text(key: &'static str) -> &'static str {
    text_in(lang(), key)
}

/// The text for `key` in `lang` (for tests and previews; screens use [`text`]).
pub fn text_in(lang: Lang, key: &'static str) -> &'static str {
    let text = lookup(lang, key)
        .or_else(|| lookup(Lang::Es, key))
        .unwrap_or(key);
    // Its «{LT}» are said as the pad in the hand calls them.
    crate::pads::text(text)
}

/// The text for `key` with each `{name}` replaced by its value.
pub fn format(key: &'static str, args: &[(&str, &dyn Display)]) -> String {
    fill(text(key), args)
}

fn fill(template: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut out = template.to_string();
    for (name, value) in args {
        out = out.replace(&format!("{{{name}}}"), &value.to_string());
    }
    out
}

/// `key.one` when `count` is 1, else `key.other`, with `{count}` filled in.
pub fn plural(key: &'static str, count: usize) -> String {
    let form = if count == 1 { "one" } else { "other" };
    let full = format!("{key}.{form}");
    let template = lookup(lang(), &full)
        .or_else(|| lookup(Lang::Es, &full))
        .unwrap_or(key);
    fill(template, &[("count", &count)])
}

/// Looks up an interface text: `t!("module.key")` or `t!("module.key", name = value, ...)`.
macro_rules! t {
    ($key:literal) => {
        $crate::i18n::text($key)
    };
    ($key:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::i18n::format($key, &[$((stringify!($name), &$value as &dyn ::std::fmt::Display)),+])
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn placeholders(text: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut rest = text;
        while let Some(start) = rest.find('{') {
            let Some(end) = rest[start..].find('}') else {
                break;
            };
            out.insert(rest[start + 1..start + end].to_string());
            rest = &rest[start + end + 1..];
        }
        out
    }

    #[test]
    fn a_phrase_tells_its_language() {
        for (text, lang) in [
            ("¿Cuál es el precio del dólar hoy?", Some(Lang::Es)),
            ("Hoy la TRM es de $3.406,91 por dólar", Some(Lang::Es)),
            ("Abre Spotify", Some(Lang::Es)),
            ("Open Spotify", Some(Lang::En)),
            ("What is the price of the dollar today?", Some(Lang::En)),
            ("Opened in the browser", Some(Lang::En)),
            ("Spotify", None),
        ] {
            assert_eq!(of(text), lang, "{text}");
        }
        let other = std::thread::spawn(|| {
            answer_in(Some(Lang::En));
            text("orders.left")
        });
        let english = text_in(Lang::En, "orders.left");
        assert_eq!(other.join().ok(), Some(english), "only for who answers");
    }

    #[test]
    fn every_catalog_is_valid_and_both_languages_match() {
        for (module, es, en) in CATALOGS {
            for json in [es, en] {
                assert!(
                    serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(json)
                        .is_ok_and(|m| m.values().all(serde_json::Value::is_string)),
                    "locales/*/{module}.json must be a flat object of strings"
                );
                // One text for each name: a repeated one would replace the other.
                let mut names = BTreeSet::new();
                for name in json.lines().filter_map(|l| l.split_once("\": \"")) {
                    let name = name.0;
                    assert!(names.insert(name), "{module}: {name} is repeated");
                }
            }
            let es: BTreeSet<_> = parse(es).into_iter().collect();
            let en: BTreeSet<_> = parse(en).into_iter().collect();
            let es_keys: BTreeSet<_> = es.iter().map(|(k, _)| k).collect();
            let en_keys: BTreeSet<_> = en.iter().map(|(k, _)| k).collect();
            assert_eq!(
                es_keys, en_keys,
                "{module}: es and en must have the same keys"
            );
            for (key, text) in &es {
                let other = en.iter().find(|(k, _)| k == key).map(|(_, t)| t);
                assert_eq!(
                    Some(placeholders(text)),
                    other.map(|t| placeholders(t)),
                    "{module}.{key}: es and en must use the same placeholders"
                );
                assert!(
                    key.chars().all(|c| c.is_ascii_lowercase()
                        || c.is_ascii_digit()
                        || c == '_'
                        || c == '.'),
                    "{module}.{key}: keys are snake_case English"
                );
            }
        }
    }

    /// Every `t!("…")`, `text("…")` and `plural("…")` in the code names a key that exists.
    #[test]
    fn every_key_used_in_the_code_exists() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = vec![root];
        let mut missing = Vec::new();
        while let Some(path) = files.pop() {
            if path.is_dir() {
                files.extend(
                    std::fs::read_dir(&path)
                        .into_iter()
                        .flatten()
                        .flatten()
                        .map(|e| e.path()),
                );
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") || path.ends_with("i18n.rs") {
                continue;
            }
            let source = std::fs::read_to_string(&path).unwrap_or_default();
            for marker in ["t!(\"", "i18n::text(\"", "i18n::plural(\""] {
                for (at, _) in source.match_indices(marker) {
                    // `format!("…")`, `print!("…")`… also end in `t!("`.
                    let before = source[..at].chars().next_back();
                    if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    let rest = &source[at + marker.len()..];
                    let key = &rest[..rest.find('"').unwrap_or(0)];
                    let found = if marker.contains("plural") {
                        ["one", "other"]
                            .iter()
                            .all(|f| tables()[0].contains_key(&format!("{key}.{f}")))
                    } else {
                        tables()[0].contains_key(key)
                    };
                    if !found {
                        missing.push(format!("{}: {key}", path.display()));
                    }
                }
            }
        }
        assert!(
            missing.is_empty(),
            "keys missing from locales/: {missing:#?}"
        );
    }

    #[test]
    fn lookup_falls_back_and_fills_values() {
        assert_eq!(text_in(Lang::En, "common.language"), "Language");
        assert_eq!(text_in(Lang::Es, "common.language"), "Idioma");
        assert_eq!(
            text_in(Lang::En, "common.no_such_key"),
            "common.no_such_key"
        );
        let fill = fill("{count} de {total}", &[("count", &2), ("total", &17)]);
        assert_eq!(fill, "2 de 17");
        assert_eq!(Lang::from_code("en-US"), Some(Lang::En));
        assert_eq!(Lang::from_code("fr"), None);
    }
}
