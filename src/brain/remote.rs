//! The brain's part of the panel: which agent is chosen, and what each button does. It only
//! decides; [`super`] does it and `brain_view` draws it.

use std::time::Instant;

use super::{State, VOICE, View};
use crate::history::Line;
use crate::input::Control;
use crate::page::Page;
use crate::panel::{Chat, Keys, Task, copy};

#[derive(Clone, Debug, Default)]
pub struct Remote {
    /// The chosen agent, which may have gone.
    pub id: Option<u64>,
    /// It is open.
    pub open: bool,
    /// The option chosen of what it asks.
    pub at: usize,
    /// The conversation of the open one.
    pub chat: Option<Chat>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Start(String),
    Tell(u64, String),
    Answer(u64, usize),
    GoOn(u64),
    Stop(u64),
    Dismiss(u64),
}

impl Command {
    pub fn run(self) {
        match self {
            // The conversation with X is not an agent: it does it here, now.
            Self::Tell(VOICE, words) => crate::orders::say(words),
            Self::Answer(VOICE, option) => crate::orders::answer(option == 0),
            Self::GoOn(VOICE) => crate::orders::say(t!("orders.go_ahead").into()),
            Self::Start(words) => {
                let title: String = words.chars().take(48).collect();
                let skills = super::view().saved.skills;
                let skills: Vec<_> = skills.into_iter().filter(|s| s.on).map(|s| s.id).collect();
                super::start(&title, &words, &skills);
            }
            Self::Tell(id, words) => super::reply(id, &words),
            Self::Answer(id, option) => super::answer(id, option),
            Self::GoOn(id) => super::go_on(id),
            Self::Stop(id) => super::stop(id),
            Self::Dismiss(id) => super::dismiss(id),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Stay,
    /// Out of the brain.
    Leave,
    /// Listen for a task, or for something for this agent.
    Listen(Option<u64>),
    Do(Command),
    /// Take its conversation to a space.
    Move(u64),
    /// What a link, a piece of code or a file of the conversation needs.
    Use(Box<Task>),
}

impl Remote {
    /// The chosen row.
    pub fn row(&self, view: &View) -> usize {
        let list = view.rows();
        let at = list.iter().position(|a| Some(a.id) == self.id);
        at.unwrap_or_default()
    }

    /// Puts the focus on a row, as drawn.
    pub fn choose(&mut self, view: &View, row: usize) {
        if self.open {
            self.at = row;
        } else {
            self.id = view.rows().get(row).map(|a| a.id);
        }
    }

    /// Keeps at hand the conversation of the open agent. Until its file is read, what is known.
    pub fn read(&mut self, view: &View) {
        let agent = view.rows().into_iter().find(|a| Some(a.id) == self.id);
        let Some(agent) = agent.filter(|_| self.open) else {
            self.chat = None;
            return;
        };
        let id = agent.id.to_string();
        let chat = self.chat.take().filter(|c| c.id == id);
        let mut chat = chat.unwrap_or_else(|| Chat::of_brain(id));
        if agent.id == VOICE {
            if let Some((known, page)) = crate::conversation::page(chat.read) {
                chat.read = known;
                chat.set_page(page);
            }
            self.chat = Some(chat);
            return;
        }
        let known = agent.steps.len() as u64 * 16 + agent.state as u64 + 1;
        if chat.file.is_none() && chat.read != known {
            let mut lines = vec![Line::You(agent.task.clone())];
            if !agent.steps.is_empty() {
                lines.push(Line::Work(crate::conversation::steps_told(
                    &agent.steps.iter().map(String::as_str).collect::<Vec<_>>(),
                )));
            }
            if !agent.said.is_empty() {
                lines.push(Line::Claude(agent.said.clone()));
            }
            chat.read = known;
            chat.set_page(Page::new(lines, None));
        }
        self.chat = Some(chat);
    }

    pub fn input(&mut self, view: &View, keys: &Keys) -> Outcome {
        let outcome = self.act(view, keys);
        self.read(view);
        outcome
    }

    fn act(&mut self, view: &View, keys: &Keys) -> Outcome {
        let on = |control: Control| keys.pressed.contains(&control);
        let list = view.rows();
        let row = self.row(view);
        let Some(agent) = list.get(row) else {
            self.open = false;
            return if on(Control::B) {
                Outcome::Leave
            } else if on(Control::A) || on(Control::Y) {
                Outcome::Listen(None)
            } else {
                Outcome::Stay
            };
        };
        if self.open && self.id != Some(agent.id) {
            // It has gone.
            self.open = false;
        }
        self.id = Some(agent.id);
        let id = agent.id;
        if keys.layer && on(Control::Menu) {
            return Outcome::Move(id);
        }
        // As everywhere else, X talks to it.
        if on(Control::X) && id == VOICE {
            return Outcome::Listen(Some(id));
        }
        if on(Control::X) {
            return Outcome::Do(if agent.state.is_over() {
                Command::Dismiss(id)
            } else {
                Command::Stop(id)
            });
        }
        if !self.open {
            if on(Control::B) {
                return Outcome::Leave;
            }
            if on(Control::Y) {
                return Outcome::Listen(None);
            }
            if on(Control::A) {
                (self.open, self.at) = (true, 0);
            } else if keys.moved != 0 {
                let to = row.saturating_add_signed(keys.moved as isize);
                self.id = list.get(to.min(list.len() - 1)).map(|a| a.id);
            }
            return Outcome::Stay;
        }
        let side = i32::from(on(Control::Right)) - i32::from(on(Control::Left));
        let ask = view.asks.get(&id);
        if let Some(chat) = &mut self.chat {
            chat.point(keys.mouse);
            chat.scroll_by(keys.moved);
            if side != 0 && ask.is_none() {
                chat.step(side);
            }
            if keys.layer && on(Control::Y) {
                let whole = || chat.page.as_ref()?.answer().map(String::from);
                let task = chat.thing().map(copy).or_else(|| whole().map(Task::Copy));
                return task.map_or(Outcome::Stay, |t| Outcome::Use(Box::new(t)));
            }
            let clicks = keys.rt && !keys.layer && chat.pointed;
            if (on(Control::A) || clicks)
                && let Some(thing) = chat.thing().cloned()
            {
                let task = chat.act(thing, Instant::now());
                return task.map_or(Outcome::Stay, |t| Outcome::Use(Box::new(t)));
            }
            if on(Control::B) && chat.focus.take().is_some() {
                return Outcome::Stay;
            }
        }
        if on(Control::B) {
            self.open = false;
        } else if on(Control::Y) {
            return Outcome::Listen(Some(id));
        } else if let Some(ask) = ask {
            let last = ask.options.len().saturating_sub(1);
            self.at = self.at.saturating_add_signed(side as isize).min(last);
            if on(Control::A) {
                return Outcome::Do(Command::Answer(id, std::mem::take(&mut self.at)));
            }
        } else if on(Control::A) && matches!(agent.state, State::Stopped | State::Failed) {
            return Outcome::Do(Command::GoOn(id));
        }
        Outcome::Stay
    }
}
