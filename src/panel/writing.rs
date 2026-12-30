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

/// What the voice added to what was written.
#[derive(Clone, Debug)]
pub struct Said {
    before: String,
    after: String,
    /// The keyboard was not in use: it goes back once this is sent.
    lent: bool,
}

impl Screen {
    /// Who can be written to from here, first the one that Y would talk to.
    pub fn aims(&self, board: &Board) -> Vec<Aim> {
        let reads = |c: &super::Chat| c.viewer.is_some() || c.reader.is_some();
        let busy = self.hidden || self.zone.is_some() || self.menu.is_some();
        if busy || self.sheet.is_some() || self.showing().is_some_and(reads) {
            return Vec::new();
        }
        if self.voice.is_some() {
            let aim = self.adds().and_then(|v| v.aim());
            return aim.cloned().into_iter().collect();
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
                    config: self.spaces.list.get(folder.space)?.config.clone(),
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

    pub fn aim(&self, board: &Board) -> Option<Aim> {
        let aims = self.aims(board);
        let at = self.aimed.checked_rem(aims.len())?;
        aims.into_iter().nth(at)
    }

    /// What is being said for the box.
    pub fn adds(&self) -> Option<&Voice> {
        let voice = self.voice.as_ref()?;
        // Before it listens, Claude may ask something.
        let trust = voice.talk.view().phase == Phase::Trust;
        (voice.aim().is_some() && !trust).then_some(voice)
    }

    /// The voice, when it is not for the box.
    pub fn talks(&self) -> bool {
        self.voice.is_some() && self.adds().is_none()
    }

    /// Whether the buttons are for what is in the box.
    pub fn writes(&self) -> bool {
        self.keyboard || self.held.is_some()
    }

    /// Whether B takes away what was just said, which nobody corrected by hand.
    pub fn unsays(&self, board: &Board) -> bool {
        let aim = self.aim(board);
        let text = aim.map(|a| typing::text(&a.key())).unwrap_or_default();
        self.said
            .as_ref()
            .is_some_and(|s| s.after.starts_with(&text))
    }

    /// Takes the keyboard. `order`: to tell the Mac something.
    pub fn take_keyboard(&mut self, board: &Board, order: bool) {
        if self.talks() {
            return;
        }
        // It hears the last words, and they go after what is written meanwhile.
        if let Some(voice) = self.adds()
            && voice.talk.view().phase == Phase::Listening
        {
            voice.talk.toggle();
        }
        if order && let Some(at) = self.aims(board).iter().position(|a| *a == Aim::Order) {
            self.aimed = at;
        }
        self.keyboard = true;
    }

    /// Asks for something to be written, with what it has now.
    pub(super) fn ask_written(&mut self, purpose: Purpose, now: &str) {
        let aim = Aim::Words(purpose);
        typing::set(&aim.key(), now.into());
        (self.held, self.said, self.aimed) = (Some(aim), None, 0);
        self.keyboard = true;
    }

    fn drop_keyboard(&mut self) {
        (self.keyboard, self.held, self.aimed) = (false, None, 0);
        self.said = None;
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
            // The pad still has what was said.
            Event::Lost if self.held.is_some() => self.keyboard = false,
            Event::Leave | Event::Lost => self.drop_keyboard(),
            Event::Call | Event::Release | Event::Escape | Event::Press(_) | Event::Click(_) => {}
        }
        None
    }

    fn send_written(&mut self, board: &mut Board) -> Option<Leave> {
        let aim = self.aim(board)?;
        let key = aim.key();
        if let Some(voice) = &mut self.voice {
            // Once it is heard.
            voice.talk.send();
            voice.sends = true;
            return None;
        }
        let waits = self.sending || self.starting;
        if waits || typing::text(&key).trim().is_empty() {
            return None;
        }
        let words = typing::send(&key).trim().to_string();
        (self.held, self.aimed) = (None, 0);
        let said = self.said.take();
        let by_voice = said.is_some();
        if said.is_some_and(|s| s.lent) {
            self.keyboard = false;
        }
        if matches!(aim, Aim::Session(_) | Aim::Start(_)) {
            let session = match &aim {
                Aim::Session(id) => Some(&**id),
                _ => None,
            };
            crate::recap::sent(&words, by_voice, session);
        }
        match aim {
            Aim::Session(id) => {
                if let Some(at) = self.list.order.iter().position(|o| *o == id) {
                    self.list.selected = at;
                }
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
                self.starts_in = self.space_for(&start);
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
        if !self.writes() || keys.keyboard || self.voice.is_some() || self.menu.is_some() {
            return None;
        }
        let on = |control: Control| keys.pressed.contains(&control);
        let aim = self.aim(board)?;
        let key = aim.key();
        if on(Control::B) {
            if self.unsays(board)
                && let Some(said) = self.said.take()
            {
                typing::set(&key, said.before);
            }
            self.drop_keyboard();
            return Some(None);
        }
        #[cfg(unix)]
        if keys.layer && on(Control::A) {
            if let Some(copied) = crate::clipboard::content() {
                typing::add(&key, &copied);
            }
            return Some(None);
        }
        if keys.layer || keys.click.is_some() {
            return None;
        }
        if typing::text(&key).is_empty() {
            // Something is asked for: a name, say. Y says it.
            if self.held.is_none() || !on(Control::Y) {
                return None;
            }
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

    /// Listens, and leaves what it hears in the box. In a prompt of its own: there a long message
    /// is read whole, and nothing is written in the session until it is sent.
    pub(super) fn dictate_into(&mut self, aim: Aim) {
        self.sure = None;
        let language = crate::controller::Config::load().dictation_language;
        let Some(place) = crate::dictation::place(&language) else {
            self.note = Some(t!("panel.voice_needs_claude").into());
            return;
        };
        self.voice = Some(Voice {
            talk: crate::talk::Talk::start(place),
            to: To::Draft(aim),
            taken: false,
            sends: false,
        });
    }

    /// Once what was said is final it is in the box, to be corrected, or it goes at once if A was
    /// already pressed. Returns whether it was, and how to leave the panel.
    pub(super) fn add_said(&mut self, board: &mut Board) -> Option<Option<Leave>> {
        let voice = self.voice.as_ref()?;
        let aim = voice.aim()?.clone();
        let view = voice.talk.view();
        let sends = voice.sends || view.phase == Phase::Sent;
        match view.phase {
            Phase::Ready | Phase::Sent if !view.text.is_empty() => {}
            Phase::Silent | Phase::Failed => {
                self.note = Some(if view.phase == Phase::Silent {
                    t!("panel_view.talk_silent").into()
                } else {
                    t!("panel_view.talk_failed_new").into()
                });
                self.voice = None;
                return Some(None);
            }
            _ => return None,
        }
        let key = aim.key();
        let before = typing::text(&key);
        typing::add(&key, &view.text);
        self.voice = None;
        self.said = Some(Said {
            // Said in parts, it is all one.
            before: self.said.take().map_or(before, |s| s.before),
            after: typing::text(&key),
            lent: !self.keyboard,
        });
        (self.held, self.aimed) = (Some(aim), 0);
        if sends {
            return Some(self.send_written(board));
        }
        self.keyboard = true;
        Some(None)
    }

    /// What a session had in its prompt goes to the box, to be sent or discarded with B.
    pub(super) fn bring_draft(&mut self, board: &Board) {
        let busy = self.sending || self.voice.is_some() || self.menu.is_some();
        if busy || self.held.is_some() {
            return;
        }
        let Some(aim) = self.aim(board) else { return };
        let Aim::Session(id) = &aim else { return };
        let Some(job) = board.get(id).and_then(|s| s.job.as_ref()) else {
            return;
        };
        if typing::bring(&job.command(), id) {
            self.said = Some(Said {
                before: String::new(),
                after: typing::text(id),
                lent: !self.keyboard,
            });
            (self.held, self.aimed) = (Some(aim), 0);
            self.note = Some(t!("panel.draft_here").into());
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

impl Voice {
    fn aim(&self) -> Option<&Aim> {
        match &self.to {
            To::Draft(aim) => Some(aim),
            To::Session => None,
        }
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

    /// What Y says for the selected conversation is final.
    fn say(pad: &mut Pad, phase: Phase, text: &str) -> String {
        let aim = pad.screen.aim(&pad.board).expect("somebody to talk to");
        let key = aim.key();
        pad.screen
            .sample_voice(crate::talk::Talk::sample(phase, text), None);
        if let Some(voice) = &mut pad.screen.voice {
            voice.to = To::Draft(aim);
        }
        pad.wait(std::time::Duration::from_millis(10));
        key
    }

    #[test]
    fn a_draft_of_the_session_is_in_the_box_and_b_discards_it() {
        let mut pad = named("moved");
        let aim = pad.screen.aim(&pad.board).expect("somebody to write to");
        let id = aim.key();
        let job = pad.board.get(&id).and_then(|s| s.job.clone());
        let from = job.expect("in the background").command();
        pad.screen.sending = true;
        typing::set_aside(&from, "an old question");
        pad.wait(std::time::Duration::from_millis(10));
        assert_eq!(typing::text(&id), "", "not while something is sent");
        pad.screen.sending = false;
        pad.wait(std::time::Duration::from_millis(10));
        assert_eq!(typing::text(&id), "an old question");
        assert!(pad.screen.writes() && pad.screen.note.is_some());
        pad.tap(Control::B);
        assert_eq!(typing::text(&id), "");
        assert!(!pad.screen.writes());
    }

    fn named(name: &str) -> Pad {
        let mut board = two();
        for session in &mut board.sessions {
            session.id = format!("{name}-{}", session.id);
        }
        Pad::new(board)
    }

    #[test]
    fn what_was_said_is_in_the_box_to_be_corrected() {
        let mut pad = named("said");
        let id = say(&mut pad, Phase::Ready, "corre las prueba");
        assert!(pad.screen.voice.is_none() && pad.screen.keyboard);
        assert_eq!(typing::text(&id), "corre las prueba");
        assert!(pad.screen.take_tasks().is_empty(), "it waits for you");
        typing::set(&id, "corre las pruebas".into());
        // Another app takes the keyboard: the pad still sends it.
        pad.screen.typed(Event::Lost, &mut pad.board);
        pad.tap(Control::A);
        let sent = Task::Type(id, "corre las pruebas".into());
        assert!(pad.screen.take_tasks().contains(&sent));
        assert!(!pad.screen.keyboard && !pad.screen.writes(), "given back");
    }

    #[test]
    fn b_takes_away_what_was_said_and_leaves_what_was_written() {
        let mut pad = named("unsaid");
        write(&mut pad, "hola");
        pad.screen.typed(Event::Leave, &mut pad.board);
        let id = say(&mut pad, Phase::Ready, "mundo");
        assert_eq!(typing::text(&id), "hola mundo");
        say(&mut pad, Phase::Ready, "cruel");
        assert_eq!(typing::text(&id), "hola mundo cruel");
        pad.tap(Control::B);
        assert_eq!(typing::text(&id), "hola");
        // Corrected by hand, it stays.
        say(&mut pad, Phase::Ready, "a todos");
        typing::set(&id, "hola a todas".into());
        pad.tap(Control::B);
        assert_eq!(typing::text(&id), "hola a todas");
        // With A before it ends there is nothing to look at.
        say(&mut pad, Phase::Sent, "ya");
        let sent = Task::Type(id, "hola a todas ya".into());
        assert!(pad.screen.take_tasks().contains(&sent));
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
