//! The spaces in the panel: to make them, name them and take them off, and to move a conversation
//! from one to another.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use super::{Keys, Kind, Purpose, Screen, State, Task};
use crate::agents::{Account, Start, file_name};
use crate::history::Past;
use crate::input::Control;
use crate::sessions::{Board, HOLD, Session};
use crate::spaces::{ICONS, Only, Owner, Space, new_config};

/// A conversation that goes to another space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moving {
    pub id: String,
    pub config: PathBuf,
    /// Only of a past one.
    pub file: Option<PathBuf>,
    /// Where it works.
    pub folder: PathBuf,
    /// It was chosen in a list: back to it when it is done.
    listed: bool,
    /// It was the one of this agent of the brain, which goes with it.
    pub agent: Option<u64>,
}

impl Moving {
    fn of_agent(id: u64, leaving: crate::brain::Leaving) -> Self {
        Self {
            id: leaving.session,
            config: leaving.config,
            file: Some(leaving.file),
            folder: leaving.folder,
            listed: false,
            agent: Some(id),
        }
    }

    pub fn of(session: &Session) -> Self {
        Self {
            id: session.id.clone(),
            config: session.config.clone(),
            file: None,
            folder: session
                .job
                .as_ref()
                .map_or_else(PathBuf::new, |j| (&j.cwd).into()),
            listed: false,
            agent: None,
        }
    }

    pub fn from(past: &Past) -> Self {
        Self {
            id: past.id.clone(),
            config: past.config.clone(),
            file: Some(past.file.clone()),
            folder: past.folder.clone(),
            listed: false,
            agent: None,
        }
    }
}

/// What can be done with a space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deed {
    Name,
    Icon,
    Remove,
}

pub const DEEDS: [Deed; 3] = [Deed::Name, Deed::Icon, Deed::Remove];

impl Screen {
    /// Several spaces: say in which one each thing is.
    pub fn many_spaces(&self) -> bool {
        self.spaces.list.len() > 1
    }

    /// The accounts of the spaces: what the others have is not listed.
    pub fn configs(&self) -> Vec<PathBuf> {
        let mut configs: Vec<PathBuf> = Vec::new();
        for space in &self.spaces.list {
            if !configs.contains(&space.config) {
                configs.push(space.config.clone());
            }
        }
        configs
    }

    pub fn space_of(&self, past: &Past) -> Option<usize> {
        self.spaces.of(&past.id, &past.config)
    }

    /// Whether what is in this space is listed now.
    pub(super) fn shows(&self, space: Option<usize>) -> bool {
        self.filter.is_none() || self.filter == space
    }

    pub(super) fn only(&self) -> Option<Only> {
        let which = self.filter?;
        Some(Only {
            spaces: Arc::clone(&self.spaces),
            which,
        })
    }

    /// The space that is being changed.
    pub fn space(&self) -> Option<&Space> {
        self.spaces.list.get(self.spaces.at(&self.space)?)
    }

    /// Who an account belongs to, once it signed in.
    pub fn owner(&self, config: &Path) -> Option<&Owner> {
        self.owners.get(config)
    }

    /// What to call an account: its address, or its folder's name.
    pub fn account_name(&self, config: &Path) -> String {
        let owner = self.owner(config).map(|o| o.email.clone());
        owner.unwrap_or_else(|| file_name(config))
    }

    /// Follows what was chosen, and keeps it.
    pub(super) fn save_spaces(&mut self) {
        self.spaces = Arc::new(self.choices.spaces(&self.accounts));
        self.list.only = self.only();
        // In its order again, without what left, once no conversation is open.
        self.reorder = true;
        let known: Vec<PathBuf> = self.folders.iter().map(|f| f.path.clone()).collect();
        self.list_folders(|f| known.iter().any(|k| k == f));
        self.tasks.push(Task::Save(self.choices.clone()));
    }

    /// The spaces stop being just one for each account.
    fn own_spaces(&mut self) {
        if self.choices.spaces.is_empty() {
            self.choices.spaces.clone_from(&self.spaces.list);
        }
    }

    pub(super) fn open_spaces(&mut self) {
        let at = self.spaces.at(&self.space);
        self.open_sheet(Kind::Spaces);
        if let Some(sheet) = &mut self.sheet {
            sheet.at = at.unwrap_or(0);
        }
    }

    pub(super) fn choose_space(&mut self, moving: Moving) {
        self.moving = Some(moving);
        let here = self.moving_from();
        self.go_into(Kind::Move, 0);
        // On the first one where it is not.
        if let Some(sheet) = &mut self.sheet {
            sheet.at = usize::from(here == Some(0) && self.spaces.list.len() > 1);
        }
    }

    /// The space it is in now. One of the brain is in none.
    pub fn moving_from(&self) -> Option<usize> {
        let moving = self.moving.as_ref().filter(|m| m.agent.is_none())?;
        self.spaces.of(&moving.id, &moving.config)
    }

    /// The same for the conversation of an agent of the brain.
    pub(super) fn move_agent(&mut self, id: u64) {
        match crate::brain::leaving(id) {
            Ok(leaving) => {
                self.choose_space(Moving::of_agent(id, leaving));
                self.from_options = false;
            }
            Err(why) => self.note = Some(why),
        }
    }

    /// The same for one of the list of past ones, over what it says.
    pub(super) fn move_past(&mut self, past: &Past) {
        self.open_past(past);
        self.choose_space(Moving {
            listed: true,
            ..Moving::from(past)
        });
        self.from_options = false;
    }

    pub(super) fn space_rows(&self, kind: Kind) -> usize {
        match kind {
            // Then, a new one, or another account.
            Kind::Spaces => self.spaces.list.len() + 1,
            Kind::Accounts => self.accounts.len() + 1,
            Kind::Space => DEEDS.len(),
            _ => self.spaces.list.len(),
        }
    }

    pub(super) fn space_input(
        &mut self,
        kind: Kind,
        keys: Keys,
        at: usize,
        board: &Board,
        now: Instant,
    ) {
        let press = keys.pressed.contains(&Control::A);
        match kind {
            Kind::Spaces if press => match self.spaces.list.get(at) {
                Some(space) => {
                    self.space = space.id.clone();
                    self.open_sheet(Kind::Space);
                }
                None => self.open_sheet(Kind::Accounts),
            },
            Kind::Accounts if press => {
                let config = self.accounts.get(at).map(|a| a.config.clone());
                self.close_sheet();
                self.ask_written(Purpose::NewSpace(config), "");
            }
            Kind::Space => self.space_deed(keys, at, now),
            Kind::Move => self.move_input(keys, at, board, now),
            _ => {}
        }
    }

    /// Whether A was held enough on what cannot be undone at once.
    fn held(&mut self, keys: Keys, now: Instant) -> bool {
        let press = keys.pressed.contains(&Control::A);
        if press {
            self.firm = Some(now);
        } else if !keys.a_down {
            self.firm = None;
        }
        let held = self.firm.is_some_and(|at| now.duration_since(at) >= HOLD);
        if held {
            self.firm = None;
        }
        held
    }

    fn space_deed(&mut self, keys: Keys, at: usize, now: Instant) {
        let press = keys.pressed.contains(&Control::A);
        let Some(space) = self.space().cloned() else {
            return;
        };
        match DEEDS.get(at) {
            Some(Deed::Name) if press => {
                self.close_sheet();
                self.ask_written(Purpose::NameSpace(space.id), &space.name);
            }
            Some(Deed::Icon) => {
                let step = super::side(keys) + i32::from(press);
                if step != 0 {
                    let from = ICONS.iter().position(|i| *i == space.icon).unwrap_or(0);
                    let count = ICONS.len();
                    let to = (from + count).saturating_add_signed(step as isize) % count;
                    self.change_space(&space.id, |s| s.icon = ICONS[to].into());
                }
            }
            Some(Deed::Remove) if self.spaces.list.len() < 2 => {
                if press {
                    self.note = Some(t!("spaces.last_one").into());
                }
            }
            Some(Deed::Remove) if self.held(keys, now) => {
                self.own_spaces();
                self.choices.remove_space(&space.id);
                self.filter = None;
                self.save_spaces();
                self.space.clear();
                self.open_spaces();
                self.note = Some(t!("spaces.removed", name = space.name));
                self.tasks.push(Task::History);
            }
            _ => {}
        }
    }

    fn change_space(&mut self, id: &str, change: impl FnOnce(&mut Space)) {
        self.own_spaces();
        if let Some(space) = self.choices.spaces.iter_mut().find(|s| s.id == id) {
            change(space);
        }
        self.save_spaces();
    }

    pub(super) fn name_space(&mut self, id: &str, name: &str) {
        self.change_space(id, |s| s.name = name.into());
        self.open_spaces();
    }

    /// Makes a space with an account of this computer, or with another one to sign in with.
    pub(super) fn new_space(&mut self, config: Option<PathBuf>, name: &str) {
        self.own_spaces();
        let account = config.unwrap_or_else(|| {
            let taken = |c: &Path| self.accounts.iter().any(|a| a.config == c) || c.exists();
            let config = new_config(&crate::folders::home(), name, taken);
            self.accounts.push(Account {
                config: config.clone(),
                name: name.into(),
            });
            self.tasks.push(Task::SignIn(config.clone()));
            config
        });
        self.space = self.choices.add_space(name, &account);
        self.save_spaces();
        self.open_spaces();
        self.note = Some(t!("spaces.made", name = name));
        self.tasks.push(Task::History);
    }

    /// Whether going to this space takes it to another account.
    pub fn leaves_account(&self, space: &Space) -> bool {
        self.moving
            .as_ref()
            .is_some_and(|m| m.config != space.config)
    }

    fn move_input(&mut self, keys: Keys, at: usize, board: &Board, now: Instant) {
        let press = keys.pressed.contains(&Control::A);
        let (Some(moving), Some(space)) = (self.moving.clone(), self.spaces.list.get(at).cloned())
        else {
            return;
        };
        if self.moving_from() == Some(at) {
            if press {
                self.note = Some(t!("spaces.already", name = space.name));
            }
            return;
        }
        let stays_in_account = moving.config == space.config;
        if stays_in_account && moving.agent.is_none() {
            if press {
                self.own_spaces();
                self.choices.put(&moving.id, &space);
                self.save_spaces();
                self.done_moving(&moving);
                self.note = Some(t!("spaces.moved", name = space.name));
            }
            return;
        }
        // It is closed here first, and that would cut what it is doing.
        let stays = match board.get(&moving.id) {
            Some(s) if matches!(s.state(), State::Working | State::Waiting) || s.background => {
                Some(t!("spaces.busy"))
            }
            Some(s) if s.job.is_none() => Some(t!("spaces.in_terminal")),
            _ => None,
        };
        if let Some(why) = stays.filter(|_| press) {
            self.note = Some(why.into());
        } else if stays.is_none()
            && !self.sending
            && (stays_in_account && press || !stays_in_account && self.held(keys, now))
        {
            self.done_moving(&moving);
            self.sending = true;
            self.own_spaces();
            self.save_spaces();
            self.tasks.push(Task::Move(moving, space));
        }
    }

    fn done_moving(&mut self, moving: &Moving) {
        self.moving = None;
        self.close_sheet();
        if moving.listed {
            self.leave_chat();
        }
    }

    /// It is in another account now: shows it there, to go on with it.
    pub fn moved(&mut self, moving: &Moving, space: &Space) {
        self.sending = false;
        self.choices.move_to(&moving.id, &moving.config, space);
        self.save_spaces();
        self.note = Some(t!("spaces.moved", name = space.name));
        let past = self.past.iter().flatten();
        let past = past
            .clone()
            .find(|p| p.id == moving.id && p.config == space.config)
            .cloned();
        // Unless you went somewhere else meanwhile.
        let here = self.chat.as_ref().is_some_and(|c| c.id == moving.id);
        let brain = moving.agent.is_some() && self.view == super::View::Brain;
        let brain = brain && self.chat.is_none() && self.sheet.is_none() && self.voice.is_none();
        if brain {
            self.agents.open = false;
            self.go(super::View::History);
        }
        let here = here || brain;
        if let Some(past) = past.filter(|_| here) {
            self.leave_chat();
            self.open_past(&past);
        }
    }

    /// Some of each kind, for the previews.
    pub(super) fn sample_spaces(&mut self, kind: &str) {
        let accounts: Vec<PathBuf> = self.accounts.iter().map(|a| a.config.clone()).collect();
        self.own_spaces();
        let names = [t!("panel.sample_games"), t!("panel.sample_videos")];
        for (name, icon) in names.into_iter().zip(["gamecontroller", "film"]) {
            let id = self.choices.add_space(name, &accounts[1]);
            let made = self.choices.spaces.iter_mut().find(|s| s.id == id);
            made.into_iter().for_each(|s| s.icon = icon.into());
        }
        for (config, email) in accounts.iter().zip(["me@shop.example", "me@home.example"]) {
            let owner = Owner {
                email: email.into(),
                company: email.contains("shop"),
            };
            self.owners.insert(config.clone(), owner);
        }
        self.save_spaces();
        let list = self.past.clone().unwrap_or_default();
        for (past, to) in list.iter().filter(|p| p.config == accounts[1]).zip([2, 3]) {
            let space = self.spaces.list[to].clone();
            self.choices.put(&past.id, &space);
        }
        self.save_spaces();
        match kind {
            "spaces" => self.open_spaces(),
            "space" => {
                self.space.clone_from(&self.spaces.list[2].id);
                self.open_sheet(Kind::Space);
            }
            "brain-move" => {
                self.choose_space(Moving {
                    id: "agent".into(),
                    config: accounts[0].clone(),
                    file: None,
                    folder: PathBuf::new(),
                    listed: false,
                    agent: self.agents.id,
                });
                self.from_options = false;
            }
            "spaces-open" => self.list.selected = 3,
            "spaces-history" => self.view = super::View::History,
            "move" => {
                self.view = super::View::History;
                if let Some(past) = list.iter().find(|p| p.config == accounts[1]) {
                    self.move_past(past);
                }
            }
            _ => {}
        }
    }

    /// The space of what starts now: its folder's, or the one of the conversation it goes on with.
    pub(super) fn space_for(&self, start: &Start) -> Option<Space> {
        let at = match &start.resume {
            Some(id) => self.spaces.of(id, &start.config),
            None => {
                let folder = self.folders.iter().find(|f| f.path == start.folder);
                folder.map(|f| f.space)
            }
        };
        self.spaces.list.get(at?).cloned()
    }

    /// What started is in the space it was started from.
    pub(super) fn settle(&mut self, id: &str, config: &Path) {
        let Some(space) = self.starts_in.take() else {
            return;
        };
        let at = self.spaces.at(&space.id);
        if space.config == config && at.is_some() && self.spaces.of(id, config) != at {
            self.choices.put(id, &space);
            self.save_spaces();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::View;
    use super::super::tests::{Pad, two};
    use super::*;

    fn write(pad: &mut Pad, text: &str) {
        let aim = pad.screen.aim(&pad.board).expect("something to name");
        crate::typing::set(&aim.key(), text.into());
        pad.screen.typed(crate::typing::Event::Send, &mut pad.board);
    }

    fn layer(pad: &mut Pad, control: Control) {
        pad.keys(Keys {
            pressed: &[control],
            layer: true,
            ..Keys::default()
        });
    }

    fn hold(pad: &mut Pad) {
        for pressed in [&[Control::A][..], &[]] {
            pad.keys(Keys {
                pressed,
                a_down: true,
                ..Keys::default()
            });
            pad.now += HOLD;
        }
        pad.keys(Keys::default());
    }

    fn names(pad: &Pad) -> Vec<&str> {
        pad.screen.spaces.list.iter().map(|s| &*s.name).collect()
    }

    fn kind(pad: &Pad) -> Option<Kind> {
        pad.screen.sheet.map(|s| s.kind)
    }

    #[test]
    fn spaces_are_made_named_and_taken_off() {
        let mut pad = Pad::new(two());
        let before = names(&pad).len();
        layer(&mut pad, Control::View);
        assert_eq!(kind(&pad), Some(Kind::Spaces));
        pad.down(before as i32);
        pad.tap(Control::A);
        assert_eq!(kind(&pad), Some(Kind::Accounts));
        pad.tap(Control::A);
        assert!(pad.screen.keyboard, "to write its name");
        write(&mut pad, "Games");
        assert_eq!(names(&pad).last(), Some(&"Games"));
        assert_eq!(kind(&pad), Some(Kind::Spaces));
        pad.tap(Control::A);
        assert_eq!(kind(&pad), Some(Kind::Space));
        pad.tap(Control::A);
        write(&mut pad, "Play");
        assert_eq!(names(&pad).last(), Some(&"Play"));
        pad.tap(Control::A);
        pad.down(1);
        let icon = pad.screen.space().map(|s| s.icon.clone());
        pad.tap(Control::Right);
        assert_ne!(pad.screen.space().map(|s| s.icon.clone()), icon);
        pad.down(1);
        pad.tap(Control::A);
        assert_eq!(names(&pad).len(), before + 1, "only held");
        hold(&mut pad);
        assert_eq!(names(&pad).len(), before);
        let saved = pad.screen.take_tasks();
        assert!(saved.iter().any(|t| matches!(t, Task::Save(_))));
    }

    #[test]
    fn a_conversation_moves_and_another_account_asks_first() {
        let mut pad = Pad::new(two());
        let id = pad.screen.list.order[0].clone();
        let config = pad.board.get(&id).expect("a session").config.clone();
        pad.screen.own_spaces();
        let other = pad.screen.choices.add_space("Other", &config);
        let far = pad.screen.choices.add_space("Far", Path::new("/another"));
        pad.screen.save_spaces();
        let at = |pad: &Pad| pad.screen.spaces.of(&id, &config);
        let moving = Moving {
            id: id.clone(),
            config: config.clone(),
            file: Some("/x/chat.jsonl".into()),
            folder: PathBuf::new(),
            listed: false,
            agent: None,
        };
        pad.screen.choose_space(moving.clone());
        let to = pad.screen.spaces.at(&other).expect("it is there");
        pad.screen.sheet.as_mut().expect("a list").at = to;
        pad.tap(Control::A);
        assert_eq!(at(&pad), Some(to));
        // Only what is in it, once it is chosen.
        pad.screen.view = View::Open;
        pad.screen.set_filter(Some(to), &pad.board, pad.now);
        assert_eq!(pad.screen.list.order, std::slice::from_ref(&id));
        // To another account it is held, and not while it works.
        pad.screen.take_tasks();
        let away = pad.screen.spaces.at(&far).expect("it is there");
        let ids = [id.clone(), "somebody else".into()];
        for (id, goes) in ids.into_iter().zip([false, true]) {
            let moving = Moving {
                id,
                ..moving.clone()
            };
            pad.board
                .sessions
                .iter_mut()
                .for_each(|s| s.background = true);
            pad.screen.choose_space(moving.clone());
            pad.screen.sheet.as_mut().expect("a list").at = away;
            pad.tap(Control::A);
            hold(&mut pad);
            let tasks = pad.screen.take_tasks();
            let space = pad.screen.spaces.list[away].clone();
            assert_eq!(tasks.contains(&Task::Move(moving, space)), goes);
        }
        // One of the brain is in no space yet, so it can go to any, and is copied by nobody.
        let agent = Moving {
            id: "agent".into(),
            agent: Some(7),
            ..moving
        };
        pad.screen.sheet = None;
        pad.screen.sending = false;
        pad.screen.view = View::Brain;
        pad.screen.choose_space(agent.clone());
        assert_eq!(pad.screen.moving_from(), None);
        let first = pad.screen.spaces.of("agent", &config).expect("a space");
        pad.screen.sheet.as_mut().expect("a list").at = first;
        pad.tap(Control::A);
        let space = pad.screen.spaces.list[first].clone();
        let tasks = pad.screen.take_tasks();
        assert!(tasks.contains(&Task::Move(agent.clone(), space.clone())));
        // Then it is shown there.
        let past = Past {
            id: "agent".into(),
            title: "Look for flights".into(),
            at: 0,
            config: config.clone(),
            file: PathBuf::new(),
            folder: PathBuf::new(),
            you: String::new(),
            claude: String::new(),
            away: None,
        };
        pad.screen.past = Some(vec![past]);
        pad.screen.moved(&agent, &space);
        assert_eq!(pad.screen.view, View::History);
        assert!(pad.screen.chat.as_ref().is_some_and(|c| c.id == "agent"));
    }
}
