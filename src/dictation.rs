//! Dictation in any app with Claude Code's own voice. Claude listens in a prompt nobody sees,
//! with nothing sent to it, and what it wrote down is pasted where you were writing. Without
//! Claude (or its network), macOS Dictation takes over.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::path::Path;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use crate::talk::{Phase, Place, Talk, View};

/// Claude stops listening after ten minutes: what was said is taken a little before.
const LONGEST: Duration = Duration::from_secs(570);

/// What Claude writes down, besides English.
const LANGUAGES: [&str; 19] = [
    "es", "cs", "da", "nl", "fr", "de", "el", "hi", "id", "it", "ja", "ko", "no", "pl", "pt", "ru",
    "sv", "tr", "uk",
];

#[derive(Debug)]
pub struct Dictation {
    talk: Talk,
    since: Instant,
    /// The last words seen, in case the end never comes.
    heard: String,
    /// You already asked for the text.
    finishing: bool,
    trusted: bool,
    listened: bool,
}

/// What the pad asked for since the last look.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wish {
    None,
    Finish,
    Cancel,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Outcome {
    Going,
    /// Paste this. The words are all there unless `cut`.
    Write {
        text: String,
        cut: bool,
    },
    Cancelled,
    /// It listened and nobody said anything.
    Silent,
    /// Claude's voice did not work.
    Failed,
}

impl Dictation {
    /// Opens the prompt and starts to listen; `None` when Claude Code is not set up here.
    /// `language` is a code like «es»; empty follows the computer's.
    pub fn start(language: &str) -> Option<Dictation> {
        if !cfg!(target_os = "macos") {
            return None;
        }
        Some(Self::with(Talk::start(place(language)?)))
    }

    fn with(talk: Talk) -> Self {
        Self {
            talk,
            since: Instant::now(),
            heard: String::new(),
            finishing: false,
            trusted: false,
            listened: false,
        }
    }

    pub fn view(&self) -> View {
        self.talk.view()
    }

    /// Whether Claude is hearing you now.
    pub const fn listened(&self) -> bool {
        self.listened
    }

    /// Call every tick.
    pub fn step(&mut self, wish: Wish) -> Outcome {
        self.decide(&self.talk.view(), wish, self.since.elapsed())
    }

    fn decide(&mut self, view: &View, wish: Wish, spent: Duration) -> Outcome {
        if wish == Wish::Cancel {
            return Outcome::Cancelled;
        }
        if !view.text.is_empty() {
            self.heard.clone_from(&view.text);
        }
        self.listened |= view.phase == Phase::Listening;
        match view.phase {
            // It is PadLab's own empty folder.
            Phase::Trust if !self.trusted => {
                self.trusted = true;
                self.talk.send();
            }
            // Not a word could be said yet.
            Phase::Opening if wish == Wish::Finish => return Outcome::Cancelled,
            Phase::Listening if !self.finishing && (wish == Wish::Finish || spent > LONGEST) => {
                self.finishing = true;
                self.talk.send();
            }
            // Claude stopped by itself.
            Phase::Ready if !self.finishing => {
                self.finishing = true;
                self.talk.send();
            }
            Phase::Sent => {
                return Outcome::Write {
                    text: view.text.clone(),
                    cut: false,
                };
            }
            Phase::Silent | Phase::Failed | Phase::Draft => {
                return if !self.heard.is_empty() {
                    Outcome::Write {
                        text: self.heard.clone(),
                        cut: true,
                    }
                } else if view.phase == Phase::Silent && self.finishing {
                    Outcome::Silent
                } else {
                    Outcome::Failed
                };
            }
            _ => {}
        }
        Outcome::Going
    }
}

/// Claude Code in PadLab's own folder, only to listen: without hooks (they would announce it) or
/// tool servers, and with the voice on whatever the account's settings say.
/// A prompt of our own to write down what is said, in an empty folder and with nothing of yours
/// that would make it slower to open.
pub fn place(language: &str) -> Option<Place> {
    let accounts = crate::agents::accounts(&std::collections::BTreeMap::new());
    let folder = crate::controller::settings_dir()?.join("dictation");
    std::fs::create_dir_all(&folder).ok()?;
    Some(Place {
        command: command(&accounts.first()?.config, &folder, language),
        size: crate::talk::LONG,
        write_only: true,
        before: String::new(),
        first: crate::talk::First::Listen,
        back: None,
    })
}

fn command(config: &Path, folder: &Path, language: &str) -> String {
    let mut settings = serde_json::json!({
        "voice": { "enabled": true, "mode": "hold" },
        "disableAllHooks": true,
    });
    let spoken = if language.is_empty() {
        SYSTEM_LANGUAGE.as_str()
    } else {
        language
    };
    settings["language"] = supported(spoken).into();
    let settings = crate::agents::quote(&settings.to_string());
    let claude = crate::agents::command(
        config,
        &format!("--strict-mcp-config --settings {settings}"),
    );
    let folder = crate::agents::quote(&folder.to_string_lossy());
    format!("cd {folder} && {claude}")
}

/// The language that is spoken to it, when PadLab has it.
pub fn spoken(language: &str) -> Option<crate::i18n::Lang> {
    let language = if language.is_empty() {
        SYSTEM_LANGUAGE.as_str()
    } else {
        language
    };
    crate::i18n::Lang::from_code(supported(language))
}

/// «es-CO» → «es»; English for what Claude does not write down.
fn supported(language: &str) -> &'static str {
    let code = language.split(['-', '_']).next().unwrap_or_default();
    let known = LANGUAGES.iter().find(|l| l.eq_ignore_ascii_case(code));
    known.copied().unwrap_or("en")
}

/// The first language of this computer.
static SYSTEM_LANGUAGE: LazyLock<String> = LazyLock::new(|| {
    let out = std::process::Command::new("/usr/bin/defaults")
        .args(["read", "-g", "AppleLanguages"])
        .output();
    let out = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    first_language(&out.unwrap_or_default())
});

/// From `( "es-CO", "en-US" )`, the way `defaults` prints a list.
fn first_language(list: &str) -> String {
    let letters = |c: char| c.is_ascii_alphanumeric() || c == '-';
    let start = list.trim_start_matches(|c| !letters(c));
    start.chars().take_while(|c| letters(*c)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(phase: Phase, text: &str) -> View {
        View {
            phase,
            text: text.into(),
        }
    }

    fn dictation() -> Dictation {
        Dictation::with(Talk::sample(Phase::Opening, ""))
    }

    const SOON: Duration = Duration::from_secs(1);

    #[test]
    fn the_text_is_written_once_it_is_final() {
        let mut d = dictation();
        assert_eq!(
            d.decide(&at(Phase::Opening, ""), Wish::None, SOON),
            Outcome::Going
        );
        assert!(!d.listened());
        d.decide(&at(Phase::Listening, "hola"), Wish::None, SOON);
        assert!(d.listened());
        let asked = d.decide(&at(Phase::Listening, "hola a"), Wish::Finish, SOON);
        assert_eq!(asked, Outcome::Going);
        d.decide(&at(Phase::Transcribing, "hola a"), Wish::Finish, SOON);
        let done = d.decide(&at(Phase::Sent, "Hola a todos."), Wish::None, SOON);
        let text = "Hola a todos.".into();
        assert_eq!(done, Outcome::Write { text, cut: false });
    }

    #[test]
    fn what_was_heard_is_not_lost() {
        let mut d = dictation();
        d.decide(&at(Phase::Listening, "media frase"), Wish::None, SOON);
        let lost = d.decide(&at(Phase::Failed, ""), Wish::None, SOON);
        let text = "media frase".into();
        assert_eq!(lost, Outcome::Write { text, cut: true });
    }

    #[test]
    fn silence_is_not_a_failure() {
        let mut d = dictation();
        d.decide(&at(Phase::Listening, ""), Wish::Finish, SOON);
        assert_eq!(
            d.decide(&at(Phase::Silent, ""), Wish::None, SOON),
            Outcome::Silent
        );
        // Without asking for the end, Claude stopped: no network, for one.
        let mut d = dictation();
        d.decide(&at(Phase::Listening, ""), Wish::None, SOON);
        assert_eq!(
            d.decide(&at(Phase::Silent, ""), Wish::None, SOON),
            Outcome::Failed
        );
        assert_eq!(
            dictation().decide(&at(Phase::Failed, ""), Wish::None, SOON),
            Outcome::Failed
        );
    }

    #[test]
    fn it_can_be_cancelled_and_never_outlasts_claude() {
        let speaking = at(Phase::Listening, "hola");
        assert_eq!(
            dictation().decide(&speaking, Wish::Cancel, SOON),
            Outcome::Cancelled
        );
        let opening = at(Phase::Opening, "");
        assert_eq!(
            dictation().decide(&opening, Wish::Finish, SOON),
            Outcome::Cancelled
        );
        let mut d = dictation();
        d.decide(&speaking, Wish::None, LONGEST + SOON);
        assert!(d.finishing);
    }

    #[test]
    fn it_listens_in_your_language() {
        assert_eq!(
            first_language("(\n    \"es-CO\",\n    \"en-US\"\n)\n"),
            "es-CO"
        );
        assert_eq!(first_language(""), "");
        assert_eq!(
            (supported("es-CO"), supported("xx"), supported("")),
            ("es", "en", "en")
        );
        let line = command(Path::new("/me/.claude"), Path::new("/a b"), "es_CO");
        assert!(line.starts_with("cd '/a b' && env -u CLAUDE_CONFIG_DIR claude "));
        assert!(line.contains(r#""language":"es""#), "{line}");
    }
}
