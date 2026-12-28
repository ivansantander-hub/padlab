//! The conversation with X: what you said, what was done step by step and what it answered. It is
//! read over the bar at the bottom of the screen, and in the panel. It never leaves the computer.

// It feeds the macOS backend; elsewhere it only builds.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::history::Line;
use crate::page::Page;
use crate::panel::Chat;

/// What is kept: this many phrases, and this many steps of each.
const TURNS: usize = 30;
const STEPS: usize = 150;

/// How something you said ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    #[default]
    Going,
    Done,
    /// It waits for something of yours to go on.
    Needs,
    /// It could not, or was left half done.
    Failed,
    /// You stopped it, or said no.
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    You(String),
    Did(String),
}

/// Something you said, with what came of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Turn {
    /// What was done, and what you added meanwhile.
    pub parts: Vec<Part>,
    pub answer: String,
    pub how: How,
    /// Unix milliseconds.
    pub at: i64,
    pub ended: i64,
}

impl Turn {
    /// The phrase it began with.
    pub fn words(&self) -> &str {
        self.said().first().copied().unwrap_or_default()
    }

    /// All that you said, with what you added meanwhile.
    pub fn said(&self) -> Vec<&str> {
        let you = self.parts.iter().filter_map(|p| match p {
            Part::You(words) => Some(words.as_str()),
            Part::Did(_) => None,
        });
        you.collect()
    }

    pub fn steps(&self) -> Vec<&str> {
        let did = self.parts.iter().filter_map(|p| match p {
            Part::Did(step) => Some(step.as_str()),
            Part::You(_) => None,
        });
        did.collect()
    }

    fn lines(&self, lines: &mut Vec<Line>) {
        let mut did: Vec<&str> = Vec::new();
        for part in &self.parts {
            match part {
                Part::Did(step) => did.push(step),
                Part::You(words) => {
                    if !did.is_empty() {
                        lines.push(Line::Work(std::mem::take(&mut did).join(" · ")));
                    }
                    lines.push(Line::You(words.clone()));
                }
            }
        }
        if !did.is_empty() {
            lines.push(Line::Work(did.join(" · ")));
        }
        if !self.answer.is_empty() {
            lines.push(Line::Claude(self.answer.clone()));
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Conversation {
    turns: Vec<Turn>,
    /// Goes up with each change.
    version: u64,
    /// Over the bar, once it is opened.
    open: Option<Chat>,
}

impl Conversation {
    /// The one kept from last time. What was being done then is not any more.
    fn of(turns: Vec<Turn>) -> Self {
        let mut talk = Self {
            turns,
            ..Self::default()
        };
        for turn in talk.turns.iter_mut().filter(|t| t.how == How::Going) {
            turn.how = How::Stopped;
        }
        talk
    }

    fn going(&mut self) -> Option<&mut Turn> {
        self.turns.last_mut().filter(|t| t.how == How::Going)
    }

    fn begin(&mut self, words: &str, now: i64) {
        if let Some(turn) = self.going() {
            (turn.how, turn.ended) = (How::Stopped, now);
        }
        self.turns.push(Turn {
            parts: vec![Part::You(words.trim().to_string())],
            at: now,
            ..Turn::default()
        });
        let extra = self.turns.len().saturating_sub(TURNS);
        self.turns.drain(..extra);
        self.version += 1;
    }

    fn add(&mut self, part: Part) {
        let Some(turn) = self.going() else { return };
        if turn.parts.last() == Some(&part) || turn.parts.len() >= STEPS {
            return;
        }
        turn.parts.push(part);
        self.version += 1;
    }

    fn end(&mut self, words: &str, how: How, answer: &str, now: i64) {
        // What could not even begin.
        if self.going().is_none() {
            if words.trim().is_empty() {
                return;
            }
            self.begin(words, now);
        }
        if let Some(turn) = self.going() {
            answer.clone_into(&mut turn.answer);
            (turn.how, turn.ended) = (how, now);
        }
        self.version += 1;
    }

    fn page(&self) -> Page {
        let mut lines = Vec::new();
        for turn in &self.turns {
            turn.lines(&mut lines);
        }
        Page::new(lines, None)
    }

    /// The one over the bar, with what was said since.
    fn shown(&mut self) -> Option<Chat> {
        let known = self.version + 1;
        let read = self.open.as_ref()?.read;
        let page = (read != known).then(|| self.page());
        let chat = self.open.as_mut()?;
        if let Some(page) = page {
            chat.read = known;
            chat.set_page(page);
        }
        Some(chat.clone())
    }
}

static TALK: Mutex<Option<Conversation>> = Mutex::new(None);

fn talk<T>(with: impl FnOnce(&mut Conversation) -> T) -> T {
    let mut talk = TALK.lock().unwrap_or_else(PoisonError::into_inner);
    with(talk.get_or_insert_with(|| Conversation::of(load())))
}

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Something new was said.
pub fn begin(words: &str) {
    talk(|t| t.begin(words, now()));
}

/// Said while the last one is still being done.
pub fn add(words: &str) {
    talk(|t| t.add(Part::You(words.trim().to_string())));
}

pub fn did(step: &str) {
    talk(|t| t.add(Part::Did(step.to_string())));
}

pub fn end(words: &str, how: How, answer: &str) {
    let turns = talk(|t| {
        t.end(words, how, answer, now());
        t.turns.clone()
    });
    save(&turns);
}

/// The last ones, the newest first, without the one being done.
pub fn before(count: usize) -> Vec<Turn> {
    let over = |t: &&Turn| t.how != How::Going;
    talk(|t| {
        let last = t.turns.iter().rev().filter(over).take(count);
        last.cloned().collect()
    })
}

/// The last thing you said, whatever became of it.
pub fn last() -> Option<Turn> {
    talk(|t| t.turns.last().cloned())
}

/// The whole conversation, and a number that changes with it.
pub fn page(known: u64) -> Option<(u64, Page)> {
    talk(|t| (t.version + 1 != known).then(|| (t.version + 1, t.page())))
}

// Over the bar.

pub fn open() {
    talk(|t| {
        t.open.get_or_insert_with(Chat::default);
    });
    crate::pace::wake();
}

pub fn close() {
    if talk(|t| t.open.take()).is_some() {
        crate::pace::wake();
    }
}

pub fn is_open() -> bool {
    talk(|t| t.open.is_some())
}

pub fn shown() -> Option<Chat> {
    talk(Conversation::shown)
}

pub fn scroll(steps: i32) {
    talk(|t| {
        if let Some(chat) = &mut t.open {
            chat.scroll_by(steps);
        }
    });
    crate::pace::wake();
}

// What is kept.

/// What is shown is a sample.
static SAMPLE: AtomicBool = AtomicBool::new(false);

fn path() -> Option<PathBuf> {
    // The tests and the samples leave the real one alone.
    if cfg!(test) || SAMPLE.load(Ordering::Relaxed) {
        return None;
    }
    crate::controller::settings_dir().map(|d| d.join("conversation.json"))
}

fn load() -> Vec<Turn> {
    let text = path().and_then(|p| std::fs::read_to_string(p).ok());
    text.and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn write(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let fresh = path.with_extension("new");
    let mut options = std::fs::OpenOptions::new();
    options.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(&fresh)?.write_all(text.as_bytes())?;
    std::fs::rename(fresh, path)
}

fn save(turns: &[Turn]) {
    let text = serde_json::to_string(turns).ok();
    if let (Some(path), Some(text)) = (path(), text) {
        let _ = write(&path, &text);
    }
}

pub fn erase() -> std::io::Result<()> {
    talk(|t| *t = Conversation::default());
    match path().map(std::fs::remove_file) {
        Some(Err(why)) if why.kind() != std::io::ErrorKind::NotFound => Err(why),
        _ => Ok(()),
    }
}

/// One for `--demo` and the previews.
pub fn sample() {
    SAMPLE.store(true, Ordering::Relaxed);
    let you = |words: &str| Part::You(words.into());
    let did = |step: &str| Part::Did(step.into());
    let ago = |minutes: i64| now() - minutes * 60_000;
    let turn = |minutes, parts, answer: &str, how| Turn {
        parts,
        answer: answer.into(),
        how,
        at: ago(minutes),
        ended: ago(minutes),
    };
    let turns = vec![
        turn(
            9,
            vec![you(t!("orders.example_many"))],
            t!("orders.sample_many"),
            How::Done,
        ),
        turn(
            2,
            vec![
                you(t!("orders.sample_mail")),
                did(&t!("orders.does_tab", name = t!("orders.sample_tab"))),
                did(&t!("orders.does_press", name = t!("orders.sample_button"))),
                did(t!("orders.does_write")),
            ],
            t!("orders.sample_needs"),
            How::Needs,
        ),
    ];
    talk(|t| {
        t.turns = turns;
        t.version += 1;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phrase_keeps_its_steps_what_you_added_and_the_answer() {
        let mut talk = Conversation::default();
        talk.begin(" Escribe a Ana ", 1);
        for step in ["Voy a «Correo»", "Voy a «Correo»", "Escribo"] {
            talk.add(Part::Did(step.into()));
        }
        talk.add(Part::You("No, a Luis".into()));
        talk.add(Part::Did("Escribo a Luis".into()));
        talk.end("Escribe a Ana", How::Needs, "¿A qué hora?", 9);
        let turn = &talk.turns[0];
        assert_eq!((turn.words(), turn.how), ("Escribe a Ana", How::Needs));
        assert_eq!(
            turn.steps(),
            ["Voy a «Correo»", "Escribo", "Escribo a Luis"]
        );
        let mut lines = Vec::new();
        turn.lines(&mut lines);
        let expected = [
            Line::You("Escribe a Ana".into()),
            Line::Work("Voy a «Correo» · Escribo".into()),
            Line::You("No, a Luis".into()),
            Line::Work("Escribo a Luis".into()),
            Line::Claude("¿A qué hora?".into()),
        ];
        assert_eq!(lines, expected);
        // Once it ended nothing is added to it.
        talk.add(Part::Did("Tarde".into()));
        assert_eq!(talk.turns[0].parts.len(), 5);
    }

    #[test]
    fn what_was_not_heard_leaves_nothing_and_only_the_last_ones_are_kept() {
        let mut talk = Conversation::default();
        talk.end("", How::Failed, "No oí nada.", 1);
        assert!(talk.turns.is_empty());
        talk.end("Cierra Firefox", How::Failed, "No lo conozco", 1);
        assert_eq!(talk.turns.len(), 1);
        for at in 0..40 {
            talk.begin("Otra", at);
            talk.end("Otra", How::Done, "Listo", at);
        }
        assert_eq!(talk.turns.len(), TURNS);
    }

    #[test]
    fn what_was_half_done_when_it_closed_is_over() {
        let mut talk = Conversation::default();
        talk.begin("Busca vuelos", 1);
        let text = serde_json::to_string(&talk.turns).expect("it is written");
        let read = Conversation::of(serde_json::from_str(&text).expect("it is read"));
        assert_eq!(read.turns[0].how, How::Stopped);
        assert_eq!(read.turns[0].words(), "Busca vuelos");
    }

    #[test]
    fn the_open_one_follows_what_is_said() {
        let mut talk = Conversation::default();
        assert!(talk.shown().is_none());
        talk.begin("Hola", 1);
        talk.open = Some(Chat::default());
        let first = talk.shown().and_then(|c| c.page).expect("it has a page");
        assert_eq!(first.lines.len(), 1);
        talk.end("Hola", How::Done, "Hola, ¿qué hago?", 2);
        let next = talk.shown().and_then(|c| c.page).expect("it has a page");
        assert_eq!(next.lines.len(), 2);
    }
}
