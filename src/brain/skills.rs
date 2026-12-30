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
    /// How it is done without its window, for the agents.
    pub guide: String,
    /// How it is used in its window, for the brain, which has your screen.
    pub window: String,
    /// The names of its app and the hosts of its pages, to know when it is in front.
    pub places: Vec<String>,
    /// Without its window it needs your session, which an agent does not have.
    pub needs_you: bool,
    /// Your own rules for it.
    pub rules: String,
}

const FIRST: [(&str, Way, Mode, &str); 7] = [
    (
        "browser",
        Way::Page,
        Mode::Ask,
        "Use the person's own browser with the Claude in Chrome tools, in a tab of your own; they are signed in. Read the page's text before you act. If a page asks to sign in, hand the task back. If it shows a CAPTCHA, ask the person to do it.",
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

    /// Whether an agent can work with it on its own.
    pub fn for_agents(&self) -> bool {
        self.way != Way::Screen && !self.needs_you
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

/// What an agent is asked to find out about an app. `place`: the page in front when you asked.
pub fn lesson(app: &str, place: Option<&str>) -> String {
    let place = place.map_or_else(String::new, |p| {
        format!(" When they asked, the person had this page in front, and it may be it: {p}.")
    });
    let language = crate::i18n::lang().name();
    format!(
        "Learn how «{app}» is used on this Mac, in every way that its own documentation teaches.{place} \
         There are two, and one does not replace the other:\n\
         1. Its window, as a person uses it: where each thing is, the exact names of menus, \
         buttons and fields, and the steps of its everyday tasks (create, find, change, export…). \
         A voice assistant follows them on the person's screen.\n\
         2. Behind the scenes, without a window: API, command line, scripts, AppleScript, \
         connections. An agent like you uses them.\n\
         Find first its documentation: the app's own manual or help (a web app may have it at \
         /llms.txt, /manual, /docs or /help of its address), and then its official site. Read the \
         chapters on everyday tasks, not only the ones for developers. If you have a browser and \
         its page opens without signing in, look at it in a tab of your own, without clicking. \
         Do not look for it in the person's own accounts or files. A page of this Mac is read with \
         `curl -s <address>`, and a folder with `ls <folder>`, each alone in its command, with \
         nothing after it: so the person is not asked. \
         Change nothing, install nothing and never ask for a password. End with one JSON object \
         and nothing after it, with line breaks inside its texts written as \\n: \
         {{\"name\":\"its name\",\"about\":\"what it is for, under 60 characters, in {language}\",\"places\":[\"its name as an app of the Mac, if it is one\",\"the host of its \
         page, with the port, if it is one\"],\"window\":\"under 3500 characters, in English: way \
         1\",\"behind\":\"under 2500 characters, in English: way 2, with exact commands or calls \
         and what cannot be done\",\"behind_in\":\"direct|page\",\"session\":true|false}}. \
         «behind_in» is «page» when way 2 is a tab of its own in a browser. «session» is true when \
         way 2 needs the person's sign-in, password, token or key and you do not have it already. \
         Leave «window» or «behind» empty only if the app really does not have that way. If you \
         could not read how it is used, do not make a skill out of that: say why in one sentence, in \
         {language}, without JSON."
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
    let places = value["places"].as_array().into_iter().flatten();
    let places = places.filter_map(|p| Some(place(p.as_str()?)));
    let guide = text("behind", 3000);
    Some(Skill {
        id: slug(&name),
        about: text("about", 80),
        places: places.filter(|p| !p.is_empty()).take(6).collect(),
        window: text("window", 4500),
        way: match value["behind_in"].as_str() {
            _ if guide.is_empty() => Way::Screen,
            Some("page") => Way::Page,
            _ => Way::Direct,
        },
        needs_you: value["session"].as_bool().unwrap_or_default(),
        mode: Mode::Ask,
        on: true,
        guide,
        rules: String::new(),
        name,
    })
    .filter(|s| !s.id.is_empty() && !s.is_first())
    .filter(|s| !s.guide.is_empty() || !s.window.is_empty())
}

/// What a lesson left out, to ask for it once.
pub fn missing(skill: Option<&Skill>) -> Option<&'static str> {
    match skill {
        None => Some(
            "That does not end with the JSON object that was asked for. Answer with it and nothing \
             else. If you could not learn it, say only why, in one sentence, without JSON.",
        ),
        Some(s) if s.window.is_empty() => Some(
            "You left out how it is used in its window. Read that part of its documentation (menus, \
             buttons, steps of everyday tasks) and answer again with the whole JSON object. If it \
             really has no window, say it again as it is.",
        ),
        Some(s) if s.guide.is_empty() => Some(
            "You left out how it is used without its window. Look for its API, command line, \
             scripts or AppleScript and answer again with the whole JSON object. If it really has \
             none, say it again as it is.",
        ),
        Some(_) => None,
    }
}

/// How the name of an app or the address of a page is compared: «https://www.a.co/x» is «a.co».
fn place(text: &str) -> String {
    let text = text.trim().to_lowercase();
    let text = text
        .split_once("://")
        .map_or(text.as_str(), |(_, rest)| rest);
    let text = text.split(['/', '?', '#']).next().unwrap_or_default();
    let text = text.strip_prefix("www.").unwrap_or(text);
    text.replace("localhost", "127.0.0.1")
}

/// Whether a site is that place, or a part of it, as «mail.a.co» is of «a.co».
fn is_at(site: &str, place: &str) -> bool {
    let rest = site.strip_suffix(place);
    place.contains('.') && rest.is_some_and(|r| r.is_empty() || r.ends_with('.'))
}

/// The skill of what is in front: an app by its name, or a page by its address.
pub fn in_front<'a>(saved: &'a Saved, app: &str, site: Option<&str>) -> Option<&'a Skill> {
    let words = crate::arrange::words(app);
    let site = site.map(place).filter(|s| !s.is_empty());
    let yours = || saved.skills.iter().filter(|s| s.on && !s.is_first());
    // In a browser it is the page that counts.
    if let Some(site) = &site
        && let Some(skill) = yours().find(|s| s.places.iter().any(|p| is_at(site, p)))
    {
        return Some(skill);
    }
    let app = place(app);
    yours().find(|s| crate::arrange::words(&s.name) == words || s.places.contains(&app))
}

/// Whether an agent may be sent, by what was said, what is in front and what its skills can do.
/// If not, why, for Claude. It does not depend on what Claude would rather do.
pub fn may_send(
    saved: &Saved,
    wanted: &[String],
    front: Option<&Skill>,
    said: &str,
) -> Result<(), String> {
    const APART: &str = "agente agentes agent agents alguien someone mientras meanwhile while aparte \
        background segundo";
    const HERE: &str = "aqui here ventana window interfaz interface pantalla screen";
    let said = crate::arrange::words(said);
    let has = |list: &str| said.iter().any(|w| crate::arrange::has(list, w));
    let apart = has(APART);
    for id in wanted {
        let Some(skill) = saved.skill(id).filter(|s| !s.for_agents()) else {
            continue;
        };
        return Err(format!(
            "no agent was sent: one cannot use «{}», because {}. Do it yourself, now, in its window, \
             where the person is signed in; if they had asked for an agent, tell them why not",
            skill.name(),
            if skill.needs_you {
                "it does not have the person's session"
            } else {
                "it only works with clicks"
            }
        ));
    }
    if apart {
        return Ok(());
    }
    if has(HERE) {
        return Err(
            "no agent was sent: they asked for it here. Do it yourself in the window".into(),
        );
    }
    match front.filter(|f| wanted.contains(&f.id)) {
        Some(front) => Err(format!(
            "no agent was sent: «{}» is in front and they did not ask for an agent. Do it yourself in \
             that window, now",
            front.name()
        )),
        None => Ok(()),
    }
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
        app("Premiere", t!("brain.sample_premiere"), Way::Direct, true),
        app(
            "After Effects",
            t!("brain.sample_effects"),
            Way::Direct,
            false,
        ),
    ]);
    if let Some(skill) = saved.skills.iter_mut().find(|s| s.id == "premiere") {
        skill.rules = t!("brain.sample_rules").into();
        skill.window = "File › Export".into();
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
            session: Some("sample".into()),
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
