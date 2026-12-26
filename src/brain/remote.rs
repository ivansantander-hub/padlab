//! The brain's part of the panel: which agent is chosen, and what each button does. It only
//! decides; [`super`] does it and `brain_view` draws it.

use super::{State, View};
use crate::history::Line;
use crate::input::Control;
use crate::page::{Page, Thing};
use crate::panel::{Chat, Keys};

#[derive(Clone, Debug, Default)]
pub struct Remote {
    /// The chosen agent, which may have gone.
    pub id: Option<u64>,
    /// It is open.
    pub open: bool,
    /// The option chosen of what it asks.
    pub at: usize,
    /// What the open one answered, read as a conversation is.
    pub answer: Option<Chat>,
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Stay,
    /// Out of the brain.
    Leave,
    /// Listen for a task, or for something for this agent.
    Listen(Option<u64>),
    Do(Command),
    /// A link, code or file of the answer.
    Use(Thing),
    Copy(String),
}

impl Remote {
    /// The chosen row.
    pub fn row(&self, view: &View) -> usize {
        let list = view.agents();
        let at = list.iter().position(|a| Some(a.id) == self.id);
        at.unwrap_or_default()
    }

    /// Puts the focus on a row, as drawn.
    pub fn choose(&mut self, view: &View, row: usize) {
        if self.open {
            self.at = row;
        } else {
            self.id = view.agents().get(row).map(|a| a.id);
        }
    }

    /// Keeps at hand what the open agent answered, from its start.
    pub fn read(&mut self, view: &View) {
        let agent = view.agents().into_iter().find(|a| Some(a.id) == self.id);
        let over = |a: &&super::Agent| a.state.is_over() && !a.said.is_empty();
        let Some(agent) = agent.filter(|_| self.open).filter(over) else {
            self.answer = None;
            return;
        };
        let id = format!("{}-{}", agent.id, agent.ended.unwrap_or_default());
        if self.answer.as_ref().is_some_and(|c| c.id == id) {
            return;
        }
        let mut lines = vec![Line::Claude(agent.said.clone())];
        if !agent.steps.is_empty() {
            lines.push(Line::Work(agent.steps.join(" · ")));
        }
        self.answer = Some(Chat::of_answer(id, Page::new(lines, None)));
    }

    pub fn input(&mut self, view: &View, keys: &Keys) -> Outcome {
        let outcome = self.act(view, keys);
        self.read(view);
        outcome
    }

    fn act(&mut self, view: &View, keys: &Keys) -> Outcome {
        let on = |control: Control| keys.pressed.contains(&control);
        let list = view.agents();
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
        if let Some(chat) = &mut self.answer {
            chat.point(keys.mouse);
            chat.scroll_by(keys.moved);
            let side = i32::from(on(Control::Right)) - i32::from(on(Control::Left));
            if side != 0 {
                chat.step(side);
            }
            if keys.layer && on(Control::Y) {
                let whole = || chat.page.as_ref()?.answer().map(String::from);
                return match chat.thing() {
                    Some(thing @ Thing::Code(_)) => Outcome::Use(thing.clone()),
                    Some(Thing::Link(link)) => Outcome::Copy(link.clone()),
                    _ => whole().map_or(Outcome::Stay, Outcome::Copy),
                };
            }
            let clicks = keys.rt && !keys.layer && chat.pointed;
            if (on(Control::A) || clicks)
                && let Some(thing) = chat.thing()
            {
                return Outcome::Use(thing.clone());
            }
            if on(Control::B) && chat.focus.take().is_some() {
                return Outcome::Stay;
            }
        }
        if on(Control::B) {
            self.open = false;
        } else if on(Control::Y) {
            return Outcome::Listen(Some(id));
        } else if let Some(ask) = view.asks.get(&id) {
            let last = ask.options.len().saturating_sub(1);
            self.at = self.at.saturating_add_signed(keys.moved as isize).min(last);
            if on(Control::A) {
                return Outcome::Do(Command::Answer(id, std::mem::take(&mut self.at)));
            }
        } else if on(Control::A) && matches!(agent.state, State::Stopped | State::Failed) {
            return Outcome::Do(Command::GoOn(id));
        }
        Outcome::Stay
    }
}
