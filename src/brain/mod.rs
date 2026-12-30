//! The brain: what PadLab remembers of you, what its agents know how to do, and the agents, each
//! one a Claude with a task and a conversation of its own that works while you do something else.
//!
//! `orders` hears you and does what is quick; what takes long comes here. [`worker`] runs an
//! agent, and [`rules`] decides what it may do without asking.

pub mod remote;
pub mod rules;
pub mod skills;
mod worker;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use rules::Mode;
pub use skills::{Skill, Way};

/// How many agents work at once, unless you choose another number.
pub const MOST: usize = 3;
/// Finished agents that are kept, and steps of each one.
const KEPT: usize = 12;
const STEPS: usize = 40;
/// How much of what an agent answers is kept.
const SAID: usize = 20_000;
/// What is remembered, and how long each thing may be.
const NOTES: usize = 200;
const NOTE: usize = 240;
/// How long a question has the buttons of the pad, and how long after it appears: a press meant
/// for something else must not answer it.
pub const ASKING: Duration = Duration::from_secs(12);
pub const SETTLE: Duration = Duration::from_millis(900);
/// How long the news of the agents stay.
const NEWS: Duration = Duration::from_secs(6);

/// What a note is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum About {
    /// Your tastes, and how you call things.
    You,
    /// An app or a page, and what you use it for.
    Place,
    /// Steps that worked.
    Recipe,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: u64,
    pub about: About,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Waits for another one to end.
    #[default]
    Queued,
    Working,
    /// Waits for you.
    Asks,
    Done,
    Failed,
    /// By you, or because PadLab closed. It can go on.
    Stopped,
}

impl State {
    pub fn is_over(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Stopped)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Agent {
    pub id: u64,
    pub title: String,
    /// What you asked, as it was told to it.
    pub task: String,
    /// The ids of its skills.
    pub skills: Vec<String>,
    pub state: State,
    /// What it did, the last one being what it does now.
    pub steps: Vec<String>,
    /// The last thing it told you.
    pub said: String,
    /// Its conversation, to go on with it.
    pub session: Option<String>,
    /// When it started and when it ended, in Unix seconds.
    pub at: i64,
    pub ended: Option<i64>,
    /// The app it learns to use: what it brings back is a skill.
    pub learns: Option<String>,
    /// What to tell it first when it goes on.
    next: String,
    /// It was already asked for what its lesson left out.
    again: bool,
    /// It gave its task back: it needs your session, and is done in your window.
    pub back: bool,
}

impl Agent {
    pub fn minutes(&self) -> i64 {
        let end = self.ended.unwrap_or_else(now);
        (end - self.at).max(0) / 60
    }
}

/// What an agent waits for.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub text: String,
    pub options: Vec<String>,
    /// The chosen one, while it is asked over everything.
    pub at: usize,
    why: Why,
    since: Instant,
    /// Left for later: it does not take the buttons any more.
    later: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Why {
    /// It wants to use something. `family`: a yes counts for the rest of its task.
    Permission {
        request: String,
        input: Value,
        family: Option<String>,
    },
    /// Its own questions, one after another.
    Questions {
        request: String,
        input: Value,
        at: usize,
        answers: Vec<String>,
    },
    /// It learned something.
    Skill(Box<Skill>),
    /// It cannot go on without your session: whether to do it in your window.
    Window,
    /// Not an agent's: an order said with X waits for a yes.
    Order,
}

/// What is saved (`brain.json`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub skills: Vec<Skill>,
    pub notes: Vec<Note>,
    pub agents: Vec<Agent>,
    pub most: usize,
    /// Words of apps and pages that nobody may look at.
    pub private: Vec<String>,
    next: u64,
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            skills: skills::first(),
            notes: Vec::new(),
            agents: Vec::new(),
            most: MOST,
            private: Vec::new(),
            next: 1,
        }
    }
}

impl Saved {
    fn file() -> Option<PathBuf> {
        // The tests leave the real one alone.
        if cfg!(test) || SAMPLE.load(Ordering::Relaxed) {
            return None;
        }
        crate::controller::settings_dir().map(|d| d.join("brain.json"))
    }

    fn load() -> Self {
        let text = Self::file().and_then(|f| std::fs::read_to_string(f).ok());
        let mut saved: Self = text
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        saved.settle();
        saved
    }

    /// Puts in order what was read: nobody works yet, and there may be new skills.
    fn settle(&mut self) {
        for agent in &mut self.agents {
            if !agent.state.is_over() {
                agent.state = State::Stopped;
                agent.ended = Some(now());
            }
        }
        for skill in skills::first() {
            // How they are done comes with PadLab; the rest is as you left it.
            match self.skills.iter_mut().find(|s| s.id == skill.id) {
                Some(mine) => (mine.guide, mine.way) = (skill.guide, skill.way),
                None => self.skills.push(skill),
            }
        }
        self.most = self.most.clamp(1, 6);
    }

    /// Only for this user.
    fn save(&self) {
        let Some(file) = Self::file() else { return };
        let Ok(text) = serde_json::to_string_pretty(self) else {
            return;
        };
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        // Whole or not at all: another name first.
        let draft = file.with_extension("new");
        let written = options
            .open(&draft)
            .and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()));
        if written.is_ok() {
            let _ = std::fs::rename(draft, file);
        }
    }

    fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    pub fn skill(&self, id: &str) -> Option<&Skill> {
        self.skills.iter().find(|s| s.id == id)
    }

    /// Whether something names an app or a page nobody may look at.
    pub fn is_private(&self, text: &str) -> bool {
        let text = crate::arrange::words(text).join(" ");
        self.private.iter().any(|word| {
            let word = crate::arrange::words(word).join(" ");
            !word.is_empty() && text.contains(&word)
        })
    }
}

#[derive(Default)]
struct Brain {
    saved: Saved,
    asks: HashMap<u64, Ask>,
    workers: HashMap<u64, worker::Worker>,
    /// What each one was allowed for the rest of its task.
    granted: HashMap<u64, Vec<String>>,
    /// Something changed in an agent: when, and whether the pad was told.
    news: Option<Instant>,
    buzz: bool,
}

/// Shows samples: nothing is saved nor started.
static SAMPLE: AtomicBool = AtomicBool::new(false);
static BRAIN: Mutex<Option<Brain>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<Brain>> {
    BRAIN.lock().unwrap_or_else(PoisonError::into_inner)
}

fn brain<T>(with: impl FnOnce(&mut Brain) -> T) -> T {
    let mut brain = lock();
    with(brain.get_or_insert_with(|| Brain {
        saved: Saved::load(),
        ..Brain::default()
    }))
}

/// Changes something and saves it.
fn change<T>(with: impl FnOnce(&mut Brain) -> T) -> T {
    let result = brain(|b| {
        let result = with(b);
        b.saved.save();
        result
    });
    crate::pace::wake();
    result
}

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

pub fn cut(text: &str, most: usize) -> String {
    text.trim().chars().take(most).collect()
}

/// What there is, to draw it.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub saved: Saved,
    pub asks: HashMap<u64, Ask>,
    /// The conversation with X, as one more.
    pub voice: Option<Agent>,
}

/// The id of the conversation with X: the agents begin at 1.
pub const VOICE: u64 = 0;

/// How the conversation with X goes, by the last thing you said.
fn voice() -> Option<Agent> {
    use crate::conversation::How;
    let turn = crate::conversation::last()?;
    Some(Agent {
        id: VOICE,
        title: t!("brain.voice").into(),
        task: turn.words().to_string(),
        state: match turn.how {
            How::Going => State::Working,
            How::Done => State::Done,
            How::Needs => State::Asks,
            How::Failed => State::Failed,
            How::Stopped => State::Stopped,
        },
        steps: turn.steps().iter().map(ToString::to_string).collect(),
        at: turn.at / 1000,
        ended: (turn.how != How::Going).then_some(turn.ended / 1000),
        said: turn.answer,
        ..Agent::default()
    })
}

impl View {
    /// The agents, the ones that wait for you first and the finished ones last.
    pub fn agents(&self) -> Vec<&Agent> {
        let mut list: Vec<&Agent> = self.saved.agents.iter().collect();
        list.sort_by_key(|a| {
            let turn = match a.state {
                State::Asks => 0,
                State::Working => 1,
                State::Queued => 2,
                _ => 3,
            };
            (turn, std::cmp::Reverse(a.ended.unwrap_or(a.at)), a.id)
        });
        list
    }

    /// What the panel lists: the conversation with X, and the agents.
    pub fn rows(&self) -> Vec<&Agent> {
        self.voice.iter().chain(self.agents()).collect()
    }

    pub fn count(&self, state: State) -> usize {
        let of = |a: &&Agent| a.state == state;
        self.saved.agents.iter().filter(of).count()
    }
}

pub fn view() -> View {
    let mut voice = voice();
    let question = crate::orders::waits_for_yes().filter(|_| voice.is_some());
    let mut view = brain(|b| View {
        saved: b.saved.clone(),
        asks: b.asks.clone(),
        voice: None,
    });
    if let (Some(text), Some(voice)) = (question, voice.as_mut()) {
        voice.state = State::Asks;
        let ask = Ask {
            text,
            options: vec![t!("brain.yes").into(), t!("brain.no").into()],
            at: 0,
            why: Why::Order,
            since: Instant::now(),
            later: false,
        };
        view.asks.insert(VOICE, ask);
    }
    view.voice = voice;
    view
}

// Agents.

/// Sends an agent to do something. Returns its title.
pub fn start(title: &str, task: &str, wanted: &[String]) -> String {
    send(title, task, wanted, None)
}

/// Sends one to find out how an app is used, and to bring a skill back.
/// `place`: the page in front, when it may be that app.
pub fn learn(app: &str, place: Option<&str>) -> String {
    let app = cut(app, 60);
    let title = t!("brain.learning", app = app);
    send(
        &title,
        &skills::lesson(&app, place),
        &["research".into(), "browser".into()],
        Some(app),
    )
}

fn send(title: &str, task: &str, wanted: &[String], learns: Option<String>) -> String {
    let title = cut(title, 60);
    change(|b| {
        let id = b.saved.id();
        let known = |id: &&String| b.saved.skill(id).is_some_and(|s| s.on);
        let skills = wanted.iter().filter(known).cloned().collect();
        b.saved.agents.push(Agent {
            id,
            title: title.clone(),
            task: cut(task, SAID),
            skills,
            at: now(),
            learns,
            ..Agent::default()
        });
        let over = |a: &Agent| a.state.is_over();
        while b.saved.agents.iter().filter(|a| over(a)).count() > KEPT {
            let Some(at) = b.saved.agents.iter().position(over) else {
                break;
            };
            let gone = b.saved.agents.remove(at);
            b.granted.remove(&gone.id);
        }
        b.news = Some(Instant::now());
        next_in_line(b);
    });
    title
}

/// Starts the ones that wait, while there is room.
fn next_in_line(b: &mut Brain) {
    if cfg!(test) || SAMPLE.load(Ordering::Relaxed) {
        return;
    }
    while b.workers.len() < b.saved.most {
        let queued = |a: &&mut Agent| a.state == State::Queued;
        let Some(agent) = b.saved.agents.iter_mut().find(queued) else {
            return;
        };
        let id = agent.id;
        agent.state = State::Working;
        let next = std::mem::take(&mut agent.next);
        let agent = agent.clone();
        let first = if agent.session.is_some() {
            next
        } else {
            format!("{}\n{next}", agent.task).trim().to_string()
        };
        match worker::Worker::start(&agent, &b.saved, &first) {
            Some(worker) => {
                b.workers.insert(id, worker);
            }
            None => over(b, id, State::Failed, t!("brain.no_claude")),
        }
    }
}

fn agent(b: &mut Brain, id: u64) -> Option<&mut Agent> {
    b.saved.agents.iter_mut().find(|a| a.id == id)
}

/// An agent ends, for whatever reason, and another one may start.
fn over(b: &mut Brain, id: u64, state: State, said: &str) {
    b.workers.remove(&id);
    b.asks.remove(&id);
    if let Some(agent) = agent(b, id) {
        (agent.state, agent.ended) = (state, Some(now()));
        if !said.is_empty() {
            agent.said = cut(said, SAID);
        }
    }
    b.news = Some(Instant::now());
    b.buzz |= state != State::Stopped;
}

/// Tells an agent something: an answer, a change, or what comes next once it ended.
pub fn tell(id: u64, words: &str) -> bool {
    let words = cut(words, SAID);
    change(|b| {
        if words.is_empty() || agent(b, id).is_none() {
            return false;
        }
        if let Some(ask) = b.asks.remove(&id) {
            match ask.why {
                Why::Questions { .. } => {
                    b.asks.insert(id, ask);
                    settle_question(b, id, words);
                    return true;
                }
                Why::Permission { request, .. } => {
                    if let Some(worker) = b.workers.get_mut(&id) {
                        worker.deny(&request, &words);
                    }
                }
                Why::Skill(_) | Why::Window | Why::Order => {}
            }
        }
        let sent = b.workers.get_mut(&id).is_some_and(|w| {
            w.unheard = Some(words.clone());
            w.say(&words)
        });
        let Some(agent) = agent(b, id) else {
            return false;
        };
        agent.steps.push(t!("brain.you_said", words = words));
        // It ended: its conversation goes on with this.
        agent.state = if sent { State::Working } else { State::Queued };
        if !sent {
            agent.next = words;
            (agent.at, agent.ended) = (now(), None);
            b.workers.remove(&id);
            next_in_line(b);
        }
        true
    })
}

pub fn go_on(id: u64) {
    tell(id, t!("brain.go_on"));
}

pub fn stop(id: u64) {
    change(|b| {
        over(b, id, State::Stopped, "");
        next_in_line(b);
    });
}

/// The file of an agent's conversation. One that learns answers for PadLab, not to be read.
pub fn transcript(id: u64) -> Option<std::path::PathBuf> {
    let agent = brain(|b| b.saved.agents.iter().find(|a| a.id == id).cloned())?;
    let session = agent.session.filter(|_| agent.learns.is_none())?;
    let accounts = crate::agents::accounts(&std::collections::BTreeMap::new());
    crate::history::find(&accounts.first()?.config, &session)
}

/// What leaves the brain to be one of your conversations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leaving {
    pub title: String,
    pub session: String,
    pub config: std::path::PathBuf,
    pub file: std::path::PathBuf,
    /// Where it worked: Claude Code goes on with it only from there.
    pub folder: std::path::PathBuf,
}

/// The conversation of an agent that is at rest, or why it has to stay.
pub fn leaving(id: u64) -> Result<Leaving, String> {
    if id == VOICE {
        return Err(t!("brain.stays_voice").into());
    }
    let agent = brain(|b| b.saved.agents.iter().find(|a| a.id == id).cloned());
    let missing = || t!("spaces.not_found").to_string();
    let agent = agent.ok_or_else(missing)?;
    if agent.learns.is_some() {
        return Err(t!("brain.stays_lesson").into());
    }
    if !agent.state.is_over() {
        return Err(t!("brain.stays_busy").into());
    }
    let accounts = crate::agents::accounts(&std::collections::BTreeMap::new());
    let config = accounts.first().map(|a| a.config.clone());
    Ok(Leaving {
        title: agent.title,
        session: agent.session.ok_or_else(missing)?,
        config: config.ok_or_else(missing)?,
        file: transcript(id).ok_or_else(missing)?,
        folder: worker::folder().ok_or_else(missing)?,
    })
}

/// Forgets one that ended.
pub fn dismiss(id: u64) {
    change(|b| {
        b.saved.agents.retain(|a| a.id != id || !a.state.is_over());
    });
}

// Questions.

/// What to show over everything now.
#[derive(Clone, Debug, PartialEq)]
pub enum Card {
    /// This agent waits for an answer; `ready` once the buttons are its own.
    Ask {
        id: u64,
        title: String,
        ask: Box<Ask>,
        ready: bool,
    },
    /// How they are going.
    News,
}

pub fn card() -> Option<Card> {
    brain(|b| {
        let open = |a: &&Agent| {
            let ask = b.asks.get(&a.id);
            ask.is_some_and(|k| !k.later && k.since.elapsed() < ASKING)
        };
        if let Some(agent) = b.saved.agents.iter().find(open) {
            let ask = b.asks.get(&agent.id)?.clone();
            return Some(Card::Ask {
                id: agent.id,
                title: agent.title.clone(),
                ready: ask.since.elapsed() >= SETTLE,
                ask: Box::new(ask),
            });
        }
        let fresh = b.news.is_some_and(|at| at.elapsed() < NEWS);
        fresh.then_some(Card::News)
    })
}

/// Whether the pad should say that something happened; once.
pub fn buzz() -> bool {
    lock().as_mut().is_some_and(|b| std::mem::take(&mut b.buzz))
}

fn asks(b: &mut Brain, id: u64, text: String, options: Vec<String>, why: Why) {
    b.asks.insert(
        id,
        Ask {
            text,
            options,
            at: 0,
            why,
            since: Instant::now(),
            later: false,
        },
    );
    if let Some(agent) = agent(b, id) {
        agent.state = State::Asks;
    }
    b.buzz = true;
}

/// Leaves what is asked for later: it waits in the panel.
pub fn later(id: u64) {
    brain(|b| {
        if let Some(ask) = b.asks.get_mut(&id) {
            ask.later = true;
        }
    });
    crate::pace::wake();
}

/// The buttons were in use for something else: the question gives them a moment.
pub fn touched() {
    brain(|b| {
        for ask in b.asks.values_mut().filter(|a| !a.later) {
            if ask.since.elapsed() < SETTLE {
                ask.since = Instant::now();
            }
        }
    });
}

/// Moves among the options of what is asked over everything.
pub fn step(id: u64, delta: isize) {
    brain(|b| {
        if let Some(ask) = b.asks.get_mut(&id) {
            let last = ask.options.len().saturating_sub(1);
            ask.at = ask.at.saturating_add_signed(delta).min(last);
            // Whoever is choosing is not hurried.
            ask.since = Instant::now() - SETTLE;
        }
    });
    crate::pace::wake();
}

/// B: a permission is denied, and a question is left for later.
pub fn refuse(id: u64) {
    let no = brain(|b| {
        let why = b.asks.get(&id).map(|a| &a.why);
        matches!(
            why,
            Some(Why::Permission { .. } | Why::Skill(_) | Why::Window)
        )
    });
    if no { answer(id, 1) } else { later(id) }
}

/// What was said to what it asks: one of its options, or something else.
pub fn reply(id: u64, words: &str) {
    const YES: &str = "si dale claro ok okay bueno listo hazlo permitelo yes yeah sure";
    const NO: &str = "no nunca tampoco nope";
    let said = crate::arrange::words(words);
    let Some((options, yes_no)) = brain(|b| {
        let ask = b.asks.get(&id)?;
        let asked = matches!(ask.why, Why::Questions { .. });
        Some((ask.options.clone(), !asked))
    }) else {
        tell(id, words);
        return;
    };
    let is = |list: &str| said.first().is_some_and(|w| crate::arrange::has(list, w));
    let few = said.len() <= 4;
    if yes_no && few && (is(YES) || is(NO)) {
        answer(id, usize::from(is(NO)));
        return;
    }
    let place = said.iter().find_map(|w| crate::tabs::place(w));
    let place = place
        .filter(|at| few && *at <= options.len())
        .map(|n| n - 1);
    let named = options.iter().position(|o| {
        let words = crate::arrange::words(o);
        few && !words.is_empty()
            && said
                .iter()
                .all(|w| words.contains(w) || crate::arrange::is_filler(w))
            && said.iter().any(|w| words.contains(w))
    });
    match named.or(place).filter(|_| !yes_no) {
        Some(at) => answer(id, at),
        None => {
            tell(id, words);
        }
    }
}

/// Chooses one of the options.
pub fn answer(id: u64, option: usize) {
    change(|b| {
        let Some(ask) = b.asks.get(&id).cloned() else {
            return;
        };
        let Some(chosen) = ask.options.get(option).cloned() else {
            return;
        };
        match ask.why {
            Why::Questions { .. } => settle_question(b, id, chosen),
            Why::Permission {
                request,
                input,
                family,
            } => {
                b.asks.remove(&id);
                let Some(worker) = b.workers.get_mut(&id) else {
                    return;
                };
                if option == 0 {
                    worker.allow(&request, &input);
                    b.granted.entry(id).or_default().extend(family);
                } else {
                    worker.deny(&request, "The person said no. Go on without it, or stop.");
                }
                if let Some(agent) = agent(b, id) {
                    agent.state = State::Working;
                }
            }
            Why::Skill(skill) => {
                b.asks.remove(&id);
                if option == 0 {
                    // Learned again: your instructions and what you let it do stay.
                    let mut skill = *skill;
                    if let Some(old) = b.saved.skill(&skill.id) {
                        skill.rules.clone_from(&old.rules);
                        (skill.mode, skill.on) = (old.mode, old.on);
                    }
                    b.saved.skills.retain(|s| s.id != skill.id);
                    b.saved.skills.push(skill);
                }
                over(b, id, State::Done, "");
                b.buzz = false;
                next_in_line(b);
            }
            Why::Window => {
                b.asks.remove(&id);
                over(b, id, State::Stopped, "");
                next_in_line(b);
                let title = agent(b, id).map(|a| a.title.clone()).unwrap_or_default();
                if option == 0 && !cfg!(test) {
                    // Apart: it asks the brain for things, and this has it taken.
                    let words = t!("brain.do_here", title = title);
                    std::thread::spawn(move || crate::orders::say(words));
                }
            }
            Why::Order => {}
        }
    });
}

/// Writes down an answer to a question, and sends them once they are all there.
fn settle_question(b: &mut Brain, id: u64, answer: String) {
    let Some(mut ask) = b.asks.remove(&id) else {
        return;
    };
    let Why::Questions {
        request,
        input,
        at,
        answers,
    } = &mut ask.why
    else {
        return;
    };
    answers.push(answer);
    *at += 1;
    if let Some((text, options)) = question(input, *at) {
        (ask.text, ask.options, ask.at, ask.since) = (text, options, 0, Instant::now());
        b.asks.insert(id, ask);
        return;
    }
    let mut input = input.clone();
    let questions = input["questions"].as_array().cloned().unwrap_or_default();
    let told: serde_json::Map<_, _> = questions
        .iter()
        .zip(answers)
        .filter_map(|(q, a)| Some((q["question"].as_str()?.to_string(), Value::from(a.as_str()))))
        .collect();
    input["answers"] = told.into();
    if let Some(worker) = b.workers.get_mut(&id) {
        worker.allow(request, &input);
    }
    if let Some(agent) = agent(b, id) {
        agent.state = State::Working;
    }
}

/// A question of Claude's and its options.
fn question(input: &Value, at: usize) -> Option<(String, Vec<String>)> {
    let question = input["questions"].get(at)?;
    let label = |o: &Value| Some(o["label"].as_str()?.to_string());
    let options = question["options"].as_array()?.iter().filter_map(label);
    Some((
        question["question"].as_str()?.to_string(),
        options.collect(),
    ))
}

// What the agents tell, from their threads.

fn began(id: u64, session: &str) {
    change(|b| {
        if let Some(agent) = agent(b, id) {
            agent.session = Some(session.to_string());
        }
    });
}

fn did(id: u64, step: String) {
    brain(|b| {
        if let Some(worker) = b.workers.get_mut(&id) {
            worker.unheard = None;
        }
        if let Some(agent) = agent(b, id)
            && agent.steps.last() != Some(&step)
        {
            agent.steps.push(step);
            let extra = agent.steps.len().saturating_sub(STEPS);
            agent.steps.drain(..extra);
        }
    });
    crate::pace::wake();
}

fn wants(id: u64, request: &str, tool: &str, input: &Value) {
    change(|b| {
        if tool == "AskUserQuestion"
            && let Some((text, options)) = question(input, 0)
        {
            let why = Why::Questions {
                request: request.into(),
                input: input.clone(),
                at: 0,
                answers: Vec::new(),
            };
            asks(b, id, text, options, why);
            return;
        }
        let Some(agent) = b.saved.agents.iter().find(|a| a.id == id) else {
            return;
        };
        let granted = b.granted.get(&id).map(Vec::as_slice).unwrap_or_default();
        let verdict = rules::judge(&b.saved, agent, granted, tool, input);
        let Some(worker) = b.workers.get_mut(&id) else {
            return;
        };
        match verdict {
            rules::Verdict::Yes => worker.allow(request, input),
            rules::Verdict::No(why) => worker.deny(request, why),
            rules::Verdict::Ask { text, family } => {
                let options = vec![t!("brain.yes").into(), t!("brain.no").into()];
                let why = Why::Permission {
                    request: request.into(),
                    input: input.clone(),
                    family,
                };
                asks(b, id, text, options, why);
            }
        }
    });
}

/// What an agent says when it would need your password.
const HANDS_BACK: &str = "NEEDS_PERSON:";

/// Its skills are not for agents from now on, and you are asked whether to do it in your window.
fn hand_back(b: &mut Brain, id: u64, why: &str) {
    over(b, id, State::Stopped, why);
    let Some(agent) = agent(b, id) else { return };
    agent.back = true;
    let used = agent.skills.clone();
    let text = t!("brain.hands_back", why = agent.said);
    for skill in &mut b.saved.skills {
        skill.needs_you |= !skill.is_first() && used.contains(&skill.id);
    }
    let options = vec![t!("brain.yes_here").into(), t!("brain.no").into()];
    asks(b, id, text, options, Why::Window);
}

fn ended(id: u64, run: u64, went: Result<&str, &str>) {
    change(|b| {
        // Something you said as it was ending: it goes on with that.
        let missed = b.workers.get(&id).filter(|w| w.run == run && went.is_ok());
        if let Some(words) = missed.and_then(|w| w.unheard.clone()) {
            b.workers.remove(&id);
            if let Some(agent) = agent(b, id) {
                (agent.state, agent.next) = (State::Queued, words);
            }
            next_in_line(b);
            return;
        }
        // Stopped by you, or already going on with something else: these last words do not count.
        if b.workers.get(&id).is_none_or(|w| w.run != run) {
            return;
        }
        let learned = agent(b, id).and_then(|a| a.learns.clone());
        match went {
            Ok(said) => {
                let skill = learned.as_ref().map(|app| skills::learned(app, said));
                let lacks = skill.as_ref().and_then(|s| skills::missing(s.as_ref()));
                if let Some(lacks) = lacks
                    && let Some(agent) = agent(b, id).filter(|a| !a.again)
                {
                    agent.again = true;
                    (agent.state, agent.next) = (State::Queued, lacks.into());
                    b.workers.remove(&id);
                    next_in_line(b);
                    return;
                }
                let skill = skill.flatten();
                if let Some((_, why)) = said.split_once(HANDS_BACK) {
                    hand_back(b, id, why.trim());
                    next_in_line(b);
                    return;
                }
                over(b, id, State::Done, said);
                if let Some(skill) = skill {
                    if let Some(agent) = agent(b, id) {
                        agent.said.clone_from(&skill.about);
                    }
                    let ways = match (skill.window.is_empty(), skill.guide.is_empty()) {
                        (false, false) => t!("brain.learned_both"),
                        (false, true) => t!("brain.learned_window"),
                        _ => t!("brain.learned_behind"),
                    };
                    let text = t!(
                        "brain.learned",
                        app = skill.name,
                        about = skill.about,
                        ways = ways
                    );
                    let options = vec![t!("brain.add").into(), t!("brain.no").into()];
                    asks(b, id, text, options, Why::Skill(Box::new(skill)));
                }
            }
            Err("") => over(b, id, State::Failed, t!("brain.broke")),
            Err(why) => over(b, id, State::Failed, why),
        }
        next_in_line(b);
    });
}

// Memory and skills.

/// Remembers something. What looks like a password is not kept.
pub fn remember(about: About, text: &str) -> bool {
    let text = cut(&text.replace('\n', " "), NOTE);
    if text.is_empty() || rules::is_secret(&text) {
        return false;
    }
    change(|b| {
        let same = |n: &Note| crate::arrange::words(&n.text) == crate::arrange::words(&text);
        b.saved.notes.retain(|n| !same(n));
        let id = b.saved.id();
        b.saved.notes.push(Note { id, about, text });
        let extra = b.saved.notes.len().saturating_sub(NOTES);
        b.saved.notes.drain(..extra);
    });
    true
}

pub fn forget(id: u64) {
    change(|b| b.saved.notes.retain(|n| n.id != id));
}

/// Changes a skill, or takes one of yours away.
pub fn set_skill(skill: Skill) {
    change(|b| {
        if let Some(old) = b.saved.skills.iter_mut().find(|s| s.id == skill.id) {
            *old = skill;
        }
    });
}

pub fn drop_skill(id: &str) {
    change(|b| b.saved.skills.retain(|s| s.id != id || s.is_first()));
}

/// Adds one that this computer's Claude already has.
pub fn bring(skill: Skill) {
    change(|b| {
        b.saved.skills.retain(|s| s.id != skill.id);
        b.saved.skills.push(skill);
    });
}

pub fn set_most(most: usize) {
    change(|b| {
        b.saved.most = most.clamp(1, 6);
        next_in_line(b);
    });
}

pub fn set_private(words: Vec<String>) {
    change(|b| b.saved.private = words);
}

/// What Claude is told of all this, to choose from.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn told() -> String {
    use std::fmt::Write as _;
    let view = view();
    let mut out = String::from("Skills of the agents:\n");
    let skills = view.saved.skills.iter().filter(|s| s.on && !s.is_own());
    let (theirs, yours): (Vec<_>, Vec<_>) = skills.partition(|s| s.for_agents());
    for skill in theirs {
        let _ = writeln!(out, "- {}: {} ({})", skill.id, skill.name(), skill.about());
    }
    if !yours.is_empty() {
        out.push_str("Apps that only you can use, in their window:\n");
        for skill in yours {
            let _ = writeln!(out, "- {} ({})", skill.name(), skill.about());
        }
    }
    let agents = view.agents();
    if !agents.is_empty() {
        out.push_str("Agents:\n");
        for agent in agents.iter().take(8) {
            let said = match agent.state {
                State::Asks => view.asks.get(&agent.id).map(|a| a.text.as_str()),
                State::Working => agent.steps.last().map(String::as_str),
                _ => Some(agent.said.as_str()),
            };
            let said = cut(said.unwrap_or_default(), 200).replace('\n', " ");
            let state = format!("{:?}", agent.state).to_lowercase();
            let _ = writeln!(out, "- {} «{}» {state}: {said}", agent.id, agent.title);
            if agent.back {
                let task = cut(&agent.task, 3000).replace('\n', " ");
                let _ = writeln!(
                    out,
                    "  It gave this back, to be done by you in the window: {task}"
                );
            }
        }
    }
    out.push_str(&remembered(&view.saved));
    out
}

fn remembered(saved: &Saved) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    if !saved.notes.is_empty() {
        out.push_str("What you remember of the person:\n");
        for note in &saved.notes {
            let _ = writeln!(out, "- {} {}", note.id, note.text);
        }
    }
    out
}

/// Whether an app or a page in front is one nobody may look at.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn is_private(text: &str) -> bool {
    brain(|b| b.saved.is_private(text))
}

/// The skill you taught of what is in front: an app, or the page of this site.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn in_front(app: &str, site: Option<&str>) -> Option<Skill> {
    brain(|b| skills::in_front(&b.saved, app, site).cloned())
}

/// Whether an agent may be sent with these skills; if not, why.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn may_send(wanted: &[String], front: Option<&Skill>, said: &str) -> Result<(), String> {
    brain(|b| skills::may_send(&b.saved, wanted, front, said))
}

/// The agents of a demo, with nothing behind them.
pub fn sample(kind: &str) {
    SAMPLE.store(true, Ordering::Relaxed);
    *lock() = Some(skills::sample(kind));
}

#[cfg(test)]
mod tests;
