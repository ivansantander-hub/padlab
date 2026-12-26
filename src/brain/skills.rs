//! What the agents know how to do. PadLab brings a few skills; the rest are yours: you ask for
//! one by its app's name, or bring one that your Claude already has.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{About, Agent, Ask, Brain, Mode, Note, Saved, State, Why};

/// Where it works.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    /// Without a screen: files, commands, connections.
    #[default]
    Direct,
    /// In a tab of its own.
    Page,
    /// With clicks on your screen: the brain does it itself, one thing at a time.
    Screen,
}

impl Way {
    pub fn text(self) -> &'static str {
        match self {
            Self::Direct => t!("brain.way_direct"),
            Self::Page => t!("brain.way_page"),
            Self::Screen => t!("brain.way_screen"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Skill {
    pub id: String,
    /// Empty for the first ones: they are named in the interface language.
    pub name: String,
    pub about: String,
    pub way: Way,
    pub mode: Mode,
    pub on: bool,
    /// How it is done, for Claude.
    pub guide: String,
    /// Your own rules for it.
    pub rules: String,
}

const FIRST: [(&str, Way, Mode, &str); 7] = [
    (
        "browser",
        Way::Page,
        Mode::Ask,
        "Use the person's own browser with the Claude in Chrome tools, in a tab of your own; they are signed in. Read the page's text before you act. If a page asks to sign in or shows a CAPTCHA, ask the person to do it.",
    ),
    (
        "research",
        Way::Direct,
        Mode::Look,
        "Search the web and compare several sources. Give the answer first, and name where it comes from.",
    ),
    (
        "writing",
        Way::Direct,
        Mode::Ask,
        "Write scripts, messages and documents in the person's language, simply and without filler. Leave long ones in a file.",
    ),
    (
        "files",
        Way::Direct,
        Mode::Ask,
        "Find, order, rename and convert files. Look before you change, never delete: move to the Trash and say it.",
    ),
    (
        "code",
        Way::Direct,
        Mode::Ask,
        "Run commands and work in repositories, following their own rules. Do not commit or push unless asked.",
    ),
    // The brain does these two itself, at once.
    ("windows", Way::Screen, Mode::Act, ""),
    ("music", Way::Screen, Mode::Act, ""),
];

/// The skills that PadLab brings.
pub fn first() -> Vec<Skill> {
    let skill = |(id, way, mode, guide): (&str, Way, Mode, &str)| Skill {
        id: id.into(),
        way,
        mode,
        on: true,
        guide: guide.into(),
        ..Skill::default()
    };
    FIRST.into_iter().map(skill).collect()
}

impl Skill {
    pub fn is_first(&self) -> bool {
        FIRST.iter().any(|(id, ..)| *id == self.id)
    }

    /// One of the brain's own: it is not for the agents, and is always there.
    pub fn is_own(&self) -> bool {
        ["windows", "music"].contains(&self.id.as_str())
    }

    pub fn name(&self) -> &str {
        match self.id.as_str() {
            "windows" => t!("brain.windows"),
            "music" => t!("brain.music"),
            "browser" => t!("brain.browser"),
            "research" => t!("brain.research"),
            "writing" => t!("brain.writing"),
            "files" => t!("brain.files"),
            "code" => t!("brain.code"),
            _ => &self.name,
        }
    }

    pub fn about(&self) -> &str {
        match self.id.as_str() {
            "windows" => t!("brain.windows_about"),
            "music" => t!("brain.music_about"),
            "browser" => t!("brain.browser_about"),
            "research" => t!("brain.research_about"),
            "writing" => t!("brain.writing_about"),
            "files" => t!("brain.files_about"),
            "code" => t!("brain.code_about"),
            _ => &self.about,
        }
    }
}

/// An id for a name: small letters, digits and dashes.
fn slug(name: &str) -> String {
    crate::arrange::words(name).join("-")
}

/// What an agent is asked to find out about an app.
pub fn lesson(app: &str) -> String {
    format!(
        "Find out how you, an agent without the person's screen, can use «{app}» on this Mac. \
         Check whether it is installed (/Applications, ~/Applications) or is a web page, and read \
         its official documentation: command line, AppleScript, scripts of its own, or its page. \
         Change nothing and install nothing. End with one JSON object and nothing after it: \
         {{\"name\":\"its name\",\"about\":\"what it will do, under 60 characters, in the person's \
         language\",\"way\":\"direct|page|screen\",\"guide\":\"under 900 characters, in English: \
         how to open it, the exact commands or steps that work, and what cannot be done\"}}. \
         «direct» needs no screen, «page» is a web page, and «screen» is for an app that can only \
         be used with clicks. If it is not installed, say so in the guide."
    )
}

/// The skill in what an agent brought back.
pub fn learned(app: &str, said: &str) -> Option<Skill> {
    let object = said.get(said.find('{')?..=said.rfind('}')?)?;
    let value: Value = serde_json::from_str(object).ok()?;
    let text = |name: &str, most| {
        let text = value[name].as_str().unwrap_or_default();
        super::cut(text, most)
    };
    let name = Some(text("name", 40)).filter(|n| !n.is_empty());
    let name = name.unwrap_or_else(|| app.to_string());
    let guide = Some(text("guide", 1500)).filter(|g| !g.is_empty())?;
    Some(Skill {
        id: slug(&name),
        about: text("about", 80),
        way: match value["way"].as_str()? {
            "direct" => Way::Direct,
            "page" => Way::Page,
            "screen" => Way::Screen,
            _ => return None,
        },
        mode: Mode::Ask,
        on: true,
        guide,
        rules: String::new(),
        name,
    })
    .filter(|s| !s.id.is_empty() && !s.is_first())
}

/// The skills that your Claude has in this computer and are not here yet.
pub fn others(saved: &Saved) -> Vec<Skill> {
    let accounts = crate::agents::accounts(&std::collections::BTreeMap::new());
    let folders = accounts.iter().map(|a| a.config.join("skills"));
    let mut list: Vec<Skill> = folders
        .filter_map(|f| std::fs::read_dir(f).ok())
        .flatten()
        .flatten()
        .filter_map(|entry| theirs(&entry.path().join("SKILL.md")))
        .filter(|s| saved.skill(&s.id).is_none())
        .collect();
    list.sort_by(|a, b| a.id.cmp(&b.id));
    list.dedup_by(|a, b| a.id == b.id);
    list
}

/// One of Claude's: its name and what it is for are at the top of its file.
fn theirs(file: &PathBuf) -> Option<Skill> {
    described(&std::fs::read_to_string(file).ok()?)
}

pub fn described(text: &str) -> Option<Skill> {
    let head = text.strip_prefix("---")?.split("\n---").next()?;
    let field = |name: &str| {
        let line = head.lines().find_map(|l| l.strip_prefix(name))?;
        let value = line.trim().trim_matches(['"', '\'']);
        (!value.is_empty()).then(|| value.to_string())
    };
    let name = field("name:")?;
    Some(Skill {
        id: slug(&name),
        about: super::cut(&field("description:").unwrap_or_default(), 80),
        on: true,
        guide: format!("Use your own skill «{name}» with the Skill tool, and follow it."),
        name,
        ..Skill::default()
    })
    .filter(|s| !s.id.is_empty() && !s.is_first())
}

/// What the previews and the demo show.
pub(super) fn sample(kind: &str) -> Brain {
    let mut saved = Saved::default();
    let app = |name: &str, about: &str, way, on| Skill {
        id: slug(name),
        name: name.into(),
        about: about.into(),
        way,
        on,
        guide: "…".into(),
        ..Skill::default()
    };
    saved.skills.extend([
        app("Premiere", t!("brain.sample_premiere"), Way::Screen, true),
        app(
            "After Effects",
            t!("brain.sample_effects"),
            Way::Direct,
            false,
        ),
    ]);
    if let Some(skill) = saved.skills.iter_mut().find(|s| s.id == "premiere") {
        skill.rules = t!("brain.sample_rules").into();
    }
    for (about, text) in [
        (About::You, t!("brain.sample_note_1")),
        (About::You, t!("brain.sample_note_2")),
        (About::Place, t!("brain.sample_note_3")),
        (About::Recipe, t!("brain.sample_note_4")),
    ] {
        let id = saved.id();
        saved.notes.push(Note {
            id,
            about,
            text: text.into(),
        });
    }
    let ago = |minutes: i64| super::now() - minutes * 60;
    let agent = |id, title: &str, state, minutes, skills: &[&str], steps: &[&str]| Agent {
        id,
        title: title.into(),
        task: title.into(),
        state,
        at: ago(minutes),
        ended: state.is_over().then(|| ago(0)),
        skills: skills.iter().map(ToString::to_string).collect(),
        steps: steps.iter().map(ToString::to_string).collect(),
        ..Agent::default()
    };
    saved.agents = vec![
        agent(
            901,
            t!("brain.sample_script"),
            State::Asks,
            2,
            &["browser", "writing"],
            &[t!("brain.step_page"), t!("brain.step_ask")],
        ),
        agent(
            902,
            t!("brain.sample_hotels"),
            State::Working,
            4,
            &["research"],
            &[
                &t!("brain.step_search", what = "hoteles en Cartagena"),
                t!("brain.step_read_web"),
            ],
        ),
        agent(
            903,
            t!("brain.sample_photos"),
            State::Working,
            1,
            &["files"],
            &[t!("brain.sample_photos_step")],
        ),
        Agent {
            said: [t!("brain.sample_said"), t!("brain.sample_more")].join("\n\n"),
            ..agent(
                904,
                t!("brain.sample_done"),
                State::Done,
                6,
                &["browser"],
                &[],
            )
        },
    ];
    let mut brain = Brain {
        saved,
        ..Brain::default()
    };
    if kind == "empty" {
        brain.saved.agents.clear();
        return brain;
    }
    if kind == "news" {
        brain.saved.agents[0].state = State::Working;
        // It stays there to be looked at.
        brain.news = Some(std::time::Instant::now() + super::ASKING * 10);
        return brain;
    }
    let ask = Ask {
        text: t!("brain.sample_question").into(),
        options: vec![
            t!("brain.sample_serious").into(),
            t!("brain.sample_warm").into(),
        ],
        at: 0,
        why: Why::Skill(Box::default()),
        since: std::time::Instant::now(),
        later: kind != "asks",
    };
    brain.asks.insert(901, ask);
    brain
}
