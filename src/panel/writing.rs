//! Writing with the keyboard in the panel: who it is for, and what is done with it. It goes to
//! whoever Y would talk to, and Tab changes it.

use super::{Purpose, Screen, State, Task, To, View, Voice};
use crate::agents::Start;
use crate::floating::Spot;
use crate::input::Control;
use crate::panel::Keys;
use crate::sessions::{Board, Leave};
use crate::talk::Phase;
use crate::typing::{self, Event};

/// Who what is written is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Aim {
    /// An open conversation.
    Session(String),
    /// A new agent, or one that goes on with a past conversation.
    Start(Start),
    Words(Purpose),
    /// The Mac, as what is said with X.
    Order,
}

impl Aim {
    /// Its name among the drafts.
    pub fn key(&self) -> String {
        match self {
            Self::Session(id) => id.clone(),
            Self::Start(start) => format!(
                "start:{}:{}",
                start.folder.display(),
                start.resume.as_deref().unwrap_or_default()
            ),
            Self::Words(purpose) => format!("{purpose:?}"),
            Self::Order => "order".into(),
        }
    }
}

impl Screen {
    /// Who can be written to from here, first the one that Y would talk to.
    pub fn aims(&self, board: &Board) -> Vec<Aim> {
        let reads = |c: &super::Chat| c.viewer.is_some() || c.reader.is_some();
        let busy = self.hidden || self.zone.is_some() || self.menu.is_some();
        if busy || self.sheet.is_some() || self.showing().is_some_and(reads) {
            return Vec::new();
        }
        if let Some(voice) = &self.voice {
            return self.said_to(voice).into_iter().collect();
        }
        let mut aims: Vec<Aim> = self.held.iter().cloned().collect();
        let mut offer = |aim: Option<Aim>| {
            if let Some(aim) = aim.filter(|a| !aims.contains(a)) {
                aims.push(aim);
            }
        };
        let here = |id: &String| board.get(id).is_some_and(|s| s.job.is_some());
        let going_on = |past: &crate::history::Past| {
            Aim::Start(Start {
                config: past.config.clone(),
                folder: past.folder.clone(),
                resume: Some(past.id.clone()),
            })
        };
        offer(match (&self.chat, self.view) {
            (Some(chat), _) => match &chat.past {
                Some(past) => Some(going_on(past)),
                None => Some(&chat.id)
                    .filter(|id| here(id))
                    .cloned()
                    .map(Aim::Session),
            },
            (None, View::Open) => {
                let id = self.list.order.get(self.list.selected);
                id.filter(|id| here(id)).cloned().map(Aim::Session)
            }
            (None, View::History) => Some(Aim::Words(Purpose::Search)),
            (None, View::New) => self.folders.get(self.folder).and_then(|folder| {
                Some(Aim::Start(Start {
                    config: self.accounts.get(folder.account)?.config.clone(),
                    folder: folder.path.clone(),
                    resume: None,
                }))
            }),
            (None, View::Brain) => {
                let agent = self.agents.id.filter(|_| self.agents.open);
                Some(Aim::Words(Purpose::Agent(agent)))
            }
            (None, View::Tv) => crate::tv::state()
                .paired
                .then_some(Aim::Words(Purpose::Watch)),
            (None, View::Browse) => None,
        });
        if self.chat.is_none() && self.view == View::History {
            let list = self.shown_past(board);
            offer(list.get(self.past_selected).map(|p| going_on(p)));
        }
        offer(self.orders.then_some(Aim::Order));
        offer(self.brain.then_some(Aim::Words(Purpose::Agent(None))));
        offer(Some(Aim::Words(Purpose::Search)));
        aims
    }

    /// Who the voice is for, when what it wrote down can be corrected with the keyboard.
    fn said_to(&self, voice: &Voice) -> Option<Aim> {
        if voice.taken || voice.back {
            return None;
        }
        match voice.talk.view().phase {
            Phase::Opening
            | Phase::Listening
            | Phase::Transcribing
            | Phase::Ready
            | Phase::Silent => {}
            _ => return None,
        }
        Some(match &voice.to {
            To::Session => Aim::Session(self.list.order.get(self.list.selected)?.clone()),
            To::Agent(start) => Aim::Start(start.clone()),
            To::Words(purpose) => Aim::Words(purpose.clone()),
            To::Draft(aim) => aim.clone(),
        })
    }

    pub fn aim(&self, board: &Board) -> Option<Aim> {
        let aims = self.aims(board);
        let at = self.aimed.checked_rem(aims.len())?;
        aims.into_iter().nth(at)
    }

    /// Writes the next words said in what is being written.
    pub fn adds(&self) -> Option<&Voice> {
        self.voice.as_ref().filter(|v| matches!(v.to, To::Draft(_)))
    }

    /// The voice, when it is not for what is being written.
    pub fn talks(&self) -> bool {
        self.voice.is_some() && self.adds().is_none()
    }

    /// Takes the keyboard. `order`: to tell the Mac something.
    pub fn take_keyboard(&mut self, board: &Board, order: bool) {
        // What was being said goes on in writing.
        if self.talks()
            && let Some(voice) = &self.voice
        {
            let Some(aim) = self.said_to(voice) else {
                return;
            };
            typing::add(&aim.key(), &voice.talk.view().text);
            (self.voice, self.held, self.aimed) = (None, Some(aim), 0);
        }
        if order && let Some(at) = self.aims(board).iter().position(|a| *a == Aim::Order) {
            self.aimed = at;
        }
        self.keyboard = true;
    }

    fn drop_keyboard(&mut self) {
        (self.keyboard, self.held, self.aimed) = (false, None, 0);
    }

    /// What the keyboard says. Returns how to leave the panel, if so.
    pub fn typed(&mut self, event: Event, board: &mut Board) -> Option<Leave> {
        match event {
            Event::Start => self.take_keyboard(board, false),
            Event::Send => return self.send_written(board),
            Event::Next => {
                let aims = self.aims(board);
                let from = self.aimed.checked_rem(aims.len())?;
                self.aimed = (from + 1) % aims.len();
                // What was written goes along.
                let (from, to) = (aims[from].key(), aims[self.aimed].key());
                if from != to && typing::text(&to).is_empty() {
                    typing::set(&to, typing::text(&from));
                    typing::set(&from, String::new());
                }
            }
            Event::Leave | Event::Lost => self.drop_keyboard(),
            Event::Call | Event::Press(_) | Event::Click(_) => {}
        }
        None
    }

    fn send_written(&mut self, board: &mut Board) -> Option<Leave> {
        let aim = self.aim(board)?;
        let key = aim.key();
        let waits = self.sending || self.starting || self.voice.is_some();
        if waits || typing::text(&key).trim().is_empty() {
            return None;
        }
        let words = typing::send(&key).trim().to_string();
        (self.held, self.aimed) = (None, 0);
        match aim {
            Aim::Session(id) => {
                // What it asks is set aside, so it listens.
                self.list.speak(board);
                let shot = self.shot.take();
                let shot = shot.map(|s| format!("{} ", s.file.to_string_lossy()));
                self.sending = true;
                let words = shot.unwrap_or_default() + &words;
                self.tasks.push(Task::Type(id, words));
            }
            Aim::Start(start) => {
                self.starting = true;
                self.tasks.push(Task::Start(start, words));
            }
            Aim::Words(purpose) => self.use_words(purpose, &words),
            Aim::Order => {
                self.tasks.push(Task::Order(words, self.brain));
                return Some(Leave::Close);
            }
        }
        None
    }

    /// The buttons of the pad while something is written: A sends it, X erases a word, Y adds what
    /// you say and B leaves it for later. Returns whether they were for that.
    pub(super) fn writing_input(&mut self, board: &mut Board, keys: Keys) -> Option<Option<Leave>> {
        if !self.keyboard || keys.keyboard || self.voice.is_some() || self.menu.is_some() {
            return None;
        }
        let on = |control: Control| keys.pressed.contains(&control);
        let aim = self.aim(board)?;
        if on(Control::B) {
            self.drop_keyboard();
            return Some(None);
        }
        let key = aim.key();
        if typing::text(&key).is_empty() || keys.layer || keys.click.is_some() {
            return None;
        }
        if on(Control::A) {
            return Some(self.send_written(board));
        }
        if on(Control::X) {
            typing::erase_word(&key);
        } else if on(Control::Y) {
            self.dictate_into(aim);
        } else if keys.moved == 0 {
            return None;
        } else if let Some(chat) = &mut self.chat {
            chat.scroll_by(keys.moved);
        }
        // A list stays where it is: another row would have another text.
        Some(None)
    }

    fn dictate_into(&mut self, aim: Aim) {
        let account = self.accounts.first().map(|a| a.config.clone());
        let folder = crate::controller::settings_dir().map(|d| d.join("dictation"));
        if let (Some(config), Some(folder)) = (account, folder) {
            let _ = std::fs::create_dir_all(&folder);
            self.listen(To::Draft(aim), &config, &folder);
        }
    }

    /// What was said is added to what is written, once it is final.
    pub(super) fn add_said(&mut self) {
        let Some(Voice {
            talk,
            to: To::Draft(aim),
            ..
        }) = &self.voice
        else {
            return;
        };
        let view = talk.view();
        if matches!(view.phase, Phase::Ready | Phase::Sent) && !view.text.is_empty() {
            typing::add(&aim.key(), &view.text);
            self.voice = None;
        } else if matches!(view.phase, Phase::Silent | Phase::Failed) {
            self.note = Some(t!("panel_view.talk_silent").into());
            self.voice = None;
        }
    }

    /// Whether this click is for the box.
    pub(super) fn starts_writing(&mut self, spot: Option<Spot>, board: &Board) -> bool {
        let starts = spot == Some(Spot::Typing);
        if starts {
            self.take_keyboard(board, false);
        }
        starts
    }

    /// Whether Enter with nothing written would allow what this conversation asks: one too many
    /// after sending something is easy, so that is for A, or a click on its button.
    pub fn allows(&self, board: &Board, aim: Option<&Aim>) -> bool {
        self.chat.is_some()
            && aim.is_some_and(|a| self.sets_aside(board, a))
            && !self.list.has_options(board)
    }

    /// Whether a conversation waits for an answer that what is written would set aside.
    pub fn sets_aside(&self, board: &Board, aim: &Aim) -> bool {
        matches!(aim, Aim::Session(id) if board
            .get(id)
            .is_some_and(|s| s.state() == State::Waiting))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{Pad, asks, two};
    use super::*;

    fn write(pad: &mut Pad, text: &str) {
        pad.screen.typed(Event::Start, &mut pad.board);
        let aim = pad.screen.aim(&pad.board).expect("somebody to write to");
        typing::set(&aim.key(), text.into());
    }

    #[test]
    fn what_is_written_goes_where_y_would_talk() {
        let mut pad = Pad::new(two());
        pad.screen.orders = true;
        let first = pad.screen.list.order[pad.screen.list.selected].clone();
        let aims = pad.screen.aims(&pad.board);
        let search = Aim::Words(Purpose::Search);
        assert_eq!(aims, [Aim::Session(first), Aim::Order, search.clone()]);
        pad.screen.view = View::History;
        assert_eq!(pad.screen.aims(&pad.board), [search, Aim::Order]);
        pad.screen.view = View::Browse;
        assert_eq!(pad.screen.aims(&pad.board)[0], Aim::Order);
        pad.screen.hidden = true;
        assert_eq!(pad.screen.aims(&pad.board), []);
    }

    #[test]
    fn enter_alone_allows_nothing() {
        let mut board = two();
        let reply = asks(&mut board, "a", "npm test");
        let mut pad = Pad::new(board);
        pad.tap(Control::A);
        let aim = pad.screen.aim(&pad.board);
        assert!(pad.screen.chat.is_some() && pad.screen.allows(&pad.board, aim.as_ref()));
        assert!(reply.sent().is_none());
        assert!(!pad.screen.allows(&pad.board, Some(&Aim::Order)));
    }

    #[test]
    fn enter_sends_it_and_tab_changes_who() {
        let mut pad = Pad::new(two());
        pad.screen.orders = true;
        write(&mut pad, "  abre el correo ");
        let from = pad.screen.aim(&pad.board).map(|a| a.key());
        pad.screen.typed(Event::Next, &mut pad.board);
        assert_eq!(pad.screen.aim(&pad.board), Some(Aim::Order));
        assert_eq!(typing::text(&from.unwrap_or_default()), "", "it goes along");
        let leave = pad.screen.typed(Event::Send, &mut pad.board);
        assert_eq!(leave, Some(Leave::Close));
        let order = Task::Order("abre el correo".into(), false);
        assert!(pad.screen.take_tasks().contains(&order));
        // With nothing written there is nothing to send.
        assert_eq!(pad.screen.typed(Event::Send, &mut pad.board), None);
    }

    #[test]
    fn the_pad_sends_erases_and_leaves_what_is_written() {
        let mut board = two();
        for session in &mut board.sessions {
            session.id = format!("pad-{}", session.id);
        }
        let mut pad = Pad::new(board);
        write(&mut pad, "corre las pruebas ya");
        let id = pad.screen.list.order[pad.screen.list.selected].clone();
        pad.tap(Control::X);
        assert_eq!(typing::text(&id), "corre las pruebas ");
        // The list does not move under it.
        let at = pad.screen.list.selected;
        pad.down(1);
        assert_eq!(pad.screen.list.selected, at);
        pad.tap(Control::B);
        assert!(!pad.screen.keyboard);
        assert_eq!(typing::text(&id), "corre las pruebas ", "for later");
        pad.screen.typed(Event::Start, &mut pad.board);
        pad.tap(Control::A);
        let sent = Task::Type(id.clone(), "corre las pruebas".into());
        assert!(pad.screen.take_tasks().contains(&sent) && pad.screen.sending);
        // While it is on its way, nothing else goes.
        typing::set(&id, "otra".into());
        pad.screen.typed(Event::Send, &mut pad.board);
        assert_eq!(typing::text(&id), "otra");
        typing::set(&id, String::new());
    }
}
