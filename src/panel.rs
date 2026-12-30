//! The Claude panel as a whole: the open sessions (`sessions::Panel` answers them), the past
//! conversations, a new agent and its folder, and the conversation of any of them. It decides
//! what each button does; `app::panel_view` draws it and the controller runs its tasks.

mod spaces;
mod writing;

pub use spaces::{DEEDS, Deed, Moving};
pub use writing::Aim;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::agents::{Account, Start};
use crate::commands::Catalog;
use crate::console::{End, Run};
use crate::floating::Spot;
use crate::folders::{Choices, Folder};
use crate::history::{Away, Line, Past, Sent};
use crate::input::Control;
use crate::letters::Letters;
use crate::menu::Menu;
use crate::page::{Page, Thing};
use crate::schedule::Scheduled;
use crate::search::Found;
use crate::sessions::{Board, HOLD, Leave, Panel, Session, State};
use crate::shot::{Shot, Source, Zone};
use crate::spaces::{Owner, Space, Spaces};
use crate::status::{Checks, EFFORTS, Mode, Pull, Status};
use crate::talk::{Back, First, Phase, Place, Talk, Way};
use crate::tv::remote::Remote;

/// How soon a second A goes to the terminal.
const DOUBLE_A: Duration = Duration::from_millis(350);
/// How long the second X has to come.
const SURE: Duration = Duration::from_secs(3);
/// How much one step scrolls a conversation, in points.
const STEP: f32 = 90.0;
/// How far from the edge what is in focus stays.
const NEAR: f32 = 24.0;
/// How much of the screen's width the cursor crosses in a second, with the stick all the way.
const ZONE_SPEED: f32 = 0.7;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum View {
    #[default]
    Open,
    History,
    New,
    Browse,
    /// The agents of the brain, when the assistant is on.
    Brain,
    /// The TV, when its module is on.
    Tv,
}

/// What was pressed since the last look.
#[derive(Clone, Copy, Debug, Default)]
pub struct Keys<'a> {
    pub pressed: &'a [Control],
    /// A is still down.
    pub a_down: bool,
    /// Steps up or down.
    pub moved: i32,
    /// The triggers, once per pull. RT comes only with the mouse over the panel, or with LT.
    pub lt: bool,
    pub rt: bool,
    /// What RT clicks, when it is not a button.
    pub click: Option<Spot>,
    /// LT did something else: it is not a press of its own.
    pub busy: bool,
    /// LT is held: Y copies and A pastes, as everywhere.
    pub layer: bool,
    /// The left and right sticks (up is positive), and whether RT is held.
    pub stick: (f32, f32),
    pub cursor: (f32, f32),
    pub drag: bool,
    /// Where the mouse is on the screen.
    pub mouse: Option<(f32, f32)>,
    /// They were pressed on the keyboard.
    pub keyboard: bool,
}

/// What takes time, so it runs apart from the pad.
#[derive(Clone, Debug, PartialEq)]
pub enum Task {
    /// Something for the Mac, written instead of said with X, and whether Claude may help.
    Order(String, bool),
    /// Take a conversation to another account's space.
    Move(Moving, Space),
    /// Sign in with a new account, in its folder, for a new space.
    SignIn(PathBuf),
    /// Read the past conversations, and with them the folders.
    History,
    /// Show what this session asks, when it did not come as a request.
    Question(String),
    /// Archive this conversation, or bring it back.
    PutAside(PathBuf, bool),
    /// Read the open conversation.
    Read,
    /// List the folders in this one, with one in focus.
    Browse(PathBuf, String),
    Save(Choices),
    Start(Start, String),
    /// Close the session with this id.
    Close(String),
    /// Stop what this session is doing.
    Interrupt(String),
    /// Ask Claude Code for its commands: account and folder.
    Commands(PathBuf, PathBuf),
    /// Write this in the session with this id and send it.
    Type(String, String),
    /// Go back to a message in this session.
    Back(String, Back),
    /// Look up what you wrote with this account in this folder.
    Written(PathBuf, PathBuf),
    Shoot(Source),
    Copy(String),
    CopyPicture(PathBuf),
    /// Open a link in the browser, or show a file in its folder.
    Visit(Thing),
    /// Read a file here, if it is text.
    Look(PathBuf),
    /// Read a subagent's conversation here, and copy what it answered.
    Agent(PathBuf),
    CopyAnswer(PathBuf),
    Paste,
    /// What this session may do without asking.
    Mode(String, Mode),
    /// Read what changed in the repository of this folder.
    Changes(PathBuf),
    /// Run a command in this folder.
    Run(String, PathBuf),
    /// Copy this session's conversation into another one, and open it.
    Fork(String),
    /// Pin this background session of an account, or let it go.
    Pin(PathBuf, String, bool),
    /// Ask how the checks of these went.
    Checks(Vec<Pull>),
    /// List what is scheduled.
    Scheduled,
    /// Find the conversations where this was said.
    Search(String),
    Tv(crate::tv::Command),
    Brain(crate::brain::remote::Command),
}

/// Choosing a part of the screen, as with a mouse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Selection {
    pub zone: Zone,
    /// From 0 to 1, as the zone.
    pub cursor: (f32, f32),
    /// Where the drag began, while there is one.
    from: Option<(f32, f32)>,
    moved: Instant,
}

impl Selection {
    /// The right stick moves the cursor and RT held draws the zone, as in the rest of the Mac.
    /// The left stick moves the zone.
    pub fn follow(&mut self, keys: Keys, now: Instant) {
        let time = now.duration_since(self.moved).as_secs_f32().min(0.05);
        self.moved = now;
        // Gentle near the center, to place it well; and as fast in both directions.
        let curve = |v: f32| if v.abs() < 0.14 { 0.0 } else { v * v.abs() };
        let (width, height) = crate::shot::screen();
        let tall = (width / height) as f32;
        let step = |(x, y): (f32, f32)| {
            let speed = ZONE_SPEED * time;
            (curve(x) * speed, -curve(y) * speed * tall)
        };
        self.from = keys.drag.then(|| self.from.unwrap_or(self.cursor));
        let (x, y) = step(keys.cursor);
        self.cursor.0 = (self.cursor.0 + x).clamp(0.0, 1.0);
        self.cursor.1 = (self.cursor.1 + y).clamp(0.0, 1.0);
        if let Some(from) = self.from {
            // Until it moves it is only a click, and the zone stays.
            if from != self.cursor {
                self.zone = Zone::between(from, self.cursor);
            }
        } else {
            self.zone.move_by(step(keys.stick));
        }
    }

    pub fn new(zone: Zone, now: Instant) -> Self {
        Selection {
            zone,
            cursor: (0.5, 0.5),
            from: None,
            moved: now,
        }
    }
}

/// A list over the conversation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Commands,
    Models,
    Shots,
    /// What you wrote, to go back to it or to write it again.
    Messages,
    /// What to do with one of them.
    Ways,
    /// Everything else about this conversation.
    Options,
    Modes,
    Efforts,
    Console,
    Scheduled,
    /// The spaces, to change them.
    Spaces,
    /// What to do with one.
    Space,
    /// The account of a new one.
    Accounts,
    /// Where a conversation goes.
    Move,
}

/// What can be done with a conversation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pick {
    /// Hear its last answer, in short.
    Listen,
    Mode,
    Model,
    Effort,
    Compact,
    Changes,
    Console,
    /// One of its pull requests.
    Pull(usize),
    Aside,
    Fork,
    Rename,
    Pin,
    Move,
    Scheduled,
}

/// How many of its pull requests are offered.
const PULLS: usize = 3;

/// Where Claude's scheduled tasks that run in the cloud are.
const ROUTINES: &str = "https://claude.ai/code/routines";

/// What a phrase is for, when it is not a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Purpose {
    Search,
    /// To find it on YouTube and put it on the TV.
    Watch,
    /// A task for a new agent, or something for this one.
    Agent(Option<u64>),
    /// It goes after this command, in this session.
    After(&'static str, String),
    /// The name of a new space, with this account or with another one to sign in with.
    NewSpace(Option<PathBuf>),
    /// Another name for this one.
    NameSpace(String),
}

/// What is read over the conversation, when it is not a file.
#[derive(Clone, Debug, PartialEq)]
pub enum About {
    Steps,
    Changes,
    Run(Run),
}

/// One of your messages, in their list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub sent: Sent,
    /// From this conversation, not from another one in its folder.
    pub here: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sheet {
    pub kind: Kind,
    pub at: usize,
    /// The column of letters, while it has the focus.
    pub letters: Option<Letters>,
}

/// What can be a picture, in the order they are listed.
const SHOTS: [Source; 4] = [
    Source::Window,
    Source::Screen,
    Source::Zone(Zone {
        x: 0.3,
        y: 0.3,
        width: 0.4,
        height: 0.4,
    }),
    Source::Last,
];

/// Where things are in a conversation, which is known once it is drawn. Heights are points up
/// from its end.
#[derive(Debug, Default)]
pub struct Laid {
    /// The page these belong to.
    pub page: usize,
    pub view: f32,
    /// How far it can scroll.
    pub reach: f32,
    /// Where each line ends.
    pub lines: Vec<f32>,
    /// Where each thing ends and starts.
    pub things: Vec<(f32, f32)>,
    /// The same on the screen, to point at them: left, top, right and bottom of each piece.
    pub spots: Vec<(usize, [f32; 4])>,
}

/// A picture of the conversation, over the whole screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Viewer {
    pub file: PathBuf,
    /// 1 shows it whole.
    pub zoom: f32,
    /// The part of the picture in the middle, from 0 to 1.
    pub center: (f32, f32),
    moved: Instant,
}

const LARGEST: f32 = 8.0;

/// A conversation on screen.
#[derive(Clone, Debug, Default)]
pub struct Chat {
    pub id: String,
    /// Its background job, which goes on when a command starts another conversation.
    job: Option<String>,
    pub config: PathBuf,
    /// Its file, once found.
    pub file: Option<PathBuf>,
    /// How much of the file was read.
    pub read: u64,
    /// `None` until it is read.
    pub page: Option<Arc<Page>>,
    /// A past one: nobody is running it.
    pub past: Option<Past>,
    /// Points from the end.
    pub scroll: f32,
    pub laid: Arc<Mutex<Laid>>,
    /// The link, code or picture in focus.
    pub focus: Option<usize>,
    /// The mouse is over it, so RT clicks it.
    pub pointed: bool,
    mouse: Option<(f32, f32)>,
    pub viewer: Option<Viewer>,
    /// A file of the conversation, over it: one more text to read.
    pub reader: Option<Box<Chat>>,
    /// The name of a subagent, if this is its conversation.
    pub agent: Option<String>,
    pub about: Option<About>,
    /// A line, and where it ended before more was said: it stays there while you read above.
    anchor: Option<(usize, f32)>,
}

/// Tells pages apart.
pub fn page_id(page: &Arc<Page>) -> usize {
    Arc::as_ptr(page) as usize
}

impl Chat {
    /// A subagent's conversation, from its end.
    pub fn of_agent(file: PathBuf, name: String, page: Page) -> Self {
        Chat {
            file: Some(file),
            agent: Some(name),
            page: Some(Arc::new(page)),
            ..Chat::default()
        }
    }

    /// The conversation of an agent of the brain, from its end.
    pub fn of_brain(id: String) -> Self {
        Chat {
            id,
            ..Chat::default()
        }
    }

    /// Something about the conversation, from its start.
    pub fn about(about: About, page: Page) -> Self {
        Chat {
            about: Some(about),
            page: Some(Arc::new(page)),
            scroll: f32::MAX,
            ..Chat::default()
        }
    }

    pub fn run(&self) -> Option<&Run> {
        match &self.about {
            Some(About::Run(run)) => Some(run),
            _ => None,
        }
    }

    /// A text file, from its start.
    pub fn of_file(file: PathBuf, page: Page) -> Self {
        Chat {
            file: Some(file),
            page: Some(Arc::new(page)),
            scroll: f32::MAX,
            ..Chat::default()
        }
    }

    pub fn thing(&self) -> Option<&Thing> {
        self.page.as_ref()?.things.get(self.focus?)
    }

    /// More was said: what you were reading and what was in focus stay.
    pub fn set_page(&mut self, page: Page) {
        let new = Arc::new(page);
        if let Some(old) = &self.page {
            self.focus = self
                .thing()
                .and_then(|thing| new.things.iter().rposition(|t| is_same(t, thing)));
            let words = |l: &Line| matches!(l, Line::You(_) | Line::Claude(_));
            let line = old.lines.iter().rposition(words);
            let place = line.and_then(|line| {
                let at = new.lines.iter().rposition(|l| *l == old.lines[line])?;
                let laid = self.laid.lock().ok()?;
                let end = laid.lines.get(line).filter(|_| laid.page == page_id(old))?;
                Some((at, *end))
            });
            self.anchor = place.filter(|_| self.scroll > 0.0);
        }
        self.page = Some(new);
    }

    /// Where it is scrolled to, given where its lines are now.
    pub fn scrolled(&self, lines: &[f32]) -> f32 {
        let grown = self
            .anchor
            .and_then(|(line, end)| Some(lines.get(line)? - end));
        self.scroll + grown.unwrap_or(0.0)
    }

    /// What the mouse goes over is in focus, until it leaves it. A mouse at rest chooses nothing.
    pub fn point(&mut self, mouse: Option<(f32, f32)>) {
        let before = std::mem::replace(&mut self.mouse, mouse);
        let (Some((x, y)), Some(before)) = (mouse, before) else {
            return;
        };
        if (x - before.0).abs() + (y - before.1).abs() < 0.5 {
            return;
        }
        let Ok(laid) = self.laid.lock() else { return };
        let drawn = self.page.as_ref().is_some_and(|p| page_id(p) == laid.page);
        let over = |[left, top, right, bottom]: [f32; 4]| {
            (left..=right).contains(&x) && (top..=bottom).contains(&y)
        };
        let spot = laid.spots.iter().find(|(_, s)| drawn && over(*s));
        if let Some((thing, _)) = spot {
            self.focus = Some(*thing);
            self.pointed = true;
        } else if self.pointed {
            self.focus = None;
            self.pointed = false;
        }
    }

    pub fn scroll_by(&mut self, steps: i32) {
        let Ok(laid) = self.laid.lock() else { return };
        let drawn = self.page.as_ref().is_some_and(|p| page_id(p) == laid.page);
        if drawn {
            self.scroll = self.scrolled(&laid.lines).min(laid.reach.max(0.0));
            self.anchor = None;
        }
        if steps != 0 {
            self.scroll = (self.scroll - steps as f32 * STEP).clamp(0.0, laid.reach.max(0.0));
            self.focus = None;
        }
    }

    /// Uses a thing: here, or with a task.
    pub fn act(&mut self, thing: Thing, now: Instant) -> Option<Task> {
        match thing {
            Thing::Picture(file) => {
                self.viewer = Some(Viewer::new(file, now));
                None
            }
            Thing::Code(_) => Some(copy(&thing)),
            Thing::Link(_) => Some(Task::Visit(thing)),
            Thing::File(file) => Some(Task::Look(file)),
            Thing::Agent(file) => Some(Task::Agent(file)),
            Thing::Steps(steps) => {
                let page = Page::of_steps(&steps);
                self.reader = Some(Box::new(Chat::about(About::Steps, page)));
                None
            }
        }
    }

    /// Puts in focus the next thing (1) or the one before (-1): the first time, one in view.
    /// `false` when there is none.
    pub fn step(&mut self, side: i32) -> bool {
        let Ok(laid) = self.laid.lock() else {
            return true;
        };
        let count = self.page.as_ref().map_or(0, |p| p.things.len());
        if count == 0 || laid.things.len() != count {
            return count > 0;
        }
        let (low, high) = (self.scroll, self.scroll + laid.view);
        let next = match self.focus {
            Some(at) => at.checked_add_signed(side as isize),
            // The last one that starts above the end of what is seen.
            None if side < 0 => laid.things.iter().rposition(|(_, top)| *top > low),
            None => laid.things.iter().position(|(end, _)| *end < high),
        };
        let Some(next) = next.filter(|n| *n < count) else {
            return true;
        };
        self.focus = Some(next);
        self.pointed = false;
        let (end, top) = laid.things[next];
        if top + NEAR > high || top - end > laid.view {
            self.scroll = top + NEAR - laid.view;
        } else if end - NEAR < low {
            self.scroll = end - NEAR;
        }
        self.scroll = self.scroll.clamp(0.0, laid.reach.max(0.0));
        true
    }
}

/// The same thing, though more was done in it.
fn is_same(one: &Thing, other: &Thing) -> bool {
    match (one, other) {
        (Thing::Steps(a), Thing::Steps(b)) => {
            a.first().map(|s| &s.call) == b.first().map(|s| &s.call)
        }
        _ => one == other,
    }
}

/// The conversation on screen, apart from the rest of the panel.
fn reading<'a>(
    chat: &'a mut Option<Chat>,
    agents: &'a mut crate::brain::remote::Remote,
) -> Option<&'a mut Chat> {
    chat.as_mut().or(agents.chat.as_mut())
}

fn side(keys: Keys) -> i32 {
    let on = |control: Control| i32::from(keys.pressed.contains(&control));
    on(Control::Right) - on(Control::Left)
}

fn picture((at, thing): (usize, &Thing)) -> Option<(usize, &PathBuf)> {
    match thing {
        Thing::Picture(file) => Some((at, file)),
        _ => None,
    }
}

pub fn copy(thing: &Thing) -> Task {
    match thing {
        Thing::Link(text) | Thing::Code(text) => Task::Copy(text.clone()),
        Thing::File(file) => Task::Copy(file.to_string_lossy().into_owned()),
        Thing::Picture(file) => Task::CopyPicture(file.clone()),
        Thing::Agent(file) => Task::CopyAnswer(file.clone()),
        Thing::Steps(steps) => {
            let page = Page::of_steps(steps);
            Task::Copy(page.answer().unwrap_or_default().to_string())
        }
    }
}

impl Viewer {
    fn new(file: PathBuf, now: Instant) -> Self {
        Viewer {
            file,
            zoom: 1.0,
            center: (0.5, 0.5),
            moved: now,
        }
    }
}

/// Where what you say goes.
#[derive(Clone, Debug)]
enum To {
    Session,
    /// What is written in the box: it can be corrected there before it is sent.
    Draft(Aim),
}

#[derive(Clone, Debug)]
pub struct Voice {
    pub talk: Talk,
    to: To,
    /// It was waiting for Claude: to cancel is to discard it.
    pub taken: bool,
    /// It is sent as soon as it is heard, without looking at it.
    sends: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Browse {
    pub path: PathBuf,
    /// `None` while it is read.
    pub names: Option<Vec<String>>,
    pub selected: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Screen {
    pub view: View,
    /// The open sessions.
    pub list: Panel,
    /// Where the conversations are listed.
    pub spaces: Arc<Spaces>,
    /// The Claude accounts of this computer.
    pub accounts: Vec<Account>,
    /// The space being changed.
    space: String,
    /// Where the agent that is starting goes.
    pub starts_in: Option<Space>,
    /// The conversation to move.
    pub moving: Option<Moving>,
    /// Who each account belongs to, for the ones that signed in.
    pub owners: BTreeMap<PathBuf, Owner>,
    /// Only what is in this space.
    pub filter: Option<usize>,
    pub chat: Option<Chat>,
    pub voice: Option<Voice>,
    /// The panel has the computer's keyboard.
    pub keyboard: bool,
    /// Who what is written is for, among the ones offered here.
    aimed: usize,
    /// Who what was said is for, while it is in the box.
    held: Option<Aim>,
    said: Option<writing::Said>,
    /// The Mac does what is said with X.
    pub orders: bool,
    /// `None` until they are read.
    pub past: Option<Vec<Past>>,
    pub past_selected: usize,
    /// Also the ones you archived or removed from Claude Code's list.
    pub with_away: bool,
    pub choices: Choices,
    pub folders: Vec<Folder>,
    /// The folder in focus; the one after the last is «Add a folder».
    pub folder: usize,
    pub browse: Browse,
    /// X was pressed once, and waits for the second one.
    pub sure: Option<Instant>,
    /// An agent is starting; then its id, until the session shows up.
    pub starting: bool,
    pub started: Option<String>,
    /// A went down on a row or a request, to tell a tap from two.
    tap: Option<Instant>,
    /// The request a single A will approve, once no second one comes.
    approve: Option<u64>,
    /// Or, with nothing to approve, that it will choose something in the conversation.
    choose: bool,
    pub sheet: Option<Sheet>,
    /// Claude's commands for the open conversation; `None` until they are read.
    pub commands: Option<Catalog>,
    /// The picture that goes with what you say next.
    pub shot: Option<Shot>,
    /// Your messages, while their list is open: the latest first.
    pub written: Vec<Written>,
    /// The one chosen there.
    message: usize,
    pub zone: Option<Selection>,
    /// One of Claude's own menus, over the conversation.
    pub menu: Option<Menu>,
    /// That menu waits for the browser, and the panel already left it room.
    browser: bool,
    /// Looking for what the session asks, and not before when to look again.
    pub looking: bool,
    pub look_at: Option<Instant>,
    /// Since when the question is on screen.
    asked: Option<Instant>,
    /// Out of the way while the picture is taken.
    pub hidden: bool,
    /// Something is on its way to the session.
    pub sending: bool,
    /// What can be done with the open conversation, and the session it was listed for.
    pub options: Vec<Pick>,
    pub session: Option<Session>,
    /// The list in front was opened from the options.
    from_options: bool,
    /// Where the options were.
    option: usize,
    /// What each session may do, as it was left from here, and what its file said then: Claude
    /// Code writes it down with the next message.
    modes: Vec<(String, Mode, Option<Mode>)>,
    pub console: Vec<crate::console::Choice>,
    /// A is held on a command that needs it, since when.
    pub firm: Option<Instant>,
    /// `None` until it is read.
    pub scheduled: Option<Vec<Scheduled>>,
    /// How the checks of a pull request went, by its address.
    pub checks: Vec<(String, Checks)>,
    /// A search in the past conversations.
    pub found: Option<Found>,
    /// Something was pinned: the list is put in order when it is seen again.
    reorder: bool,
    /// What to tell Claude about a command that ended.
    tell: Option<String>,
    /// Something to know, until the next press.
    pub note: Option<String>,
    /// Whether the TV has its part here, and what is chosen in it.
    pub tv: bool,
    pub remote: Remote,
    /// Whether the brain has its part here, and what is chosen in it.
    pub brain: bool,
    pub agents: crate::brain::remote::Remote,
    /// LT went down and nothing else since: letting it go is a step to the next tab.
    lt_alone: bool,
    tasks: Vec<Task>,
}

impl Screen {
    pub fn open(board: &Board, accounts: Vec<Account>, choices: Choices, now: Instant) -> Screen {
        Screen {
            list: Panel::open(board, None, now),
            spaces: Arc::new(choices.spaces(&accounts)),
            accounts,
            choices,
            ..Screen::default()
        }
    }

    pub fn take_tasks(&mut self) -> Vec<Task> {
        std::mem::take(&mut self.tasks)
    }

    /// The past conversations to show: of the chosen account, without the ones that are open.
    pub fn shown_past(&self, board: &Board) -> Vec<&Past> {
        if let Some(found) = &self.found {
            let list = found.list.iter().flatten();
            return list.filter(|p| self.shows(self.space_of(p))).collect();
        }
        let mut list = self.all_past(board);
        list.retain(|p| self.with_away || p.away.is_none());
        list
    }

    /// How many of them you archived or removed.
    pub fn away(&self, board: &Board) -> usize {
        let list = self.all_past(board);
        list.iter().filter(|p| p.away.is_some()).count()
    }

    fn all_past(&self, board: &Board) -> Vec<&Past> {
        let list = self.past.iter().flatten();
        list.filter(|p| self.shows(self.space_of(p)) && board.get(&p.id).is_none())
            .filter(|p| !crate::folders::temporary(&p.folder))
            .collect()
    }

    /// Follows the board.
    pub fn refresh(&mut self, board: &Board, now: Instant) {
        self.list.stay = self.chat.is_some();
        self.list.refresh(board, now);
        if let Some(job) = &self.started {
            let of = |s: &&Session| s.job.as_ref().is_some_and(|j| j.id == *job);
            if let Some(session) = board.sessions.iter().find(of) {
                let id = session.id.clone();
                self.started = None;
                self.starting = false;
                self.settle(&id, &session.config);
                if !self.shows(self.spaces.of(&id, &session.config)) {
                    self.set_filter(None, board, now);
                }
                self.view = View::Open;
                self.show(&id, board, now);
            }
        }
        // `/clear` goes on in another conversation.
        if let Some(chat) = &self.chat
            && chat.job.is_some()
            && board.get(&chat.id).is_none()
            && let Some(next) = board
                .sessions
                .iter()
                .find(|s| s.job.as_ref().map(|j| &j.id) == chat.job.as_ref())
        {
            let (id, from) = (next.id.clone(), chat.id.clone());
            self.choices.put_beside(&id, &from);
            self.save_spaces();
            self.list = Panel::open(board, self.only(), now);
            self.show(&id, board, now);
        }
        // It ended elsewhere.
        if let Some(chat) = &self.chat
            && chat.past.is_none()
            && board.get(&chat.id).is_none()
        {
            self.leave_chat();
        }
        if self.reorder && self.chat.is_none() {
            self.reorder = false;
            let at = self.list.order.get(self.list.selected).cloned();
            self.list = Panel::open(board, self.only(), now);
            let at = at.and_then(|id| self.list.order.iter().position(|o| *o == id));
            self.list.selected = at.unwrap_or(0);
            self.list.refresh(board, now);
        }
        let past = self.shown_past(board).len();
        self.past_selected = self.past_selected.min(past.saturating_sub(1));
    }

    /// Asks to read the past conversations again.
    pub fn read_past(&mut self) {
        self.tasks.push(Task::History);
    }

    /// The past conversations were read.
    pub fn set_past(&mut self, past: Vec<Past>, exists: impl Fn(&Path) -> bool) {
        let at = self.folders.get(self.folder).map(|f| f.path.clone());
        self.past = Some(past);
        self.list_folders(exists);
        self.focus_folder(at.as_deref());
    }

    fn list_folders(&mut self, exists: impl Fn(&Path) -> bool) {
        let past = self.past.as_deref().unwrap_or_default();
        self.folders = crate::folders::list(past, &self.choices, &self.spaces, exists);
    }

    fn focus_folder(&mut self, path: Option<&Path>) {
        let at = self.folders.iter().position(|f| Some(&*f.path) == path);
        self.folder = at.unwrap_or(self.folder).min(self.folders.len());
    }

    /// Opens the conversation of an open session.
    fn show(&mut self, id: &str, board: &Board, now: Instant) {
        let Some(session) = board.get(id) else { return };
        self.list.selected = self.list.order.iter().position(|o| o == id).unwrap_or(0);
        self.chat = Some(Chat {
            id: id.to_string(),
            job: session.job.as_ref().map(|j| j.id.clone()),
            config: session.config.clone(),
            ..Chat::default()
        });
        self.leave_sheet();
        self.list.stay = true;
        self.list.refresh(board, now);
        self.tasks.push(Task::Read);
        if let Some(last) = session.pulls.first() {
            self.tasks.push(Task::Checks(vec![last.clone()]));
        }
    }

    fn leave_chat(&mut self) {
        self.chat = None;
        self.leave_sheet();
        self.voice = None;
        self.approve = None;
        self.choose = false;
        self.list.hold = None;
        self.list.stay = false;
    }

    /// Leaves what belongs to one conversation.
    fn leave_sheet(&mut self) {
        (self.aimed, self.held, self.said) = (0, None, None);
        self.sheet = None;
        self.commands = None;
        self.written = Vec::new();
        self.shot = None;
        self.zone = None;
        self.menu = None;
        self.options = Vec::new();
        self.session = None;
        self.from_options = false;
        self.firm = None;
        self.scheduled = None;
        (self.looking, self.look_at, self.asked) = (false, None, None);
        self.sending = false;
        if let Some(chat) = &mut self.chat {
            chat.viewer = None;
            chat.reader = None;
        }
    }

    fn set_filter(&mut self, filter: Option<usize>, board: &Board, now: Instant) {
        if filter != self.filter {
            self.filter = filter;
            self.past_selected = 0;
            self.list = Panel::open(board, self.only(), now);
        }
    }

    /// The spaces in a row, «all» first.
    fn step_filter(&mut self, delta: i32, board: &Board, now: Instant) {
        if self.many_spaces() {
            let at = self.filter.map_or(0, |i| i + 1);
            let to = at
                .saturating_add_signed(delta as isize)
                .min(self.spaces.list.len());
            self.set_filter(to.checked_sub(1), board, now);
        }
    }

    fn go(&mut self, view: View) {
        (self.aimed, self.held, self.said) = (0, None, None);
        self.view = view;
        self.sure = None;
        self.list.hold = None;
        self.tap = None;
        self.found = None;
        if matches!(view, View::History | View::New) {
            self.tasks.push(Task::History);
        }
        if view == View::Tv {
            self.tasks
                .push(Task::Tv(crate::tv::Command::Look { anew: false }));
        }
    }

    /// Where LT goes from here: the tabs, one after the other.
    fn next_tab(&self) -> Option<View> {
        match self.view {
            View::Open if self.brain => Some(View::Brain),
            View::Open | View::Brain => Some(View::History),
            View::History if self.tv => Some(View::Tv),
            View::History | View::Tv => Some(View::Open),
            View::New | View::Browse => None,
        }
    }

    /// A click chooses what the mouse is over, and does with it what A does. Returns whether A is
    /// what is left to do.
    fn clicked(&mut self, spot: Spot, board: &mut Board, now: Instant) -> bool {
        match spot {
            Spot::Button(_) => return false,
            Spot::Tab(view) => {
                self.leave_sheet();
                if self.view != view {
                    self.go(view);
                }
                return false;
            }
            Spot::Account(at) => {
                self.set_filter(at.checked_sub(1), board, now);
                return false;
            }
            Spot::Spaces => {
                if self.chat.is_none() {
                    self.open_sheet(Kind::Spaces);
                }
                return false;
            }
            Spot::Row(_) => {}
            // It was already seen to.
            Spot::Typing => return false,
        }
        let Spot::Row(row) = spot else { return false };
        if let Some(sheet) = &mut self.sheet {
            if sheet.at != row {
                (self.sure, self.firm) = (None, None);
            }
            sheet.at = row;
            sheet.letters = None;
            return true;
        }
        if self.chat.is_some() {
            return false;
        }
        self.sure = None;
        match self.view {
            // It opens: only the buttons answer what it asks.
            View::Open => {
                let id = self.list.order.get(row).cloned();
                if let Some(id) = id {
                    self.show(&id, board, now);
                }
                return false;
            }
            View::History => self.past_selected = row,
            View::New => self.folder = row,
            View::Browse => self.browse.selected = row,
            View::Brain => self.agents.choose(&crate::brain::view(), row),
            View::Tv => self.remote.choose(&crate::tv::state(), row),
        }
        true
    }

    /// Whether this X is the second one; the first only asks.
    fn confirmed(&mut self, now: Instant) -> bool {
        let sure = self.sure.is_some_and(|at| now.duration_since(at) < SURE);
        self.sure = (!sure).then_some(now);
        sure
    }

    /// Call every tick. Returns how to leave the panel, if so.
    pub fn input(&mut self, board: &mut Board, keys: Keys, now: Instant) -> Option<Leave> {
        let on = |control: Control| keys.pressed.contains(&control);
        self.refresh(board, now);
        if !keys.pressed.is_empty() {
            self.note = None;
        }
        self.bring_draft(board);
        if on(Control::Lb) {
            // Closing the panel would cancel what the menu is doing.
            let open = |m: &Menu| !m.question && !m.view().closed;
            let open = self.menu.as_ref().is_some_and(open);
            return Some(if open { Leave::Aside } else { Leave::Close });
        }
        if self.hidden {
            return None;
        }
        if self.zone.is_some() {
            self.zone_input(keys, now);
            return None;
        }
        if self.showing().is_some_and(|c| c.viewer.is_some()) {
            self.viewer_input(keys, now);
            return None;
        }
        if self.showing().is_some_and(|c| c.reader.is_some()) {
            self.reader_input(keys, side(keys), now);
            if let Some(told) = self.tell.take() {
                return self.write(board, String::new(), First::Text(told), None);
            }
            return None;
        }
        if let Some(menu) = self.menu.clone() {
            let view = menu.view();
            let asked = std::mem::replace(&mut self.browser, view.asks_browser());
            if view.closed {
                self.menu = None;
                (self.look_at, self.asked) = (Some(now + LOOK), None);
            } else if menu.question && self.question_input(keys, now) {
                // Not a key for it.
            } else if self.browser && !asked {
                return Some(Leave::Aside);
            } else if keys.layer && on(Control::A) {
                self.tasks.push(Task::Paste);
            } else {
                menu_input(&menu, keys);
            }
            return None;
        }
        if self.starts_writing(keys.click, board) {
            return None;
        }
        if let Some(done) = self.writing_input(board, keys) {
            return done;
        }
        if self.voice.is_some() {
            // What you talk about can be read meanwhile.
            if let Some(chat) = &mut self.chat {
                chat.scroll_by(keys.moved);
            }
            return self.talking(board, keys);
        }
        if self.sure.is_some_and(|at| now.duration_since(at) >= SURE) || keys.moved != 0 {
            self.sure = None;
        }
        // Over a list, a click is A (→ in a folder, to go into it).
        if let Some(spot) = keys.click {
            if self.clicked(spot, board, now) {
                let enters = self.view == View::Browse && self.sheet.is_none();
                let press = if enters { Control::Right } else { Control::A };
                return self.input(
                    board,
                    Keys {
                        pressed: &[press],
                        a_down: !enters,
                        ..Keys::default()
                    },
                    now,
                );
            }
            return None;
        }
        let side = side(keys);
        if on(Control::View) && !keys.layer && self.chat.is_none() {
            if matches!(self.view, View::Open | View::History) {
                self.ask_here(Purpose::Search);
            }
            return None;
        }
        if self.sheet.is_some() {
            return self.sheet_input(board, keys, now);
        }
        if self.chat.is_some() {
            return self.chat_input(board, keys, side, now);
        }
        // Held, LT is for what it does with the other buttons.
        // It comes as a button too.
        let others = keys.busy || keys.rt || keys.pressed.iter().any(|c| *c != Control::Lt);
        self.lt_alone = (self.lt_alone || keys.lt) && !others && keys.moved == 0;
        if self.lt_alone && !keys.lt && !keys.layer {
            self.lt_alone = false;
            if let Some(next) = self.next_tab() {
                self.go(next);
                return None;
            }
        }
        if matches!(self.view, View::Open | View::History) {
            let hidden = self.view == View::History && keys.layer && on(Control::X);
            if hidden && self.found.is_none() && self.away(board) > 0 {
                let at = self.shown_past(board).get(self.past_selected).map(|p| p.at);
                self.with_away = !self.with_away;
                // Stay on the same one, or on the one that takes its place.
                let list = self.shown_past(board);
                let same = list.iter().position(|p| at.is_none_or(|at| p.at <= at));
                self.past_selected = same.unwrap_or(list.len().saturating_sub(1));
            }
            if hidden {
                return None;
            }
            if on(Control::View) && keys.layer {
                self.open_spaces();
                return None;
            }
            if on(Control::Menu) && keys.layer && self.view == View::History {
                let past = self.shown_past(board).get(self.past_selected).copied();
                if let Some(past) = past.cloned() {
                    self.move_past(&past);
                }
                return None;
            }
            if on(Control::Menu) && keys.layer && self.view == View::Open {
                let id = self.list.session(board).map(|s| s.id.clone())?;
                self.show(&id, board, now);
                self.open_options(board, &id);
                return None;
            }
            if on(Control::Menu) {
                self.folder = 0;
                self.go(View::New);
                return None;
            }
        }
        match self.view {
            View::Open => self.open_input(board, keys, side, now),
            View::History => {
                self.past_input(board, keys, side, now);
                None
            }
            View::New => {
                self.folder_input(keys, side, now);
                None
            }
            View::Browse => {
                self.browse_input(keys, side);
                None
            }
            View::Brain => {
                self.brain_input(keys);
                None
            }
            View::Tv => {
                self.tv_input(keys, side);
                None
            }
        }
    }

    fn open_input(
        &mut self,
        board: &mut Board,
        keys: Keys,
        side: i32,
        now: Instant,
    ) -> Option<Leave> {
        let on = |control: Control| keys.pressed.contains(&control);
        self.list.step(keys.moved);
        if on(Control::Rb) {
            self.list.next_waiting(board);
        }
        self.list.refresh(board, now);
        if side != 0 {
            if self.list.has_options(board) {
                self.list.move_option(board, side);
            } else {
                self.step_filter(side, board, now);
            }
        }
        if on(Control::B) {
            return Some(Leave::Close);
        }
        let id = self.list.session(board).map(|s| s.id.clone())?;
        let asks = self.list.request(board).is_some();
        if on(Control::A) {
            self.tap = Some(now);
            if asks {
                self.list.press(board, now);
            } else {
                self.show(&id, board, now);
            }
        } else if on(Control::X) {
            if asks {
                self.list.reject(board, now);
            } else if self.confirmed(now) {
                self.tasks.push(Task::Close(id));
            }
        } else if on(Control::Y) {
            return self.speak(board);
        } else if self.list.hold.is_some() {
            self.list.holding(board, keys.a_down, now);
            // Let go early: only look at it.
            if !keys.a_down {
                self.show(&id, board, now);
            }
        }
        None
    }

    /// Some questions do not come as a request: they are read from the session itself.
    fn look(&mut self, board: &Board, id: &str, now: Instant) {
        let Some(session) = board.get(id).filter(|s| s.asks_elsewhere()) else {
            self.look_at = None;
            return;
        };
        // The request may be about to arrive.
        let recent = crate::sessions::unix_ms().saturating_sub(session.since) < 1500;
        if recent || self.looking || self.look_at.is_some_and(|at| now < at) {
            return;
        }
        self.looking = true;
        self.tasks.push(Task::Question(id.to_string()));
    }

    /// Shows what a new agent asks before it starts.
    pub fn ask_first(&mut self, job: &str, menu: Option<Menu>) {
        if menu.is_some() && self.started.as_deref() == Some(job) {
            if self.chat.is_some() {
                self.leave_chat();
            }
            self.voice = None;
            self.sheet = None;
            self.asked = None;
            self.menu = menu;
        }
    }

    /// Shows whether to trust the folder where an agent is about to start.
    pub fn ask_trust(&mut self, menu: Menu) -> bool {
        if self.starting && self.menu.is_none() {
            self.voice = None;
            self.sheet = None;
            self.asked = None;
            self.menu = Some(menu);
            return true;
        }
        false
    }

    /// No longer waits for the new agent.
    pub fn forget_started(&mut self) {
        self.starting = false;
        self.started = None;
    }

    /// Whether a question keeps this from being a key for it.
    fn question_input(&mut self, keys: Keys, now: Instant) -> bool {
        let since = *self.asked.get_or_insert(now);
        if keys.pressed.contains(&Control::B) {
            // It stays unanswered: Esc would be a no.
            if self.started.is_some() || self.starting {
                self.forget_started();
                self.menu = None;
                self.asked = None;
            } else {
                self.leave_chat();
            }
            return true;
        }
        // A press meant for what was there before.
        now.duration_since(since) < SETTLE
    }

    fn chat_input(
        &mut self,
        board: &mut Board,
        keys: Keys,
        side: i32,
        now: Instant,
    ) -> Option<Leave> {
        let on = |control: Control| keys.pressed.contains(&control);
        let chat = self.chat.as_mut()?;
        chat.point(keys.mouse);
        chat.scroll_by(keys.moved);
        let asks = self.list.has_options(board) && chat.past.is_none();
        if side != 0 && !asks && !chat.step(side) {
            self.note = Some(t!("panel.nothing_to_choose").into());
        }
        if on(Control::B) {
            if chat.focus.take().is_none() {
                self.leave_chat();
            }
            return None;
        }
        if keys.layer && on(Control::Y) {
            self.tasks.extend(match chat.thing() {
                Some(thing) => Some(copy(thing)),
                None => self.answer().map(Task::Copy),
            });
            return None;
        }
        let clicks = keys.rt && !keys.layer && chat.pointed;
        if ((on(Control::A) && !keys.layer) || clicks)
            && let Some(thing) = chat.thing().cloned()
        {
            // Pressed twice, it opens once.
            let again = self
                .tap
                .replace(now)
                .is_some_and(|at| now.duration_since(at) < DOUBLE_A);
            (self.approve, self.choose) = (None, false);
            if !again {
                self.tasks.extend(chat.act(thing, now));
            }
            return None;
        }
        // In a past one there is nothing else for A to do.
        if on(Control::A) && chat.past.is_some() && !chat.step(-1) {
            self.note = Some(t!("panel.nothing_to_choose").into());
        }
        if let Some(past) = &chat.past {
            if keys.layer && on(Control::Menu) {
                let moving = Moving::from(past);
                self.choose_space(moving);
                return None;
            }
            if on(Control::Y) {
                let start = Start {
                    config: past.config.clone(),
                    folder: past.folder.clone(),
                    resume: Some(past.id.clone()),
                };
                self.dictate(start);
            } else if on(Control::X) && !keys.layer {
                self.tell_answer();
            }
            return None;
        }
        let id = chat.id.clone();
        self.look(board, &id, now);
        self.list.move_option(board, side);
        let waits = board.get(&id).is_some_and(|s| s.state() == State::Waiting);
        if keys.layer && on(Control::Menu) {
            self.open_options(board, &id);
            return None;
        }
        if keys.layer && (on(Control::A) || on(Control::X)) {
            if waits || self.sending {
                return None;
            }
            if on(Control::A) {
                self.tasks.push(Task::Paste);
            } else {
                self.open_messages(board, &id);
            }
            return None;
        }
        let shoots = keys.rt && keys.layer;
        if (on(Control::Menu) || shoots) && !waits && !self.sending {
            let background = board.get(&id).and_then(|s| s.job.clone());
            let Some(job) = background else {
                self.note = Some(t!("panel.only_background").into());
                return None;
            };
            if shoots {
                self.open_sheet(Kind::Shots);
            } else {
                self.open_sheet(Kind::Commands);
                if self.commands.is_none() {
                    let commands = Task::Commands(job.config, job.cwd.into());
                    self.tasks.push(commands);
                }
            }
            return None;
        }
        if on(Control::A) {
            let second = self.tap.take();
            self.choose = false;
            if second.is_some_and(|at| now.duration_since(at) < DOUBLE_A) {
                return Some(Leave::Go(id));
            }
            if !waits
                && !self.sending
                && let Some(shot) = self.shot.take()
            {
                self.type_in(shot.file.to_string_lossy().into_owned());
                return None;
            }
            self.tap = Some(now);
            self.approve = self.list.request(board);
            self.choose = !waits;
        } else if on(Control::X) {
            if self.shot.is_some() && !waits {
                self.shot = None;
            } else if self.list.request(board).is_some() {
                self.list.reject(board, now);
            } else if board
                .get(&id)
                .is_some_and(|s| s.state() == State::Working && s.job.is_some())
            {
                self.tasks.push(Task::Interrupt(id));
            } else {
                self.tell_answer();
            }
        } else if on(Control::Y) {
            return self.speak(board);
        } else if on(Control::Rb) {
            self.list.next_waiting(board);
            let next = self.list.order.get(self.list.selected).cloned();
            if let Some(next) = next.filter(|n| *n != id) {
                self.show(&next, board, now);
            }
        }
        // One A approves, once it is not the first of two.
        let waited = self
            .tap
            .is_some_and(|at| now.duration_since(at) >= DOUBLE_A);
        if waited
            && let Some(request) = self.approve.take()
            && Some(request) == self.list.request(board)
        {
            self.list.accept(board, now);
            // The time it was already down counts.
            if self.list.hold.is_some() {
                self.list.hold = self.tap;
            }
        }
        if waited
            && std::mem::take(&mut self.choose)
            && let Some(chat) = &mut self.chat
            && chat.focus.is_none()
            && !chat.step(-1)
        {
            self.note = Some(t!("panel.nothing_to_choose").into());
        }
        self.list.holding(board, keys.a_down, now);
        None
    }

    /// The last thing Claude said in the open conversation.
    pub fn answer(&self) -> Option<String> {
        let page = self.chat.as_ref()?.page.as_ref()?;
        page.answer().map(String::from)
    }

    /// The conversation on screen: a session's, or an agent's of the brain.
    pub fn showing(&self) -> Option<&Chat> {
        self.chat.as_ref().or(self.agents.chat.as_ref())
    }

    pub fn showing_mut(&mut self) -> Option<&mut Chat> {
        reading(&mut self.chat, &mut self.agents)
    }

    /// A file is read as a conversation is; B closes it.
    fn reader_input(&mut self, keys: Keys, side: i32, now: Instant) {
        let on = |control: Control| keys.pressed.contains(&control);
        let Some(chat) = reading(&mut self.chat, &mut self.agents) else {
            return;
        };
        let Some(file) = &mut chat.reader else {
            return;
        };
        file.point(keys.mouse);
        file.scroll_by(keys.moved);
        if side != 0 && !file.step(side) {
            self.note = Some(t!("panel.nothing_to_choose").into());
        }
        if on(Control::B) {
            if file.focus.take().is_none() {
                chat.reader = None;
            }
        } else if on(Control::Y) {
            let whole = file.page.as_ref().and_then(|p| p.answer());
            let whole = whole.map(|t| Task::Copy(t.to_string()));
            self.tasks.extend(file.thing().map(copy).or(whole));
        } else if on(Control::X) && file.run().is_some_and(|r| r.end() == End::Running) {
            file.run().into_iter().for_each(Run::stop);
        } else if on(Control::A)
            && file.focus.is_none()
            && let Some(run) = file.run().filter(|r| r.end() != End::Running)
        {
            // Only where a message can be sent.
            if self.options.contains(&Pick::Aside) {
                self.tell = Some(run.told());
                chat.reader = None;
                self.sheet = None;
            }
        } else if on(Control::X) && file.agent.is_none() {
            let show = file.file.clone().map(Thing::File);
            self.tasks.extend(show.map(Task::Visit));
        } else if (on(Control::A) || (keys.rt && !keys.layer && file.pointed))
            && let Some(thing) = file.thing().cloned()
        {
            let again = self
                .tap
                .replace(now)
                .is_some_and(|at| now.duration_since(at) < DOUBLE_A);
            if !again {
                // Pictures open over the conversation, where the viewer is.
                self.tasks.extend(match thing {
                    Thing::Picture(_) => chat.act(thing, now),
                    _ => file.act(thing, now),
                });
            }
        }
    }

    /// The triggers zoom, the stick moves over it, and ← → go to the other pictures.
    fn viewer_input(&mut self, keys: Keys, now: Instant) {
        let on = |control: Control| keys.pressed.contains(&control);
        let Some(chat) = reading(&mut self.chat, &mut self.agents) else {
            return;
        };
        let Some(viewer) = &mut chat.viewer else {
            return;
        };
        let time = now.duration_since(viewer.moved).as_secs_f32().min(0.05);
        viewer.moved = now;
        if on(Control::B) {
            chat.viewer = None;
            return;
        }
        if on(Control::Y) {
            self.tasks.push(Task::CopyPicture(viewer.file.clone()));
        } else if on(Control::A) {
            viewer.zoom = if viewer.zoom > 1.0 { 1.0 } else { 2.0 };
        } else if keys.rt {
            viewer.zoom = (viewer.zoom * 1.5).min(LARGEST);
        } else if keys.lt {
            viewer.zoom = (viewer.zoom / 1.5).max(1.0);
        }
        if viewer.zoom <= 1.0 {
            viewer.center = (0.5, 0.5);
            let side = i32::from(on(Control::Right)) - i32::from(on(Control::Left));
            let things = chat.page.as_ref().map_or(&[][..], |p| &p.things);
            let at = chat.focus.unwrap_or(0);
            let next = match side {
                1 => things.iter().enumerate().skip(at + 1).find_map(picture),
                -1 => things.iter().enumerate().take(at).rev().find_map(picture),
                _ => None,
            };
            if let Some((at, file)) = next {
                chat.focus = Some(at);
                chat.viewer = Some(Viewer::new(file.clone(), now));
            }
            return;
        }
        let half = 0.5 / viewer.zoom;
        let step = |v: f32| {
            let v = if v.abs() < 0.14 { 0.0 } else { v * v.abs() };
            v * 1.4 * time / viewer.zoom
        };
        let (x, y) = viewer.center;
        viewer.center = (
            (x + step(keys.stick.0)).clamp(half, 1.0 - half),
            (y - step(keys.stick.1)).clamp(half, 1.0 - half),
        );
    }

    /// Lists what waits for Claude, what you said here and what you wrote before in this folder.
    fn open_messages(&mut self, board: &Board, id: &str) {
        let session = board.get(id);
        let Some(job) = session.and_then(|s| s.job.clone()) else {
            self.note = Some(t!("panel.only_background").into());
            return;
        };
        let works = session.is_some_and(|s| s.state() == State::Working);
        let page = self.chat.as_ref().and_then(|c| c.page.clone());
        let sent = page.iter().flat_map(|p| p.sent.iter().rev());
        // What still waited when its session ended was never read.
        let shown = sent.filter(|s| works || !s.waits);
        // A command is run again from its own list.
        let shown = shown.filter(|s| !s.text.starts_with('/'));
        let written = shown.map(|s| Written {
            sent: s.clone(),
            here: true,
        });
        self.written = written.collect();
        self.written.sort_by_key(|w| !w.sent.waits);
        self.message = 0;
        self.open_sheet(Kind::Messages);
        self.tasks.push(Task::Written(job.config, job.cwd.into()));
    }

    /// What you wrote in this folder was looked up.
    pub fn set_written(&mut self, before: Vec<Sent>) {
        let open = |s: Sheet| matches!(s.kind, Kind::Messages | Kind::Ways);
        if !self.sheet.is_some_and(open) {
            return;
        }
        self.written.retain(|w| w.here);
        for sent in before {
            if self.written.iter().all(|w| w.sent.text != sent.text) {
                self.written.push(Written { sent, here: false });
            }
        }
    }

    /// The ways to go back to the message chosen.
    pub fn ways(&self) -> &'static [Way] {
        let chosen = self.written.get(self.message);
        if chosen.is_some_and(|w| w.sent.edits) {
            &[Way::Talk, Way::Both, Way::Code, Way::From, Way::UpTo]
        } else {
            &[Way::Talk, Way::From, Way::UpTo]
        }
    }

    fn back_to(&self, way: Way) -> Option<Back> {
        let chosen = &self.written.get(self.message)?.sent;
        let page = self.chat.as_ref()?.page.clone()?;
        let at = page.sent.iter().rposition(|s| s == chosen)?;
        Some(Back {
            text: chosen.text.clone(),
            at: chosen.at,
            later: page.sent[at + 1..].iter().map(|s| s.text.clone()).collect(),
            way,
        })
    }

    fn messages_input(&mut self, board: &mut Board, keys: Keys, at: usize) -> Option<Leave> {
        let on = |control: Control| keys.pressed.contains(&control);
        let chosen = self.written.get(at)?.clone();
        self.message = at;
        if on(Control::A) && chosen.sent.waits {
            self.sheet = None;
            return self.write(board, String::new(), First::Queue, None);
        }
        if on(Control::A) && chosen.here {
            let id = self.chat.as_ref().map(|c| c.id.clone())?;
            let works = board.get(&id).is_some_and(|s| s.state() == State::Working);
            if works {
                self.note = Some(t!("panel.stop_first").into());
            } else {
                self.open_sheet(Kind::Ways);
            }
        } else if on(Control::A) || (on(Control::Y) && !chosen.sent.waits) {
            self.sheet = None;
            return self.write(board, String::new(), First::Text(chosen.sent.text), None);
        }
        None
    }

    fn ways_input(&mut self, board: &mut Board, at: usize, now: Instant) -> Option<Leave> {
        let way = *self.ways().get(at)?;
        // The files are left as they were at once, so it asks.
        if way == Way::Code && !self.confirmed(now) {
            return None;
        }
        self.sure = None;
        let back = self.back_to(way);
        self.sheet = None;
        let Some(back) = back else {
            self.note = Some(t!("panel.message_gone").into());
            return None;
        };
        if matches!(way, Way::Talk | Way::Both) {
            // Nothing changes until it is sent again.
            let first = First::Text(back.text.clone());
            return self.write(board, String::new(), first, Some(back));
        }
        let id = self.chat.as_ref()?.id.clone();
        self.sending = true;
        self.tasks.push(Task::Back(id, back));
        None
    }

    fn open_sheet(&mut self, kind: Kind) {
        self.tap = None;
        self.sheet = Some(Sheet {
            kind,
            at: 0,
            letters: None,
        });
    }

    fn type_in(&mut self, text: String) {
        if let Some(chat) = &self.chat {
            self.sending = true;
            self.tasks.push(Task::Type(chat.id.clone(), text));
        }
    }

    /// How many rows the open list has.
    pub fn sheet_len(&self) -> usize {
        let commands = self.commands.as_ref();
        match self.sheet.map(|s| s.kind) {
            Some(Kind::Commands) => commands.map_or(0, |c| c.list.len()),
            Some(Kind::Models) => commands.map_or(0, |c| c.models.len()),
            Some(Kind::Shots) => SHOTS.len(),
            Some(Kind::Messages) => self.written.len(),
            Some(Kind::Ways) => self.ways().len(),
            Some(Kind::Options) => self.options.len(),
            Some(kind @ (Kind::Spaces | Kind::Space | Kind::Accounts | Kind::Move)) => {
                self.space_rows(kind)
            }
            Some(Kind::Modes) => Mode::ALL.len(),
            Some(Kind::Efforts) => EFFORTS.len(),
            Some(Kind::Console) => self.console.len() + usize::from(self.last_run().is_some()),
            // Then, another one and the ones in the cloud.
            Some(Kind::Scheduled) => self.scheduled.as_ref().map_or(0, |l| l.len() + 2),
            None => 0,
        }
    }

    /// The letters of the commands listed from A to Z.
    pub fn letters(&self) -> Vec<(char, usize)> {
        let Some(commands) = &self.commands else {
            return Vec::new();
        };
        let names = commands.list.iter().skip(commands.used);
        crate::letters::of(names.map(|c| &*c.name), commands.used)
    }

    fn sheet_input(&mut self, board: &mut Board, keys: Keys, now: Instant) -> Option<Leave> {
        let on = |control: Control| keys.pressed.contains(&control);
        let last = self.sheet_len().saturating_sub(1);
        let letters = self.letters();
        let sheet = self.sheet.as_mut()?;
        if let Some(column) = &mut sheet.letters {
            if keys.moved != 0 {
                sheet.at = column.step(keys.moved, &letters);
            }
            if on(Control::B) {
                sheet.at = column.cancel();
            }
            if on(Control::A) || on(Control::B) || on(Control::Right) {
                sheet.letters = None;
            }
            return None;
        }
        sheet.at = sheet
            .at
            .saturating_add_signed(keys.moved as isize)
            .min(last);
        let Sheet { kind, at, .. } = *sheet;
        if keys.moved != 0 {
            self.firm = None;
        }
        if on(Control::B) {
            self.sheet = None;
            self.firm = None;
            if matches!(kind, Kind::Space | Kind::Accounts) {
                self.open_spaces();
                return None;
            }
            if std::mem::take(&mut self.from_options) {
                self.open_sheet(Kind::Options);
                if let Some(sheet) = &mut self.sheet {
                    sheet.at = self.option;
                }
            } else if kind == Kind::Models {
                self.open_sheet(Kind::Commands);
            } else if kind == Kind::Ways {
                self.sure = None;
                self.open_sheet(Kind::Messages);
                if let Some(sheet) = &mut self.sheet {
                    sheet.at = self.message;
                }
            }
            return None;
        }
        match kind {
            Kind::Messages => return self.messages_input(board, keys, at),
            Kind::Ways if on(Control::A) => return self.ways_input(board, at, now),
            Kind::Options if on(Control::A) => self.pick(at),
            Kind::Modes if on(Control::A) => {
                let mode = *Mode::ALL.get(at)?;
                let id = self.chat.as_ref()?.id.clone();
                self.close_sheet();
                self.sending = true;
                self.tasks.push(Task::Mode(id, mode));
            }
            Kind::Efforts if on(Control::A) => {
                let level = EFFORTS.get(at)?;
                self.close_sheet();
                self.type_in(format!("/effort {level}"));
            }
            Kind::Console => self.console_input(keys, at, now),
            Kind::Spaces | Kind::Space | Kind::Accounts | Kind::Move => {
                self.space_input(kind, keys, at, board, now);
            }
            Kind::Scheduled if on(Control::A) => self.launch(at),
            Kind::Commands => return self.command_input(board, keys, at, &letters),
            Kind::Models if on(Control::A) => {
                let commands = self.commands.as_ref();
                let model = commands.and_then(|c| c.models.get(at))?.value.clone();
                self.sheet = None;
                self.type_in(format!("/model {model}"));
            }
            Kind::Shots if on(Control::A) => {
                self.sheet = None;
                match SHOTS[at] {
                    Source::Zone(zone) => {
                        self.zone = Some(Selection::new(zone, Instant::now()));
                    }
                    source => self.shoot(source),
                }
            }
            _ => {}
        }
        None
    }

    fn command_input(
        &mut self,
        board: &mut Board,
        keys: Keys,
        at: usize,
        letters: &[(char, usize)],
    ) -> Option<Leave> {
        let on = |control: Control| keys.pressed.contains(&control);
        let sheet = self.sheet.as_mut()?;
        if on(Control::Left) {
            sheet.letters = Letters::open(letters, at);
        } else if keys.lt {
            // After the last letter, the first again.
            let next = letters.iter().map(|(_, i)| *i).find(|i| *i > at);
            sheet.at = next.unwrap_or(0);
        }
        let list = &self.commands.as_ref()?.list;
        let command = list.get(at).map(|c| c.name.clone());
        if on(Control::A) {
            match command.as_deref() {
                None => {}
                Some("model") => self.open_sheet(Kind::Models),
                Some(name) => {
                    self.sheet = None;
                    self.type_in(format!("/{name}"));
                }
            }
        } else if on(Control::Y)
            && let Some(name) = command
        {
            self.sheet = None;
            let id = self.chat.as_ref()?.id.clone();
            if board.get(&id).is_some_and(|s| s.job.is_some()) {
                let aim = Aim::Session(id);
                if crate::typing::text(&aim.key()).is_empty() {
                    crate::typing::set(&aim.key(), format!("/{name} "));
                }
                self.dictate_into(aim);
                return None;
            }
            return self.speak(board);
        }
        None
    }

    /// Lists what can be done with this conversation.
    fn open_options(&mut self, board: &Board, id: &str) {
        let Some(session) = board.get(id) else { return };
        let mut list = Vec::new();
        let asks = session.state() == State::Waiting;
        let free = session.job.is_some() && !asks && !self.sending;
        if self.has_answer() && self.chat.as_ref().is_some_and(|c| c.id == id) {
            list.push(Pick::Listen);
        }
        if free {
            list.extend([Pick::Mode, Pick::Effort, Pick::Model, Pick::Compact]);
        }
        // Worth reading before approving something, too.
        if !session.cwd.as_os_str().is_empty() {
            list.extend([Pick::Changes, Pick::Console]);
        }
        list.extend((0..session.pulls.len().min(PULLS)).map(Pick::Pull));
        if free {
            list.extend([Pick::Aside, Pick::Fork, Pick::Rename]);
        }
        if session.job.is_some() {
            list.push(Pick::Pin);
        }
        list.push(Pick::Move);
        if free {
            list.push(Pick::Scheduled);
        }
        self.options = list;
        self.session = Some(session.clone());
        self.from_options = false;
        self.open_sheet(Kind::Options);
        if !session.pulls.is_empty() {
            let pulls = session.pulls.iter().take(PULLS).cloned().collect();
            self.tasks.push(Task::Checks(pulls));
        }
    }

    fn close_sheet(&mut self) {
        self.sheet = None;
        self.from_options = false;
    }

    /// Opens a list from the options, on this row.
    fn go_into(&mut self, kind: Kind, at: usize) {
        self.from_options = true;
        self.open_sheet(kind);
        if let Some(sheet) = &mut self.sheet {
            sheet.at = at;
        }
    }

    /// Whether the open conversation has an answer to be heard.
    pub fn has_answer(&self) -> bool {
        let page = self.chat.as_ref().and_then(|c| c.page.as_ref());
        cfg!(target_os = "macos") && page.is_some_and(|p| p.answer().is_some())
    }

    /// Says in short the last answer of the open conversation, or stops saying it.
    fn tell_answer(&mut self) {
        if crate::recap::hush() {
            crate::media::voice(false);
            return;
        }
        let chat = self.chat.as_ref();
        let answer = chat.and_then(|c| Some((c.page.as_ref()?.answer()?, &c.config)));
        if let Some((answer, config)) = answer.filter(|_| self.has_answer()) {
            let what = crate::recap::Tell::Answer(answer.to_string());
            crate::recap::tell(what, None, config.clone());
        }
    }

    /// Does the option in this row.
    fn pick(&mut self, at: usize) {
        self.option = at;
        let (Some(pick), Some(session)) = (self.options.get(at).copied(), self.session.clone())
        else {
            return;
        };
        let id = session.id.clone();
        match pick {
            Pick::Listen => {
                self.close_sheet();
                self.tell_answer();
            }
            Pick::Mode => {
                let mode = self.mode();
                let at = Mode::ALL.iter().position(|m| Some(*m) == mode);
                self.go_into(Kind::Modes, at.unwrap_or(0));
            }
            Pick::Effort => {
                let effort = self.status().map(|s| s.effort.clone()).unwrap_or_default();
                let at = EFFORTS.iter().position(|e| **e == effort);
                self.go_into(Kind::Efforts, at.unwrap_or(0));
            }
            Pick::Model => {
                if let Some(job) = session.job.filter(|_| self.commands.is_none()) {
                    self.tasks.push(Task::Commands(job.config, job.cwd.into()));
                }
                self.go_into(Kind::Models, 0);
            }
            Pick::Compact => {
                self.close_sheet();
                self.type_in("/compact".into());
            }
            Pick::Changes => self.tasks.push(Task::Changes(session.cwd)),
            Pick::Console => {
                let page = self.chat.as_ref().and_then(|c| c.page.clone());
                let before = page.map(|p| p.commands()).unwrap_or_default();
                self.console = crate::console::choices(&session.cwd, &before);
                self.go_into(Kind::Console, 0);
            }
            Pick::Pull(at) => {
                let link = session.pulls.get(at).map(|p| Thing::Link(p.url.clone()));
                self.tasks.extend(link.map(Task::Visit));
            }
            Pick::Aside => self.ask(Purpose::After("/btw", id), session.job),
            Pick::Rename => self.ask(Purpose::After("/rename", id), session.job),
            Pick::Fork => {
                let at = self.spaces.of(&id, &session.config);
                self.starts_in = at.and_then(|at| self.spaces.list.get(at)).cloned();
                self.close_sheet();
                self.sending = true;
                self.tasks.push(Task::Fork(id));
            }
            Pick::Pin => {
                let Some(job) = session.job else { return };
                let on = !session.pinned;
                self.close_sheet();
                self.reorder = true;
                self.note = Some(
                    if on {
                        t!("panel.pinned")
                    } else {
                        t!("panel.unpinned")
                    }
                    .into(),
                );
                self.tasks.push(Task::Pin(job.config, job.id, on));
            }
            Pick::Move => self.choose_space(Moving::of(&session)),
            Pick::Scheduled => {
                self.scheduled = None;
                self.tasks.push(Task::Scheduled);
                self.go_into(Kind::Scheduled, 0);
            }
        }
    }

    /// Listens to a phrase that goes with a command.
    fn ask(&mut self, purpose: Purpose, job: Option<crate::sessions::Job>) {
        if job.is_some() {
            self.close_sheet();
            self.dictate_into(Aim::Words(purpose));
        }
    }

    /// Listens to a phrase that belongs to no session.
    fn ask_here(&mut self, purpose: Purpose) {
        self.dictate_into(Aim::Words(purpose));
    }

    /// What was said is there: looks for it, or sends it after its command.
    fn use_words(&mut self, purpose: Purpose, words: &str) {
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        match purpose {
            Purpose::Search => {
                self.go(View::History);
                self.past_selected = 0;
                self.found = Some(Found {
                    words: words.clone(),
                    list: None,
                });
                self.tasks.push(Task::Search(words));
            }
            Purpose::Watch => {
                self.remote.searching();
                self.tasks.push(Task::Tv(crate::tv::Command::Search(words)));
            }
            Purpose::Agent(id) => {
                use crate::brain::remote::Command;
                self.tasks.push(Task::Brain(match id {
                    Some(id) => Command::Tell(id, words),
                    None => Command::Start(words),
                }));
            }
            Purpose::NewSpace(config) => self.new_space(config, &words),
            Purpose::NameSpace(id) => self.name_space(&id, &words),
            Purpose::After(command, id) => {
                // A name is not a sentence.
                let words = match command {
                    "/rename" => words.trim_end_matches('.'),
                    _ => &words,
                };
                self.sending = true;
                self.tasks
                    .push(Task::Type(id, format!("{command} {words}")));
            }
        }
    }

    /// The search ended, unless another one began.
    pub fn set_found(&mut self, words: &str, list: Vec<Past>) {
        if let Some(found) = self.found.as_mut().filter(|f| f.words == words) {
            found.list = Some(list);
        }
    }

    /// The last command run here, if it was in this conversation's folder.
    pub fn last_run(&self) -> Option<Run> {
        let folder = &self.session.as_ref()?.cwd;
        crate::console::last().filter(|r| r.folder == *folder)
    }

    fn console_input(&mut self, keys: Keys, at: usize, now: Instant) {
        let last = self.last_run();
        let press = keys.pressed.contains(&Control::A);
        let Some(at) = at.checked_sub(usize::from(last.is_some())) else {
            if press && let Some(run) = last {
                self.show_run(&run);
            }
            return;
        };
        let Some(choice) = self.console.get(at).cloned() else {
            return;
        };
        if press && choice.firm {
            self.firm = Some(now);
        }
        let held = self.firm.is_some_and(|at| now.duration_since(at) >= HOLD);
        if self.firm.is_some() && !keys.a_down && !press {
            self.firm = None;
        } else if held || (press && !choice.firm) {
            self.firm = None;
            if let Some(session) = &self.session {
                let run = Task::Run(choice.command, session.cwd.clone());
                self.tasks.push(run);
            }
            // Where it will be when you come back.
            if let Some(sheet) = &mut self.sheet {
                sheet.at = 0;
            }
        }
    }

    /// Shows a command and what it answers, from its end.
    pub fn show_run(&mut self, run: &Run) {
        let page = Page::of_run(&run.command, &run.text());
        if let Some(chat) = &mut self.chat {
            let mut reader = Chat::about(About::Run(run.clone()), page);
            reader.scroll = 0.0;
            chat.reader = Some(Box::new(reader));
        }
    }

    /// Asks for a scheduled task now, in its conversation or in this one.
    fn launch(&mut self, at: usize) {
        let Some(list) = &self.scheduled else { return };
        let Some(task) = list.get(at).cloned() else {
            if at > list.len() {
                self.tasks
                    .push(Task::Visit(Thing::Link(ROUTINES.to_string())));
            } else if let Some(session) = self.session.clone() {
                self.ask(Purpose::After("/loop", session.id), session.job);
            }
            return;
        };
        let here = self.chat.as_ref().map(|c| c.id.clone()).unwrap_or_default();
        let (id, name) = task.from.unwrap_or_else(|| (here.clone(), String::new()));
        self.close_sheet();
        if id == here {
            self.sending = true;
        } else {
            self.note = Some(t!("panel.asked_there", name = name));
        }
        self.tasks.push(Task::Type(id, task.prompt));
    }

    pub fn status(&self) -> Option<&Status> {
        Some(&self.chat.as_ref()?.page.as_ref()?.status)
    }

    /// What the open conversation may do without asking.
    pub fn mode(&self) -> Option<Mode> {
        let id = &self.chat.as_ref()?.id;
        let written = self.status()?.mode;
        let mut left = self.modes.iter();
        let left = left.find(|(of, _, then)| of == id && *then == written);
        left.map(|(_, mode, _)| *mode).or(written)
    }

    /// It was changed from here.
    pub fn set_mode(&mut self, id: &str, mode: Mode) {
        self.modes.retain(|(of, ..)| of != id);
        if self.chat.as_ref().is_some_and(|c| c.id == id) {
            let written = self.status().and_then(|s| s.mode);
            self.modes.push((id.into(), mode, written));
        }
    }

    pub fn set_checks(&mut self, url: String, checks: Checks) {
        self.checks.retain(|(of, _)| *of != url);
        self.checks.push((url, checks));
    }

    /// A pull request as «#12 checks passed».
    pub fn pull(&self, pull: &Pull) -> String {
        let of = self.checks.iter().find(|(url, _)| *url == pull.url);
        match of {
            Some((_, checks)) => format!("{} {}", pull.number, checks.name()),
            None => pull.number.clone(),
        }
    }

    fn shoot(&mut self, source: Source) {
        // Its own window is not in the picture of another one.
        self.hidden = source != Source::Window;
        self.tasks.push(Task::Shoot(source));
    }

    /// A picture was taken, or not.
    pub fn set_shot(&mut self, shot: Option<Shot>) {
        self.hidden = false;
        self.shot = shot.filter(|_| self.chat.is_some());
    }

    fn zone_input(&mut self, keys: Keys, now: Instant) {
        let on = |control: Control| keys.pressed.contains(&control);
        let Some(selection) = &mut self.zone else {
            return;
        };
        selection.follow(keys, now);
        let zone = selection.zone;
        if on(Control::A) {
            self.zone = None;
            self.shoot(Source::Zone(zone));
        } else if on(Control::B) {
            self.zone = None;
            self.open_sheet(Kind::Shots);
        }
    }

    fn past_input(&mut self, board: &mut Board, keys: Keys, side: i32, now: Instant) {
        let on = |control: Control| keys.pressed.contains(&control);
        self.step_filter(side, board, now);
        let list = self.shown_past(board);
        let last = list.len().saturating_sub(1);
        let mut at = self
            .past_selected
            .saturating_add_signed(keys.moved as isize)
            .min(last);
        if on(Control::Rb) {
            let day = |i: usize| list.get(i).map(|p| Day::of(p.at));
            at = (at..list.len())
                .find(|i| day(*i) != day(at))
                .unwrap_or_default();
        }
        let past = list.get(at).map(|p| (*p).clone());
        self.past_selected = at;
        if on(Control::B) {
            if self.found.take().is_some() {
                self.past_selected = 0;
            } else {
                self.go(View::Open);
            }
            return;
        }
        let Some(past) = past else { return };
        if (on(Control::A) || on(Control::Y)) && board.get(&past.id).is_some() {
            self.show(&past.id, board, now);
            return;
        }
        if on(Control::X) {
            let hide = past.away.is_none();
            let found = self.found.iter_mut().filter_map(|f| f.list.as_mut());
            let list = self.past.iter_mut().chain(found).flatten();
            for p in list.filter(|p| p.file == past.file) {
                p.away = hide.then_some(Away::Archived);
            }
            self.tasks.push(Task::PutAside(past.file, hide));
            return;
        }
        if on(Control::A) || on(Control::Y) {
            self.open_past(&past);
        }
        if on(Control::Y) {
            self.dictate(Start {
                config: past.config,
                folder: past.folder,
                resume: Some(past.id),
            });
        }
    }

    fn open_past(&mut self, past: &Past) {
        self.chat = Some(Chat {
            id: past.id.clone(),
            config: past.config.clone(),
            file: Some(past.file.clone()),
            past: Some(past.clone()),
            ..Chat::default()
        });
        self.tasks.push(Task::Read);
    }

    fn folder_input(&mut self, keys: Keys, side: i32, now: Instant) {
        let on = |control: Control| keys.pressed.contains(&control);
        self.folder = self
            .folder
            .saturating_add_signed(keys.moved as isize)
            .min(self.folders.len());
        if on(Control::B) {
            self.go(View::Open);
            return;
        }
        let many = self.many_spaces();
        let Some(folder) = self.folders.get_mut(self.folder) else {
            if on(Control::A) {
                // Next to the folder used last, where the others usually are.
                let near = self.folders.first().and_then(|f| f.path.parent());
                let near = near.map_or_else(crate::folders::home, Path::to_path_buf);
                self.go(View::Browse);
                self.enter(near, String::new());
            }
            return;
        };
        if side != 0 && many {
            folder.space = folder
                .space
                .saturating_add_signed(side as isize)
                .min(self.spaces.list.len() - 1);
            let path = folder.path.clone();
            self.choices
                .set_space(&path, &self.spaces.list[folder.space]);
            self.tasks.push(Task::Save(self.choices.clone()));
        }
        let (path, space) = (folder.path.clone(), folder.space);
        if on(Control::A) {
            if let Some(space) = self.spaces.list.get(space) {
                self.dictate(Start {
                    config: space.config.clone(),
                    folder: path,
                    resume: None,
                });
            }
        } else if on(Control::X) && self.confirmed(now) {
            self.choices.remove(&path);
            self.folders.remove(self.folder);
            self.tasks.push(Task::Save(self.choices.clone()));
        }
    }

    fn enter(&mut self, path: PathBuf, focus: String) {
        self.browse = Browse {
            path: path.clone(),
            ..Browse::default()
        };
        self.tasks.push(Task::Browse(path, focus));
    }

    /// A folder was read.
    pub fn set_names(&mut self, path: &Path, names: Vec<String>, focus: &str) {
        if self.browse.path == path {
            self.browse.selected = names.iter().position(|n| n == focus).unwrap_or(0);
            self.browse.names = Some(names);
        }
    }

    /// Whether the folder in focus is already on the list.
    pub fn is_listed(&self, name: &str) -> bool {
        let path = self.browse.path.join(name);
        self.folders.iter().any(|f| f.path == path)
    }

    fn browse_input(&mut self, keys: Keys, side: i32) {
        let on = |control: Control| keys.pressed.contains(&control);
        let names = self.browse.names.as_deref().unwrap_or_default();
        self.browse.selected = self
            .browse
            .selected
            .saturating_add_signed(keys.moved as isize)
            .min(names.len().saturating_sub(1));
        let name = names.get(self.browse.selected).cloned();
        if on(Control::B) {
            self.view = View::New;
        } else if side < 0 {
            if let Some(up) = self.browse.path.parent().map(Path::to_path_buf) {
                let here = crate::agents::file_name(&self.browse.path);
                self.enter(up, here);
            }
        } else if let Some(name) = name {
            let path = self.browse.path.join(&name);
            if side > 0 {
                self.enter(path, String::new());
            } else if on(Control::A) {
                if !self.is_listed(&name) {
                    self.choices.add(&path);
                    self.tasks.push(Task::Save(self.choices.clone()));
                    self.list_folders(Path::is_dir);
                }
                self.view = View::New;
                self.focus_folder(Some(&path));
            }
        }
    }

    /// Starts at the agent that waits for you, if one does.
    pub fn see_asking(&mut self) {
        let brain = crate::brain::view();
        let asks = |a: &&&crate::brain::Agent| a.state == crate::brain::State::Asks;
        if let Some(agent) = brain.agents().iter().find(asks) {
            self.view = View::Brain;
            (self.agents.id, self.agents.open) = (Some(agent.id), true);
        }
    }

    fn brain_input(&mut self, keys: Keys) {
        use crate::brain::remote::Outcome;
        match self.agents.input(&crate::brain::view(), &keys) {
            Outcome::Stay => {}
            Outcome::Leave => self.go(View::Open),
            Outcome::Listen(id) => self.ask_here(Purpose::Agent(id)),
            Outcome::Do(command) => self.tasks.push(Task::Brain(command)),
            Outcome::Move(id) => self.move_agent(id),
            Outcome::Use(task) => self.tasks.push(*task),
        }
    }

    fn tv_input(&mut self, keys: Keys, side: i32) {
        use crate::tv::remote::Outcome;
        match self.remote.input(&crate::tv::state(), &keys, side) {
            Outcome::Stay => {}
            Outcome::Leave => self.go(View::Open),
            Outcome::Listen => self.ask_here(Purpose::Watch),
            Outcome::Do(command) => self.tasks.push(Task::Tv(command)),
        }
    }

    /// Y on an open session. One in the background listens here; another, in its terminal.
    fn speak(&mut self, board: &mut Board) -> Option<Leave> {
        if self.sending {
            return None;
        }
        let session = self.list.session(board)?;
        if session.job.is_none() {
            return self.list.speak(board);
        }
        self.dictate_into(Aim::Session(session.id.clone()));
        None
    }

    /// Starts a message with the text that was copied. Nothing is sent yet.
    pub fn paste_text(&mut self, board: &mut Board) {
        let of = |c: &Chat| board.get(&c.id).cloned();
        let session = self.chat.as_ref().and_then(of);
        let ready = self.voice.is_none() && !self.sending;
        let Some(session) = session.filter(|s| ready && s.state() != State::Waiting) else {
            return;
        };
        if session.job.is_none() {
            self.note = Some(t!("panel.only_background").into());
            return;
        }
        let shot = self.shot.as_ref();
        let before = shot.map(|s| s.file.to_string_lossy().into_owned());
        self.write(board, before.unwrap_or_default(), First::Copied, None);
    }

    /// Writes a message in the open session, with something put before it, or going back first.
    fn write(
        &mut self,
        board: &mut Board,
        before: String,
        first: First,
        back: Option<Back>,
    ) -> Option<Leave> {
        let session = self.list.session(board)?.clone();
        let leave = self.list.speak(board)?;
        let Some(job) = session.job else {
            return Some(leave);
        };
        let taken = first == First::Queue;
        self.voice = Some(Voice {
            taken,
            sends: false,
            talk: Talk::start(Place {
                before,
                first,
                back,
                ..job.place()
            }),
            to: To::Session,
        });
        None
    }

    /// What you said goes as soon as it is written down.
    pub fn sends_what_you_say(&self) -> bool {
        self.voice.as_ref().is_some_and(|v| v.sends)
    }

    fn dictate(&mut self, start: Start) {
        self.dictate_into(Aim::Start(start));
    }

    /// Shows this voice, for the samples and the tests.
    pub fn sample_voice(&mut self, talk: Talk, start: Option<Start>) {
        self.voice = Some(Voice {
            talk,
            to: start.map_or(To::Session, |s| To::Draft(Aim::Start(s))),
            taken: false,
            sends: false,
        });
    }

    /// The buttons while talking: Y stops or goes on, A sends, X erases, RT (or LT + A) pastes, B
    /// cancels.
    fn talking(&mut self, board: &mut Board, keys: Keys) -> Option<Leave> {
        if let Some(leave) = self.add_said(board) {
            return leave;
        }
        let on = |control: Control| keys.pressed.contains(&control);
        let (a, b, y) = (on(Control::A), on(Control::B), on(Control::Y));
        let Voice { talk, to, .. } = self.voice.as_ref()?;
        let view = talk.view();
        if view.phase == Phase::Sent {
            let id = self.list.order.get(self.list.selected);
            crate::recap::sent(&view.text, true, id.map(String::as_str));
            (self.voice, self.shot) = (None, None);
        } else if view.phase == Phase::Returning {
            // Halfway back there is nothing to cancel.
        } else if b {
            self.voice = None;
        } else if matches!(view.phase, Phase::Failed | Phase::Draft) {
            let session = matches!(to, To::Session);
            if a && session {
                let id = self.list.order.get(self.list.selected).cloned();
                self.voice = None;
                return id.map(Leave::Speak);
            }
        } else if a && keys.layer {
            if matches!(to, To::Session) {
                talk.paste();
            }
        } else if a {
            talk.send();
            let trusts = view.phase == Phase::Trust;
            if let Some(voice) = self.voice.as_mut().filter(|_| !trusts) {
                voice.sends = true;
            }
        } else if y {
            talk.toggle();
        } else if on(Control::X) {
            talk.erase();
        }
        None
    }

    /// Whether Claude can be told about the command on screen.
    pub fn can_tell(&self) -> bool {
        self.options.contains(&Pick::Aside)
    }

    /// What the phrase being said is for, when it is not a message.
    pub fn purpose(&self) -> Option<&Purpose> {
        match &self.voice.as_ref()?.to {
            To::Draft(Aim::Words(purpose)) => Some(purpose),
            _ => None,
        }
    }

    /// Whether the voice that failed can be tried in the session's own terminal.
    pub fn has_terminal(&self) -> bool {
        matches!(
            self.voice,
            Some(Voice {
                to: To::Session,
                ..
            })
        )
    }
}

/// The pad's buttons as the keys of one of Claude's menus.
fn menu_input(menu: &Menu, keys: Keys) {
    let arrow: &'static [u8] = if keys.moved < 0 { b"\x1b[A" } else { b"\x1b[B" };
    for _ in 0..keys.moved.abs() {
        menu.press(arrow);
    }
    if keys.lt || keys.rt {
        menu.press(if keys.lt { b"\x1b[5~" } else { b"\x1b[6~" });
    }
    for control in keys.pressed {
        menu.press(match control {
            Control::Left => b"\x1b[D",
            Control::Right => b"\x1b[C",
            Control::A => b"\r",
            Control::B => b"\x1b",
            Control::X => b" ",
            Control::Rb => b"\t",
            _ => continue,
        });
    }
}

/// How long to wait before looking again for what a session asks.
pub const LOOK: Duration = Duration::from_secs(3);
/// A question that just showed up ignores the buttons this long.
const SETTLE: Duration = Duration::from_millis(700);

/// The part of the history a conversation is in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Day {
    Today,
    Yesterday,
    Week,
    Before,
}

impl Day {
    pub fn of(at: u64) -> Day {
        let day = |ms: u64| {
            let utc = i64::try_from(ms)
                .ok()
                .and_then(chrono::DateTime::from_timestamp_millis);
            utc.map(|t| t.with_timezone(&chrono::Local).date_naive())
        };
        let (Some(then), Some(today)) = (day(at), day(crate::sessions::unix_ms())) else {
            return Day::Before;
        };
        match (today - then).num_days() {
            ..=0 => Day::Today,
            1 => Day::Yesterday,
            2..=6 => Day::Week,
            _ => Day::Before,
        }
    }
}

/// A sample panel for `--panel=…`, over the board of `sessions::samples`.
pub fn sample(kind: &str, board: &mut Board, now: Instant) -> Screen {
    let accounts: Vec<Account> = [
        (".claude", t!("panel.sample_account_work")),
        (".claude-home", t!("panel.sample_account_home")),
    ]
    .map(|(config, name)| Account {
        config: config.into(),
        name: name.into(),
    })
    .into();
    for (i, s) in board.sessions.iter_mut().enumerate() {
        s.config
            .clone_from(&accounts[usize::from(i % 3 == 0)].config);
        s.job = Some(crate::sessions::Job {
            id: "sample".into(),
            config: s.config.clone(),
            cwd: String::new(),
        });
    }
    let mut screen = Screen::open(board, accounts, Choices::default(), now);
    let hour = 3_600_000;
    let ago = |hours: u64| crate::sessions::unix_ms().saturating_sub(hours * hour);
    let past = [
        (
            "padlab",
            1,
            3,
            t!("panel.sample_past_map"),
            t!("panel.sample_past_map_end"),
        ),
        (
            "server",
            0,
            5,
            t!("panel.sample_past_login"),
            t!("panel.sample_past_login_end"),
        ),
        (
            "videos",
            1,
            27,
            t!("panel.sample_past_script"),
            t!("panel.sample_past_script_end"),
        ),
        (
            "web-shop",
            0,
            74,
            t!("panel.sample_past_report"),
            t!("panel.sample_past_report_end"),
        ),
    ]
    .map(
        |(folder, account, hours, title, claude): (&str, usize, u64, &str, &str)| Past {
            id: format!("past-{folder}"),
            config: screen.spaces.list[account].config.clone(),
            file: PathBuf::new(),
            folder: Path::new("/work").join(folder),
            title: title.into(),
            you: t!("panel.sample_past_you").into(),
            claude: claude.into(),
            at: ago(hours),
            away: (account == 1).then_some(Away::Removed),
        },
    );
    let step = match kind {
        "question" => 1,
        "risky" => 2,
        "done" => 3,
        _ => 0,
    };
    screen.set_past(past.into(), |_| true);
    screen.list.step(step);
    screen.refresh(board, now);
    let lines = vec![
        Line::You(t!("panel.sample_chat_you").into()),
        Line::Work(crate::i18n::plural("history.edited", 3)),
        Line::Claude(t!("panel.sample_chat_claude").into()),
    ];
    let rich = matches!(
        kind,
        "rich" | "link" | "code" | "picture" | "viewer" | "file" | "agents"
    );
    let mut now_doing = None;
    let lines = if rich {
        let shot = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/screenshots/rumble.png");
        now_doing = Some(t!("history.editing", file = "panel.rs"));
        let mut all = lines;
        all.push(Line::Pictures {
            yours: true,
            files: vec![shot.into()],
        });
        all.push(Line::You(t!("panel.sample_rich_you").into()));
        all.push(Line::Claude(t!("panel.sample_rich_claude").into()));
        all
    } else {
        lines
    };
    match kind {
        "history" => screen.view = View::History,
        "search" => {}
        "brain" | "brain-agent" | "brain-done" | "brain-voice" | "brain-move" => {
            crate::brain::sample("panel");
            (screen.view, screen.brain) = (View::Brain, true);
            let view = crate::brain::view();
            let done = matches!(kind, "brain-done" | "brain-move");
            let shown = |a: &&&crate::brain::Agent| !done || a.state.is_over();
            screen.agents.id = view.agents().iter().find(shown).map(|a| a.id);
            if matches!(kind, "brain" | "brain-voice") {
                crate::conversation::sample();
                screen.agents.id = Some(crate::brain::VOICE);
            }
            let view = crate::brain::view();
            screen.agents.open = kind != "brain";
            screen.agents.read(&view);
            if kind == "brain-move" {
                screen.sample_spaces(kind);
            }
        }
        "tv" | "tv-screen" | "tv-found" | "tv-files" | "tv-code" => {
            use crate::tv::remote::{Page, Row};
            crate::tv::sample();
            (screen.view, screen.tv) = (View::Tv, true);
            (screen.remote.page, screen.remote.row) = match kind {
                "tv-screen" => (Page::Rows, Row::Mirror),
                "tv-found" => (Page::Found, Row::Say),
                "tv-files" => (Page::Files, Row::Send),
                "tv-code" => (Page::Code, Row::Pair),
                _ => (Page::Rows, Row::Volume),
            };
            (screen.remote.at, screen.remote.digit) = (1, 3);
            screen.remote.code = [4, 8, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        }
        "found" => {
            screen.view = View::History;
            screen.found = Some(Found {
                words: t!("panel.sample_words").into(),
                list: screen.past.clone().map(|mut l| l.split_off(2)),
            });
        }
        "hidden" => {
            screen.view = View::History;
            screen.with_away = true;
        }
        "new" | "trust" | "dictate" => screen.view = View::New,
        "browse" => {
            screen.view = View::Browse;
            let names = ["api", "blog", "padlab", "server", "shop"].map(String::from);
            screen.browse = Browse {
                path: crate::folders::home().join("projects"),
                names: Some(names.into()),
                selected: 1,
            };
        }
        "chat" | "talk" | "write" | "commands" | "letters" | "models" | "messages" | "ways"
        | "terminal" | "shots" | "shot" | "menu" | "asked" | "zone" | "idle" | "rich" | "link"
        | "code" | "picture" | "viewer" | "file" | "agents" | "steps" | "step" | "changes"
        | "run" | "options" | "modes" | "console" | "scheduled" | "aside" => {
            // The first one asks for something; the lists are for one that does not.
            let which = if matches!(kind, "chat" | "talk") {
                0
            } else {
                3
            };
            let id = screen.list.order[which].clone();
            screen.show(&id, board, now);
        }
        "past" => {
            screen.view = View::History;
            screen.chat = Some(Chat {
                past: screen.past.iter().flatten().next().cloned(),
                ..Chat::default()
            });
        }
        file if file.ends_with(".jsonl") => {
            let id = screen.list.order[3].clone();
            screen.show(&id, board, now);
        }
        _ => {}
    }
    if let Some(chat) = &mut screen.chat {
        // A real one, to look at it.
        let real = kind.ends_with(".jsonl");
        let page = if real {
            crate::history::read(Path::new(kind))
        } else {
            let agents = if kind == "agents" {
                crate::subagents::samples()
            } else {
                Vec::new()
            };
            let mut lines = lines;
            lines.extend(agents.iter().take(2).map(|a| Line::Agent {
                call: a.call.clone(),
                name: a.name.clone(),
            }));
            if matches!(kind, "steps" | "step") {
                lines.insert(2, Line::Steps(crate::steps::samples()));
                lines.remove(1);
            }
            Page {
                status: Status::sample(),
                ..Page::with_agents(lines, now_doing, &agents, true)
            }
        };
        let find = |found: fn(&Thing) -> bool| page.things.iter().position(found);
        chat.focus = match kind {
            "link" => find(|t| matches!(t, Thing::Link(_))),
            "code" => find(|t| matches!(t, Thing::Code(_))),
            "steps" => find(|t| matches!(t, Thing::Steps(_))),
            "picture" | "viewer" => find(|t| matches!(t, Thing::Picture(_))),
            _ => None,
        };
        chat.set_page(page);
        if kind == "file" {
            let file = concat!(env!("CARGO_MANIFEST_DIR"), "/src/letters.rs");
            let text = std::fs::read_to_string(file).unwrap_or_default();
            let page = Page::of_file(Path::new(file), &text);
            chat.reader = Some(Box::new(Chat::of_file(file.into(), page)));
        }
        match kind {
            "step" => {
                let page = Page::of_steps(&crate::steps::samples());
                chat.reader = Some(Box::new(Chat::about(About::Steps, page)));
            }
            "changes" => {
                let page = Page::of_changes(&crate::changes::sample_branch());
                chat.reader = Some(Box::new(Chat::about(About::Changes, page)));
            }
            _ => {}
        }
        if let ("viewer", Some(Thing::Picture(file))) = (kind, chat.thing()) {
            chat.viewer = Some(Viewer::new(file.clone(), now));
        }
    }
    screen.commands = Some(sample_commands());
    (screen.orders, screen.brain) = (true, true);
    if kind == "write" {
        screen.take_keyboard(board, false);
        if let Some(aim) = screen.aim(board) {
            crate::typing::set(&aim.key(), t!("panel.sample_written").into());
        }
    }
    match kind {
        "commands" | "letters" => screen.open_sheet(Kind::Commands),
        "models" => screen.open_sheet(Kind::Models),
        "messages" | "ways" => {
            let one = |text: &str, hours, waits, edits, here| Written {
                sent: Sent {
                    text: text.into(),
                    at: ago(hours),
                    waits,
                    edits,
                },
                here,
            };
            screen.written = vec![
                one(t!("panel.sample_message_waits"), 0, true, false, true),
                one(t!("panel.sample_chat_you"), 1, false, true, true),
                one(t!("panel.sample_message_here"), 2, false, true, true),
                one(t!("panel.sample_message_before"), 26, false, false, false),
            ];
            screen.message = 1;
            screen.open_sheet(if kind == "ways" {
                Kind::Ways
            } else {
                Kind::Messages
            });
        }
        "options" | "modes" | "console" | "scheduled" | "run" => {
            let id = screen.list.order[3].clone();
            let url = "https://github.com/shop/web/pull/12";
            if let Some(session) = board.sessions.iter_mut().find(|s| s.id == id) {
                session.cwd = "/work/shop".into();
                session.pulls = vec![Pull {
                    url: url.into(),
                    number: "#12".into(),
                    state: None,
                }];
            }
            screen.set_checks(url.into(), Checks::Passed);
            screen.open_options(board, &id);
            let before = ["cargo test cart".to_string(), "cargo fmt".into()];
            screen.console = crate::console::choices(Path::new("/work/shop"), &before);
            let task = |title: &str, when: &str| Scheduled {
                title: title.into(),
                prompt: title.into(),
                when: when.into(),
                from: Some(("a".into(), t!("panel.sample_past_login").into())),
            };
            screen.scheduled = Some(vec![task(
                t!("panel.sample_task"),
                t!("panel.sample_task_when"),
            )]);
            match kind {
                "modes" => screen.go_into(Kind::Modes, 1),
                "console" => screen.go_into(Kind::Console, 1),
                "scheduled" => screen.go_into(Kind::Scheduled, 0),
                "run" => {
                    let out = "running 12 tests\ntest cart::adds_shipping ... FAILED\n\ntest result: FAILED. 11 passed; 1 failed";
                    screen.show_run(&Run::sample("cargo test cart", out, 101));
                }
                _ => {}
            }
        }
        "spaces" | "space" | "move" | "spaces-open" | "spaces-history" => {
            screen.sample_spaces(kind)
        }
        "shots" => screen.open_sheet(Kind::Shots),
        "setup" => {
            screen.view = View::New;
            let mut menu = Menu::sample(crate::menu::TRUST).0;
            menu.question = true;
            screen.menu = Some(menu);
        }
        "asked" => screen.menu = Some(crate::menu::sample_question()),
        "menu" => screen.menu = Some(Menu::sample(crate::menu::SAMPLE).0),
        "zone" => screen.zone = Some(Selection::new(Zone::default(), now)),
        "shot" => {
            let (width, height) = (160, 100);
            let pixel = |i: usize| [90, 70 + u8::try_from(i / width).unwrap_or(0), 160, 255];
            screen.shot = Some(Shot {
                file: PathBuf::new(),
                size: [width, height],
                pixels: Arc::new((0..width * height).flat_map(pixel).collect()),
            });
        }
        _ => {}
    }
    if kind == "letters" {
        let letters = screen.letters();
        if let Some(sheet) = &mut screen.sheet {
            sheet.letters = Letters::open(&letters, letters[2].1);
            sheet.at = letters[2].1;
        }
    }
    let said = t!("panel_view.sample_said");
    match kind {
        "talk" | "dictate" => {
            let aim = screen.aim(board);
            screen.sample_voice(Talk::sample(Phase::Listening, said), None);
            if let (Some(voice), Some(aim)) = (&mut screen.voice, aim) {
                voice.to = To::Draft(aim);
            }
        }
        "search" | "aside" => {
            let words = if kind == "search" {
                Purpose::Search
            } else {
                Purpose::After("/btw", String::new())
            };
            let said = if kind == "search" {
                t!("panel.sample_words")
            } else {
                t!("panel.sample_aside")
            };
            screen.sample_voice(Talk::sample(Phase::Listening, said), None);
            if let Some(voice) = &mut screen.voice {
                voice.to = To::Draft(Aim::Words(words));
            }
        }
        "trust" => screen.sample_voice(Talk::sample(Phase::Trust, ""), None),
        _ => {}
    }
    screen.tasks.clear();
    screen
}

fn sample_commands() -> Catalog {
    use crate::commands::{Command, Model};
    let command = |(name, note): (&str, &str)| Command {
        name: name.into(),
        note: note.into(),
    };
    let list = [
        (
            "compact",
            "Free up context by summarizing the conversation so far",
        ),
        (
            "usage",
            "Show session cost, plan usage, and what's contributing to it",
        ),
        ("model", "Set the AI model for Claude Code"),
        ("clear", "Start a new session with empty context"),
        (
            "code-review",
            "Review the current diff for correctness bugs",
        ),
        ("context", "Show current context usage"),
        ("debug", "Enable debug logging for this session"),
        ("effort", "Set the model's effort level"),
        ("fast", "Toggle fast mode"),
        ("init", "Initialize a new CLAUDE.md file"),
        (
            "loop",
            "Run a prompt or slash command on a recurring interval",
        ),
        ("rename", "Rename the current conversation"),
        (
            "schedule",
            "Create, update, list, or run cloud scheduled tasks",
        ),
        (
            "verify",
            "Verify that a code change does what it's supposed to",
        ),
    ];
    let model = |(value, note): (&str, &str)| Model {
        value: value.to_lowercase(),
        name: value.into(),
        note: note.into(),
    };
    Catalog {
        list: list.map(command).into(),
        used: 3,
        models: [
            ("Opus", "For complex work and everyday tasks"),
            ("Sonnet", "Most efficient for simpler tasks"),
            ("Haiku", "Fastest for quick answers"),
        ]
        .map(model)
        .into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude_hooks::{Event, Message, Origin, Reply};
    use crate::sessions::{HOLD, Job};
    use serde_json::json;

    const TICK: Duration = Duration::from_millis(4);
    const LATER: Duration = Duration::from_secs(1);

    pub(super) struct Pad {
        pub(super) screen: Screen,
        pub(super) board: Board,
        pub(super) now: Instant,
    }

    impl Pad {
        pub(super) fn new(board: Board) -> Pad {
            let accounts = [".claude", ".claude-home"].map(|name| Account {
                config: name.into(),
                name: name.into(),
            });
            let now = Instant::now();
            let screen = Screen::open(&board, accounts.into(), Choices::default(), now);
            Pad {
                screen,
                board,
                now: now + LATER,
            }
        }

        pub(super) fn keys(&mut self, keys: Keys) -> Option<Leave> {
            self.now += TICK;
            self.screen.input(&mut self.board, keys, self.now)
        }

        /// A quick press, and letting go.
        pub(super) fn tap(&mut self, control: Control) -> Option<Leave> {
            let leave = self.keys(Keys {
                pressed: &[control],
                a_down: control == Control::A,
                ..Keys::default()
            });
            self.now += Duration::from_millis(80);
            leave.or_else(|| self.keys(Keys::default()))
        }

        pub(super) fn wait(&mut self, time: Duration) -> Option<Leave> {
            self.now += time;
            self.keys(Keys::default())
        }

        pub(super) fn down(&mut self, steps: i32) {
            self.keys(Keys {
                moved: steps,
                ..Keys::default()
            });
        }
    }

    pub(super) fn asks(board: &mut Board, session: &str, command: &str) -> Reply {
        let reply = Reply::default();
        let mut m = message(session, Event::Permission);
        m.tool = "Bash".into();
        m.input = json!({ "command": command });
        m.reply = Some(reply.clone());
        board.on_message(&m, 1);
        reply
    }

    fn message(session: &str, event: Event) -> Message {
        Message {
            origin: Origin {
                session: session.into(),
                ..Origin::default()
            },
            pid: 1,
            cwd: format!("/work/{session}"),
            ..Message::new(event)
        }
    }

    /// `a` (work) is done and `b` (home) is working, both in the background.
    pub(super) fn two() -> Board {
        let mut board = Board::default();
        board.on_message(&message("a", Event::Done), 1);
        board.on_message(&message("b", Event::Resumed), 1);
        for (s, config) in board.sessions.iter_mut().zip([".claude", ".claude-home"]) {
            s.config = config.into();
            s.job = Some(Job {
                id: format!("job-{}", s.id),
                config: config.into(),
                cwd: String::new(),
            });
        }
        board
    }

    fn behavior(reply: &Reply) -> Option<String> {
        let sent = reply.sent()?;
        let decision = &sent["hookSpecificOutput"]["decision"];
        decision["behavior"].as_str().map(str::to_string)
    }

    #[test]
    fn one_tap_reads_and_two_go_to_the_terminal() {
        let mut board = Board::default();
        let reply = asks(&mut board, "a", "npm test");
        let mut pad = Pad::new(board);
        assert_eq!(pad.tap(Control::A), None);
        assert!(pad.screen.chat.is_some(), "a tap opens the conversation");
        assert_eq!(pad.screen.take_tasks(), [Task::Read]);
        assert_eq!(pad.tap(Control::A), Some(Leave::Go("a".into())));
        assert_eq!(behavior(&reply), None, "two taps never approve");
        // Inside the conversation, two taps go too, and one approves a moment later.
        pad.wait(LATER);
        pad.tap(Control::A);
        assert_eq!(behavior(&reply), None);
        assert_eq!(pad.tap(Control::A), Some(Leave::Go("a".into())));
        pad.wait(LATER);
        assert_eq!(behavior(&reply), None);
        pad.tap(Control::A);
        pad.wait(LATER);
        assert_eq!(behavior(&reply).as_deref(), Some("allow"));
        assert!(pad.screen.chat.is_some(), "and the conversation stays");
    }

    /// `a` open, with its folder and its list of options in front.
    fn with_options() -> Pad {
        let mut board = two();
        board.sessions[0].cwd = std::env::temp_dir().join("padlab-nowhere");
        board.sessions[0].pulls = vec![Pull {
            url: "https://github.com/a/b/pull/7".into(),
            number: "#7".into(),
            state: None,
        }];
        let mut pad = Pad::new(board);
        let layer = Keys {
            pressed: &[Control::Menu],
            layer: true,
            ..Keys::default()
        };
        pad.keys(layer);
        assert!(pad.screen.chat.is_some(), "from the list, it opens it too");
        pad
    }

    impl Pad {
        fn choose(&mut self, pick: Pick) {
            let at = self.screen.options.iter().position(|p| *p == pick);
            let now = self.screen.sheet.map_or(0, |s| s.at);
            let at = at.unwrap_or_else(|| panic!("{pick:?} is not offered"));
            self.down(at as i32 - now as i32);
            self.screen.take_tasks();
            self.tap(Control::A);
        }
    }

    #[test]
    fn changes_the_mode_from_the_options() {
        let mut pad = with_options();
        pad.choose(Pick::Mode);
        pad.down(2);
        pad.tap(Control::A);
        let id = pad.board.sessions[0].id.clone();
        assert_eq!(
            pad.screen.take_tasks(),
            [Task::Mode(id.clone(), Mode::Plan)]
        );
        assert!(pad.screen.sheet.is_none() && pad.screen.sending);
        let with = |mode| Page {
            status: Status {
                mode,
                ..Status::default()
            },
            ..Page::default()
        };
        let read = |pad: &mut Pad, mode| {
            if let Some(chat) = &mut pad.screen.chat {
                chat.set_page(with(mode));
            }
        };
        read(&mut pad, Some(Mode::Auto));
        pad.screen.set_mode(&id, Mode::Plan);
        assert_eq!(pad.screen.mode(), Some(Mode::Plan), "before it is written");
        read(&mut pad, Some(Mode::Manual));
        assert_eq!(pad.screen.mode(), Some(Mode::Manual), "changed elsewhere");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn x_tells_the_last_answer_of_one_at_rest() {
        let mut pad = with_options();
        pad.screen.close_sheet();
        pad.screen.take_tasks();
        let chat = pad.screen.chat.as_mut().expect("a conversation");
        let page = |lines| Page::new(lines, None);
        chat.set_page(page(vec![Line::You("Hello".into())]));
        assert!(!pad.screen.has_answer(), "nothing to tell yet");
        pad.tap(Control::X);
        let chat = pad.screen.chat.as_mut().expect("a conversation");
        chat.set_page(page(vec![Line::Claude("The shop is ready.".into())]));
        pad.tap(Control::X);
        assert!(pad.screen.take_tasks().is_empty(), "nobody else is asked");
        let end = Instant::now() + Duration::from_secs(5);
        let said = || {
            let said = crate::speech::SAID.lock();
            said.is_ok_and(|s| s.iter().any(|t| t == "The shop is ready."))
        };
        while !said() {
            assert!(Instant::now() < end, "it was not said");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn b_goes_back_to_the_options() {
        let mut pad = with_options();
        pad.choose(Pick::Effort);
        assert_eq!(pad.screen.sheet.map(|s| s.kind), Some(Kind::Efforts));
        pad.tap(Control::B);
        let sheet = pad.screen.sheet.map(|s| (s.kind, pad.screen.options[s.at]));
        assert_eq!(sheet, Some((Kind::Options, Pick::Effort)));
        pad.tap(Control::B);
        assert!(pad.screen.sheet.is_none() && pad.screen.chat.is_some());
    }

    #[test]
    fn a_command_that_uploads_is_held() {
        let mut pad = with_options();
        pad.choose(Pick::Console);
        let at = |pad: &Pad, text: &str| {
            let found = pad.screen.console.iter().position(|c| c.command == text);
            found.unwrap_or_else(|| panic!("no {text}")) as i32
        };
        let ran = |pad: &mut Pad| {
            let tasks = pad.screen.take_tasks();
            let commands = tasks.into_iter().filter_map(|t| match t {
                Task::Run(command, _) => Some(command),
                _ => None,
            });
            commands.collect::<Vec<_>>()
        };
        pad.down(at(&pad, "git status"));
        pad.tap(Control::A);
        assert_eq!(ran(&mut pad), ["git status"]);
        pad.down(at(&pad, "git push"));
        pad.tap(Control::A);
        pad.wait(HOLD * 2);
        assert_eq!(ran(&mut pad), [""; 0], "a tap is not enough");
        let held = |pressed: &'static [Control]| Keys {
            pressed,
            a_down: true,
            ..Keys::default()
        };
        pad.keys(held(&[Control::A]));
        pad.now += HOLD;
        pad.keys(held(&[]));
        pad.keys(held(&[]));
        assert_eq!(ran(&mut pad), ["git push"], "once");
    }

    #[test]
    fn a_session_that_asks_offers_only_what_can_be_done() {
        let mut pad = with_options();
        let id = pad.board.sessions[0].id.clone();
        asks(&mut pad.board, &id, "npm test");
        pad.screen.open_options(&pad.board, &id);
        let offered = [
            Pick::Changes,
            Pick::Console,
            Pick::Pull(0),
            Pick::Pin,
            Pick::Move,
        ];
        assert_eq!(pad.screen.options, offered);
    }

    #[test]
    fn what_you_said_goes_after_its_command() {
        let mut pad = with_options();
        let after = |command| Purpose::After(command, "a".into());
        pad.screen.use_words(after("/rename"), "Carrito  nuevo.");
        pad.screen.use_words(after("/btw"), "¿Qué es un token?");
        let typed = |text: &str| Task::Type("a".into(), text.into());
        let tasks = pad.screen.take_tasks();
        let tasks = &tasks[tasks.len() - 2..];
        assert_eq!(
            tasks,
            [
                typed("/rename Carrito nuevo"),
                typed("/btw ¿Qué es un token?")
            ]
        );
    }

    #[test]
    fn a_search_shows_what_it_found_until_b() {
        let mut pad = Pad::new(two());
        pad.screen.use_words(Purpose::Search, "sales report");
        let tasks = pad.screen.take_tasks();
        assert!(tasks.contains(&Task::Search("sales report".into())));
        assert!(pad.screen.shown_past(&pad.board).is_empty());
        let past = Past {
            id: "a".into(),
            config: ".claude".into(),
            file: PathBuf::new(),
            folder: "/work/a".into(),
            title: "Sales".into(),
            you: String::new(),
            claude: "the sales report".into(),
            at: 1,
            away: None,
        };
        pad.screen
            .set_found("another", vec![past.clone(), past.clone()]);
        pad.screen.set_found("sales report", vec![past]);
        assert_eq!(pad.screen.shown_past(&pad.board).len(), 1);
        // One that is open is not copied: it is shown.
        pad.tap(Control::A);
        let chat = pad.screen.chat.take();
        assert!(chat.is_some_and(|c| c.id == "a" && c.past.is_none()));
        pad.screen.view = View::History;
        pad.tap(Control::B);
        assert_eq!(
            (pad.screen.view, pad.screen.found.is_none()),
            (View::History, true)
        );
    }

    #[test]
    fn a_pinned_one_goes_first() {
        let mut board = two();
        board.on_message(&message("c", Event::Resumed), 1);
        board.sessions[1].pinned = true;
        let pad = Pad::new(board);
        assert_eq!(pad.screen.list.order[0], pad.board.sessions[1].id);
    }

    #[test]
    fn holding_a_approves_from_the_list() {
        let mut board = Board::default();
        let reply = asks(&mut board, "a", "npm test");
        let mut pad = Pad::new(board);
        let hold = |pressed: &'static [Control]| Keys {
            pressed,
            a_down: true,
            ..Keys::default()
        };
        pad.keys(hold(&[Control::A]));
        pad.keys(hold(&[]));
        assert_eq!(behavior(&reply), None);
        pad.now += HOLD;
        pad.keys(hold(&[]));
        assert_eq!(behavior(&reply).as_deref(), Some("allow"));
        pad.keys(Keys::default());
        assert!(pad.screen.chat.is_none(), "it stays in the list");
    }

    #[test]
    fn something_risky_is_held_in_the_conversation_too() {
        let mut board = Board::default();
        let reply = asks(&mut board, "a", "rm -rf x");
        let mut pad = Pad::new(board);
        pad.tap(Control::A);
        pad.wait(LATER);
        pad.tap(Control::A);
        pad.wait(LATER);
        assert_eq!(behavior(&reply), None, "a tap is not enough");
        pad.keys(Keys {
            pressed: &[Control::A],
            a_down: true,
            ..Keys::default()
        });
        for _ in 0..3 {
            pad.now += HOLD / 2;
            pad.keys(Keys {
                a_down: true,
                ..Keys::default()
            });
        }
        assert_eq!(behavior(&reply).as_deref(), Some("allow"));
    }

    #[test]
    fn a_new_request_is_not_approved_by_a_tap_meant_for_the_last() {
        let mut board = Board::default();
        let first = asks(&mut board, "a", "npm test");
        let second = asks(&mut board, "a", "npm publish-it");
        let mut pad = Pad::new(board);
        pad.tap(Control::A);
        pad.wait(LATER);
        pad.tap(Control::A);
        let id = pad.screen.list.request(&pad.board).unwrap_or_default();
        pad.board.gone(id); // answered in its terminal meanwhile
        pad.wait(LATER);
        pad.wait(LATER);
        assert_eq!((behavior(&first), behavior(&second)), (None, None));
    }

    #[test]
    fn closing_takes_two_presses_and_talks_to_no_one_else() {
        let mut pad = Pad::new(two());
        pad.tap(Control::X);
        pad.down(1);
        pad.tap(Control::X);
        assert!(pad.screen.take_tasks().is_empty(), "moving starts over");
        pad.wait(SURE);
        pad.tap(Control::X);
        assert!(pad.screen.take_tasks().is_empty(), "too late");
        pad.tap(Control::X);
        assert_eq!(pad.screen.take_tasks(), [Task::Close("b".into())]);
    }

    #[test]
    fn each_account_shows_its_own() {
        let mut pad = Pad::new(two());
        pad.tap(Control::Right);
        assert_eq!(pad.screen.list.order, ["a"]);
        pad.tap(Control::Right);
        pad.tap(Control::Right);
        assert_eq!(pad.screen.list.order, ["b"]);
        pad.tap(Control::Left);
        pad.tap(Control::Left);
        assert_eq!(pad.screen.list.order, ["a", "b"]);
    }

    #[test]
    fn stops_what_is_working() {
        let mut pad = Pad::new(two());
        pad.tap(Control::A);
        pad.tap(Control::X);
        assert_eq!(pad.screen.take_tasks(), [Task::Read], "it is not working");
        pad.tap(Control::B);
        pad.down(1);
        pad.tap(Control::A);
        pad.tap(Control::X);
        let tasks = pad.screen.take_tasks();
        assert_eq!(tasks, [Task::Read, Task::Interrupt("b".into())]);
    }

    /// `a`, in the background and open in the panel, with the sample commands.
    fn conversation() -> Pad {
        let mut pad = Pad::new(two());
        pad.tap(Control::A);
        pad.wait(LATER);
        pad.screen.commands = Some(sample_commands());
        pad.screen.take_tasks();
        pad
    }

    fn trigger(pad: &mut Pad, rt: bool) {
        pad.keys(Keys {
            lt: !rt,
            rt,
            ..Keys::default()
        });
    }

    /// LT + RT.
    fn shoot(pad: &mut Pad) {
        pad.keys(Keys {
            rt: true,
            layer: true,
            ..Keys::default()
        });
    }

    fn at(pad: &Pad) -> usize {
        pad.screen.sheet.map_or(99, |s| s.at)
    }

    #[test]
    fn runs_commands_and_finds_them_by_letter() {
        let mut pad = conversation();
        pad.screen.commands = None;
        pad.tap(Control::Menu);
        let ask = Task::Commands(".claude".into(), PathBuf::new());
        assert_eq!(pad.screen.take_tasks(), [ask]);
        pad.screen.commands = Some(sample_commands());
        // From the ones you use to the letters: C, D, E… and the list follows.
        pad.tap(Control::Left);
        pad.down(1);
        assert_eq!(at(&pad), 6, "debug");
        pad.tap(Control::B);
        assert_eq!(at(&pad), 0, "back where it was");
        pad.tap(Control::Left);
        pad.down(2);
        pad.tap(Control::A);
        assert!(
            pad.screen.take_tasks().is_empty(),
            "A only chose the letter"
        );
        pad.down(-20);
        trigger(&mut pad, false);
        assert_eq!(at(&pad), 3, "the first letter");
        for _ in 0..20 {
            trigger(&mut pad, false);
            if at(&pad) == 0 {
                break;
            }
        }
        assert_eq!(at(&pad), 0, "after the last letter, the start");
        pad.tap(Control::A);
        let run = |text: &str| Task::Type("a".into(), text.into());
        assert_eq!(pad.screen.take_tasks(), [run("/compact")]);
        pad.tap(Control::Menu);
        assert!(pad.screen.sheet.is_none(), "one at a time");
        pad.screen.sending = false;
        pad.tap(Control::Menu);
        pad.down(2);
        pad.tap(Control::A);
        assert_eq!(pad.screen.sheet.map(|s| s.kind), Some(Kind::Models));
        pad.down(1);
        pad.tap(Control::A);
        assert_eq!(pad.screen.take_tasks(), [run("/model sonnet")]);
    }

    #[test]
    fn a_picture_waits_until_it_is_sent() {
        let shot = Shot {
            file: "/shots/1.png".into(),
            size: [1, 1],
            pixels: Arc::new(vec![0; 4]),
        };
        let mut pad = conversation();
        trigger(&mut pad, true);
        assert!(pad.screen.sheet.is_none(), "RT alone is a click");
        shoot(&mut pad);
        pad.tap(Control::A);
        assert_eq!(pad.screen.take_tasks(), [Task::Shoot(Source::Window)]);
        assert!(!pad.screen.hidden, "a window is taken without hiding");
        pad.screen.set_shot(Some(shot.clone()));
        pad.tap(Control::X);
        assert_eq!(pad.screen.shot, None);
        shoot(&mut pad);
        pad.down(2);
        pad.tap(Control::A);
        // As with a mouse: move, hold RT, move, let go.
        let mut hold = |cursor: (f32, f32), drag: bool, stick: (f32, f32)| {
            for _ in 0..20 {
                pad.now += Duration::from_millis(16);
                pad.keys(Keys {
                    cursor,
                    drag,
                    stick,
                    ..Keys::default()
                });
            }
            pad.screen.zone.unwrap_or_else(|| panic!("no zone"))
        };
        let started = hold((-1.0, 1.0), false, (0.0, 0.0));
        assert_eq!(started.zone, Zone::default());
        let drawn = hold((1.0, -1.0), true, (0.0, 0.0));
        assert!((drawn.zone.x - started.cursor.0).abs() < 0.02, "{drawn:?}");
        assert!((drawn.zone.y - started.cursor.1).abs() < 0.02, "{drawn:?}");
        let right = drawn.zone.x + drawn.zone.width;
        assert!((right - drawn.cursor.0).abs() < 1e-3, "{drawn:?}");
        let moved = hold((0.0, 0.0), false, (1.0, 0.0));
        assert!(moved.zone.x > drawn.zone.x, "the left stick moves it");
        assert!((moved.zone.width - drawn.zone.width).abs() < 1e-3);
        pad.tap(Control::A);
        let tasks = pad.screen.take_tasks();
        let [Task::Shoot(Source::Zone(zone))] = tasks[..] else {
            panic!("{tasks:?}")
        };
        assert_eq!(zone, moved.zone);
        assert!(pad.screen.hidden);
        pad.screen.set_shot(Some(shot));
        pad.tap(Control::A);
        let sent = Task::Type("a".into(), "/shots/1.png".into());
        assert_eq!(pad.screen.take_tasks(), [sent]);
        assert!(pad.screen.chat.is_some() && pad.screen.shot.is_none());
    }

    fn layer(pad: &mut Pad, control: Control) {
        pad.keys(Keys {
            pressed: &[control],
            layer: true,
            ..Keys::default()
        });
    }

    fn wrote(text: &str, at: u64, waits: bool, edits: bool) -> Sent {
        Sent {
            text: text.into(),
            at,
            waits,
            edits,
        }
    }

    /// A conversation in the background, at rest, with these messages.
    fn with_messages(sent: Vec<Sent>) -> Pad {
        let mut pad = conversation();
        let session = &mut pad.board.sessions[0];
        session.requests.clear();
        session.state = State::Idle;
        session.job = Some(Job {
            id: "job".into(),
            config: ".claude".into(),
            cwd: "/work/shop".into(),
        });
        if let Some(chat) = &mut pad.screen.chat {
            chat.page = Some(Arc::new(Page {
                sent,
                ..Page::default()
            }));
        }
        pad.keys(Keys::default());
        pad.screen.take_tasks();
        pad
    }

    #[test]
    fn goes_back_to_a_message_only_when_it_is_sent_again() {
        let one = wrote("fix the cart", 1, false, true);
        let two = wrote("go on", 2, false, false);
        let mut pad = with_messages(vec![one, wrote("/model opus", 2, false, true), two]);
        layer(&mut pad, Control::X);
        let look = Task::Written(".claude".into(), "/work/shop".into());
        assert_eq!(pad.screen.take_tasks(), [look]);
        let texts = |pad: &Pad| -> Vec<String> {
            let list = pad.screen.written.iter();
            list.map(|w| w.sent.text.clone()).collect()
        };
        assert_eq!(texts(&pad), ["go on", "fix the cart"], "without commands");
        let before = vec![
            wrote("go on", 0, false, false),
            wrote("old", 0, false, false),
        ];
        pad.screen.set_written(before);
        assert_eq!(texts(&pad), ["go on", "fix the cart", "old"], "each once");

        pad.down(1);
        pad.tap(Control::A);
        assert_eq!(pad.screen.sheet.map(|s| s.kind), Some(Kind::Ways));
        assert_eq!(pad.screen.ways().len(), 5);
        pad.tap(Control::B);
        assert_eq!(at(&pad), 1, "back to the list, where it was");
        pad.tap(Control::A);
        let back = pad.screen.back_to(Way::Both).expect("it is there");
        assert_eq!(
            back.later,
            ["/model opus", "go on"],
            "to find it in Claude's"
        );
        pad.tap(Control::A);
        assert!(pad.screen.voice.is_some() && pad.screen.sheet.is_none());
        assert!(pad.screen.take_tasks().is_empty(), "nothing changed yet");
        pad.tap(Control::B);
        assert!(pad.screen.voice.is_none() && pad.screen.chat.is_some());
    }

    #[test]
    fn undoes_the_files_only_when_asked_twice() {
        let mut pad = with_messages(vec![wrote("fix the cart", 1, false, true)]);
        layer(&mut pad, Control::X);
        pad.tap(Control::A);
        pad.down(2);
        pad.screen.take_tasks();
        pad.tap(Control::A);
        assert!(pad.screen.take_tasks().is_empty() && pad.screen.sure.is_some());
        pad.tap(Control::A);
        let tasks = pad.screen.take_tasks();
        assert!(
            matches!(&*tasks, [Task::Back(id, b)] if id == "a" && b.way == Way::Code),
            "{tasks:?}"
        );
        assert!(pad.screen.sending);
    }

    #[test]
    fn while_claude_works_it_only_takes_back_what_waits() {
        let sent = vec![
            wrote("fix the cart", 1, false, false),
            wrote("and the page", 2, true, false),
        ];
        let mut pad = with_messages(sent.clone());
        layer(&mut pad, Control::X);
        assert_eq!(pad.screen.written.len(), 1, "nobody will read the other");
        pad.tap(Control::B);
        pad.board.sessions[0].state = State::Working;
        layer(&mut pad, Control::X);
        assert_eq!(pad.screen.written[0].sent, sent[1], "first, what waits");
        pad.down(1);
        pad.tap(Control::A);
        assert_eq!(pad.screen.sheet.map(|s| s.kind), Some(Kind::Messages));
        assert!(pad.screen.note.is_some(), "stop it first");
        pad.down(-1);
        pad.tap(Control::A);
        assert!(pad.screen.voice.is_some() && pad.screen.sheet.is_none());
    }

    #[test]
    fn a_menu_takes_the_buttons_as_keys() {
        let mut pad = conversation();
        let (menu, pressed) = Menu::sample(crate::menu::SAMPLE);
        pad.screen.menu = Some(menu);
        pad.down(2);
        for control in [Control::Right, Control::A, Control::X, Control::B] {
            assert_eq!(pad.tap(control), None);
        }
        let got: Vec<_> = pressed.try_iter().collect();
        let keys: [&[u8]; 6] = [b"\x1b[B", b"\x1b[B", b"\x1b[C", b"\r", b" ", b"\x1b"];
        assert_eq!(got, keys);
        assert!(pad.screen.chat.is_some(), "B closes the menu, not the chat");
        assert_eq!(pad.tap(Control::Lb), Some(Leave::Aside), "it is not lost");
        let layer = Keys {
            pressed: &[Control::A],
            layer: true,
            ..Keys::default()
        };
        pad.keys(layer);
        assert_eq!(pad.screen.take_tasks(), [Task::Paste]);
        assert!(pressed.try_iter().next().is_none());
    }

    #[test]
    fn what_a_new_agent_asks_first_is_answered_here() {
        let mut pad = Pad::new(two());
        pad.tap(Control::Menu);
        let ask = || {
            let (mut menu, pressed) = Menu::sample(crate::menu::TRUST);
            menu.question = true;
            (Some(menu), pressed)
        };
        pad.screen.starting = true;
        pad.screen.started = Some("job-c".into());
        pad.screen.ask_first("other", ask().0);
        assert!(pad.screen.menu.is_none(), "not of the one that starts");
        let (menu, pressed) = ask();
        pad.screen.ask_first("job-c", menu);
        pad.keys(Keys::default());
        pad.now += SETTLE;
        pad.down(1);
        pad.tap(Control::A);
        let got: Vec<_> = pressed.try_iter().collect();
        let keys: [&[u8]; 2] = [b"\x1b[B", b"\r"];
        assert_eq!(got, keys);
        pad.tap(Control::B);
        assert!(pressed.try_iter().next().is_none(), "B is not a no");
        assert!(pad.screen.menu.is_none() && !pad.screen.starting);
        assert_eq!(pad.screen.view, View::New);
    }

    #[test]
    fn what_did_not_come_as_a_request_is_answered_here() {
        let mut pad = conversation();
        let session = &mut pad.board.sessions[0];
        session.requests.clear();
        session.state = State::Waiting;
        session.since = 0;
        session.job = Some(Job {
            id: "job".into(),
            config: ".claude".into(),
            cwd: String::new(),
        });
        pad.keys(Keys::default());
        pad.keys(Keys::default());
        let look = Task::Question("a".into());
        assert_eq!(pad.screen.take_tasks(), [look], "once");
        let (mut menu, pressed) = Menu::sample("Do you want to proceed?\n❯ 1. Yes\n  2. No");
        menu.question = true;
        pad.screen.menu = Some(menu);
        pad.screen.looking = false;
        pad.tap(Control::A);
        assert!(pressed.try_iter().next().is_none(), "too soon");
        pad.now += SETTLE;
        pad.tap(Control::A);
        assert_eq!(pressed.try_iter().next().as_deref(), Some(&b"\r"[..]));
        pad.tap(Control::B);
        assert!(pressed.try_iter().next().is_none(), "B is not a no");
        assert!(pad.screen.chat.is_none() && pad.screen.menu.is_none());
    }

    #[test]
    fn makes_room_for_the_browser_once() {
        let mut pad = conversation();
        let login = "Browser didn't open? Use the URL below\nhttps://claude.ai/oauth";
        pad.screen.menu = Some(Menu::sample(login).0);
        assert_eq!(pad.keys(Keys::default()), Some(Leave::Aside));
        assert_eq!(pad.keys(Keys::default()), None, "back, it stays");
        assert!(pad.screen.menu.is_some());
    }

    #[test]
    fn lt_copies_and_pastes_as_in_any_app() {
        let mut pad = conversation();
        let with_lt = |pad: &mut Pad, control| {
            pad.keys(Keys {
                pressed: &[control],
                layer: true,
                ..Keys::default()
            });
            pad.screen.take_tasks()
        };
        assert_eq!(with_lt(&mut pad, Control::Y), [], "nothing said yet");
        if let Some(chat) = &mut pad.screen.chat {
            let said = [Line::Claude("one".into()), Line::Claude("two".into())];
            let said = [&said[..], &[Line::You("ok".into())]].concat();
            chat.set_page(Page::new(said, None));
        }
        trigger(&mut pad, false);
        assert!(pad.screen.take_tasks().is_empty(), "LT alone does nothing");
        assert_eq!(with_lt(&mut pad, Control::Y), [Task::Copy("two".into())]);
        assert!(pad.screen.voice.is_none(), "Y does not listen");
        assert_eq!(with_lt(&mut pad, Control::A), [Task::Paste]);
        assert_eq!(with_lt(&mut pad, Control::A), [Task::Paste], "not two As");
    }

    #[test]
    fn lt_alone_goes_from_tab_to_tab() {
        let pull = |pad: &mut Pad, then: Option<Control>| {
            // A pad says it as a button first, and then how far it went.
            pad.keys(Keys {
                pressed: &[Control::Lt],
                ..Keys::default()
            });
            pad.keys(Keys {
                pressed: &[Control::Lt],
                lt: true,
                layer: true,
                ..Keys::default()
            });
            let pressed: Vec<_> = then.into_iter().collect();
            pad.keys(Keys {
                pressed: &pressed,
                layer: true,
                ..Keys::default()
            });
            pad.keys(Keys::default());
        };
        let mut pad = Pad::new(two());
        pull(&mut pad, Some(Control::Rb));
        assert_eq!(pad.screen.view, View::Open, "LT was for the other button");
        pull(&mut pad, None);
        assert_eq!(pad.screen.view, View::History);
        pull(&mut pad, None);
        assert_eq!(pad.screen.view, View::Open, "without a TV there are two");
        pad.screen.tv = true;
        pull(&mut pad, None);
        pad.screen.take_tasks();
        pull(&mut pad, None);
        assert_eq!(pad.screen.view, View::Tv);
        let look = crate::tv::Command::Look { anew: false };
        assert_eq!(pad.screen.take_tasks(), [Task::Tv(look)]);
        pull(&mut pad, None);
        assert_eq!(pad.screen.view, View::Open);
        pad.screen.brain = true;
        pull(&mut pad, None);
        assert_eq!(pad.screen.view, View::Brain, "the first one from Open");
        pull(&mut pad, None);
        assert_eq!(pad.screen.view, View::History);
        pull(&mut pad, None);
        pull(&mut pad, None);
        assert_eq!(pad.screen.view, View::Open);
        trigger(&mut pad, true);
        assert_eq!(pad.screen.view, View::Open, "RT only clicks");
    }

    #[test]
    fn a_click_does_what_a_does_on_what_is_under_the_mouse() {
        let click = |pad: &mut Pad, spot| {
            pad.keys(Keys {
                rt: true,
                click: Some(spot),
                ..Keys::default()
            });
        };
        let mut pad = Pad::new(two());
        let _reply = asks(&mut pad.board, "b", "rm x");
        pad.keys(Keys::default());
        let at = pad.screen.list.order.iter().position(|o| o == "b");
        click(&mut pad, Spot::Row(at.expect("it is listed")));
        let open = pad.screen.chat.as_ref().map(|c| c.id.clone());
        assert_eq!(open.as_deref(), Some("b"), "it opens it");
        pad.wait(HOLD * 2);
        assert!(
            pad.board.get("b").is_some_and(|s| s.request().is_some()),
            "and approves nothing"
        );
        pad.tap(Control::B);
        click(&mut pad, Spot::Tab(View::History));
        assert_eq!(pad.screen.view, View::History);
        pad.screen.set_past(
            vec![past("x", ".claude", 1), past("y", ".claude", 2)],
            |_| true,
        );
        click(&mut pad, Spot::Row(1));
        let file = pad.screen.chat.as_ref().and_then(|c| c.file.clone());
        assert_eq!(file, Some("/y.jsonl".into()));
        pad.tap(Control::B);
        click(&mut pad, Spot::Account(2));
        assert_eq!(pad.screen.filter, Some(1));
        let mut pad = conversation();
        pad.tap(Control::Menu);
        pad.screen.commands = Some(sample_commands());
        pad.screen.take_tasks();
        click(&mut pad, Spot::Row(0));
        let compact = Task::Type("a".into(), "/compact".into());
        assert_eq!(pad.screen.take_tasks(), [compact]);
    }

    #[test]
    fn a_session_in_a_terminal_says_where_its_commands_are() {
        let mut pad = conversation();
        pad.board.sessions[0].job = None;
        pad.tap(Control::Menu);
        assert!(pad.screen.sheet.is_none() && pad.screen.note.is_some());
        pad.tap(Control::Up);
        assert_eq!(pad.screen.note, None);
    }

    #[test]
    fn follows_a_session_that_starts_over() {
        let mut pad = conversation();
        pad.board.sessions[0].id = "a2".into();
        pad.keys(Keys::default());
        assert_eq!(pad.screen.chat.map(|c| c.id).as_deref(), Some("a2"));
    }

    fn past(id: &str, config: &str, hours: u64) -> Past {
        Past {
            id: id.into(),
            config: config.into(),
            file: format!("/{id}.jsonl").into(),
            folder: format!("/work/{id}").into(),
            title: id.into(),
            you: "hi".into(),
            claude: "hello".into(),
            at: crate::sessions::unix_ms().saturating_sub(hours * 3_600_000),
            away: None,
        }
    }

    #[test]
    fn the_history_mixes_accounts_and_leaves_out_what_is_open() {
        let mut pad = Pad::new(two());
        pad.screen.go(View::History);
        assert_eq!(pad.screen.take_tasks(), [Task::History]);
        let list = vec![
            past("a", ".claude", 0),
            past("x", ".claude", 0),
            past("y", ".claude-home", 0),
            past("z", ".claude-home", 24 * 30),
        ];
        pad.screen.set_past(list, |_| true);
        let ids = |pad: &Pad| -> Vec<String> {
            let shown = pad.screen.shown_past(&pad.board);
            shown.iter().map(|p| p.id.clone()).collect()
        };
        assert_eq!(ids(&pad), ["x", "y", "z"]);
        pad.tap(Control::Rb);
        assert_eq!(pad.screen.past_selected, 2, "to the next day");
        pad.tap(Control::Right);
        assert_eq!(ids(&pad), ["x"]);
        pad.tap(Control::A);
        let chat = pad.screen.chat.clone().unwrap_or_default();
        assert_eq!(chat.file, Some("/x.jsonl".into()));
        assert_eq!(pad.tap(Control::B), None);
        assert!(pad.screen.chat.is_none());
        pad.tap(Control::B);
        assert_eq!(pad.screen.view, View::Open);
    }

    #[test]
    fn x_puts_a_conversation_aside_and_lt_x_shows_them() {
        let mut pad = Pad::new(two());
        pad.screen.go(View::History);
        let mut list = vec![
            past("x", ".claude", 1),
            past("y", ".claude", 2),
            past("z", ".claude", 3),
        ];
        list[1].away = Some(Away::Archived);
        pad.screen.set_past(list, |_| true);
        let shown = |pad: &Pad| pad.screen.shown_past(&pad.board).len();
        assert_eq!((shown(&pad), pad.screen.away(&pad.board)), (2, 1));
        pad.keys(Keys {
            moved: 1,
            ..Keys::default()
        });
        pad.keys(Keys {
            pressed: &[Control::X],
            layer: true,
            ..Keys::default()
        });
        assert_eq!((shown(&pad), pad.screen.past_selected), (3, 2), "still z");
        pad.keys(Keys {
            moved: -1,
            ..Keys::default()
        });
        pad.keys(Keys {
            pressed: &[Control::X],
            layer: true,
            ..Keys::default()
        });
        assert_eq!((shown(&pad), pad.screen.past_selected), (2, 1));
        pad.screen.take_tasks();
        pad.tap(Control::X);
        assert_eq!((shown(&pad), pad.screen.away(&pad.board)), (1, 2));
        let hidden = Task::PutAside("/z.jsonl".into(), true);
        assert_eq!(pad.screen.take_tasks(), [hidden]);
        pad.keys(Keys {
            pressed: &[Control::X],
            layer: true,
            ..Keys::default()
        });
        pad.keys(Keys {
            moved: 1,
            ..Keys::default()
        });
        pad.tap(Control::X);
        assert_eq!(pad.screen.away(&pad.board), 1);
        let back = Task::PutAside("/y.jsonl".into(), false);
        assert_eq!(pad.screen.take_tasks(), [back]);
    }

    #[test]
    fn a_new_agent_starts_with_what_you_said_and_then_shows_up() {
        let mut pad = Pad::new(two());
        pad.tap(Control::Menu);
        let list = vec![past("shop", ".claude-home", 1)];
        pad.screen.set_past(list, |_| true);
        let folder = &pad.screen.folders[0];
        assert_eq!(folder.space, 1, "the account used there last");
        pad.tap(Control::Left);
        let start = Start {
            config: pad.screen.spaces.list[pad.screen.folders[0].space]
                .config
                .clone(),
            folder: pad.screen.folders[0].path.clone(),
            resume: None,
        };
        assert_eq!(start.config, Path::new(".claude"));
        pad.screen.take_tasks();
        let sent = Talk::sample(Phase::Sent, "fix the cart");
        pad.screen.sample_voice(sent, Some(start.clone()));
        pad.keys(Keys::default());
        let tasks = pad.screen.take_tasks();
        assert_eq!(tasks, [Task::Start(start, "fix the cart".into())]);
        pad.screen.started = Some("job-c".into());
        pad.board.on_message(&message("c", Event::Resumed), 9);
        if let Some(s) = pad.board.sessions.last_mut() {
            s.job = Some(Job {
                id: "job-c".into(),
                config: ".claude".into(),
                cwd: String::new(),
            });
        }
        pad.keys(Keys::default());
        assert_eq!(pad.screen.view, View::Open);
        assert_eq!(pad.screen.chat.map(|c| c.id).as_deref(), Some("c"));
    }

    #[test]
    fn folders_are_added_from_the_browser_and_removed_with_two_presses() {
        let root = std::env::current_dir().unwrap_or_default();
        let mut pad = Pad::new(two());
        pad.tap(Control::Menu);
        let mut used = past("shop", ".claude", 1);
        used.folder = root.join("src");
        pad.screen.set_past(vec![used], |_| true);
        pad.down(1);
        pad.screen.take_tasks();
        pad.tap(Control::A);
        let browse = Task::Browse(root.clone(), String::new());
        assert_eq!(
            pad.screen.take_tasks(),
            [browse],
            "beside the last one used"
        );
        let names = crate::folders::inside(&root).unwrap_or_default();
        pad.screen.set_names(&root, names, "docs");
        assert!(pad.screen.is_listed("src"));
        pad.tap(Control::A);
        assert_eq!(pad.screen.view, View::New);
        let focus = pad.screen.folder;
        assert_eq!(pad.screen.folders[focus].path, root.join("docs"));
        assert!(pad.screen.folders[focus].fresh);
        pad.tap(Control::X);
        assert_eq!(pad.screen.folders.len(), 2);
        pad.tap(Control::X);
        assert_eq!(pad.screen.folders.len(), 1);
        assert!(root.join("docs").is_dir(), "the folder itself stays");
        // Going up keeps the place.
        pad.down(5);
        pad.tap(Control::A);
        pad.screen.take_tasks();
        pad.tap(Control::Left);
        let up = root.parent().map(Path::to_path_buf).unwrap_or_default();
        let here = crate::agents::file_name(&root);
        assert_eq!(pad.screen.take_tasks(), [Task::Browse(up, here)]);
    }

    #[test]
    fn a_conversation_scrolls_within_its_length() {
        let mut pad = Pad::new(two());
        pad.tap(Control::A);
        pad.down(-3);
        let scroll = |pad: &Pad| pad.screen.chat.as_ref().map_or(-1.0, |c| c.scroll);
        assert!(scroll(&pad).abs() < 0.1, "nothing to scroll yet");
        if let Some(chat) = &pad.screen.chat {
            chat.laid.lock().map(|mut l| l.reach = 200.0).unwrap_or(());
        }
        pad.down(-1);
        assert!((scroll(&pad) - STEP).abs() < 0.1);
        pad.down(-9);
        assert!((scroll(&pad) - 200.0).abs() < 0.1);
    }

    /// A conversation with a link, code and a picture, drawn in 100 points each, 150 in view.
    fn with_things() -> Pad {
        let mut pad = conversation();
        let said = vec![
            Line::Claude("https://a.dev\n```\nls\n```".into()),
            Line::Pictures {
                yours: false,
                files: vec!["/a.png".into(), "/b.png".into()],
            },
        ];
        if let Some(chat) = &mut pad.screen.chat {
            chat.set_page(Page::new(said, None));
            draw(chat, &[200.0, 0.0]);
        }
        pad
    }

    fn draw(chat: &Chat, lines: &[f32]) {
        let page = chat.page.as_ref().map_or(0, page_id);
        let things = [(300.0, 400.0), (200.0, 300.0), (0.0, 100.0), (0.0, 100.0)];
        if let Ok(mut laid) = chat.laid.lock() {
            *laid = Laid {
                page,
                view: 150.0,
                reach: 250.0,
                lines: lines.to_vec(),
                things: things.to_vec(),
                spots: vec![(0, [10.0, 10.0, 60.0, 30.0])],
            };
        }
    }

    fn chat(pad: &Pad) -> Chat {
        pad.screen.chat.clone().unwrap_or_default()
    }

    #[test]
    fn chooses_links_code_and_pictures() {
        let mut pad = with_things();
        pad.tap(Control::Left);
        assert_eq!(chat(&pad).focus, Some(3), "the last one in view");
        pad.tap(Control::A);
        pad.tap(Control::Left);
        assert_eq!(
            chat(&pad).viewer.map(|v| v.file),
            Some("/a.png".into()),
            "to the other picture"
        );
        pad.tap(Control::Left);
        assert_eq!(chat(&pad).focus, Some(2), "code is not a picture");
        trigger(&mut pad, true);
        assert!(chat(&pad).viewer.is_some_and(|v| v.zoom > 1.0));
        pad.tap(Control::Y);
        let copied = Task::CopyPicture("/a.png".into());
        assert_eq!(pad.screen.take_tasks(), [copied]);
        pad.tap(Control::B);
        assert!(chat(&pad).viewer.is_none() && chat(&pad).focus.is_some());

        pad.tap(Control::Left);
        assert!((chat(&pad).scroll - 174.0).abs() < 0.1, "comes into view");
        pad.wait(LATER);
        pad.tap(Control::A);
        assert_eq!(pad.screen.take_tasks(), [Task::Copy("ls".into())]);
        pad.wait(LATER);
        pad.tap(Control::Left);
        let link = Thing::Link("https://a.dev".into());
        // Twice opens it once, and does not go to the terminal.
        assert_eq!((pad.tap(Control::A), pad.tap(Control::A)), (None, None));
        assert_eq!(pad.screen.take_tasks(), [Task::Visit(link)]);
        pad.keys(Keys {
            pressed: &[Control::Y],
            layer: true,
            ..Keys::default()
        });
        let copied = Task::Copy("https://a.dev".into());
        assert_eq!(pad.screen.take_tasks(), [copied]);
        pad.tap(Control::B);
        assert!(chat(&pad).focus.is_none(), "B lets go of it first");
        pad.tap(Control::B);
        assert!(pad.screen.chat.is_none());
    }

    #[test]
    fn a_file_is_read_over_the_conversation() {
        let mut pad = with_things();
        if let Some(chat) = &mut pad.screen.chat {
            assert_eq!(
                chat.act(Thing::File("/a.rs".into()), pad.now),
                Some(Task::Look("/a.rs".into()))
            );
            let page = Page::of_file(Path::new("/a.rs"), "fn main() {}");
            let file = Chat::of_file("/a.rs".into(), page);
            if let Ok(mut laid) = file.laid.lock() {
                laid.page = file.page.as_ref().map_or(0, page_id);
                laid.reach = 500.0;
            }
            chat.reader = Some(Box::new(file));
        }
        let scroll = |pad: &Pad| chat(pad).reader.map_or(-1.0, |r| r.scroll);
        pad.down(1);
        assert!((scroll(&pad) - 410.0).abs() < 0.1, "down from its start");
        pad.tap(Control::Y);
        pad.tap(Control::X);
        assert_eq!(
            pad.screen.take_tasks(),
            [
                Task::Copy("fn main() {}".into()),
                Task::Visit(Thing::File("/a.rs".into()))
            ]
        );
        pad.tap(Control::B);
        assert!(chat(&pad).reader.is_none() && pad.screen.chat.is_some());
    }

    #[test]
    fn a_subagent_opens_over_the_conversation() {
        let mut pad = conversation();
        let agents = crate::subagents::samples();
        let line = Line::Agent {
            call: agents[0].call.clone(),
            name: String::new(),
        };
        let page = Page::with_agents(vec![line], None, &agents, true);
        let running = page.messages.last().map_or(0, |m| m.blocks.len());
        assert_eq!(
            (page.things.len(), running),
            (3, 2),
            "one done, two running"
        );
        let file = agents[0].file.clone();
        if let Some(chat) = &mut pad.screen.chat {
            chat.set_page(page);
            chat.focus = Some(0);
        }
        pad.tap(Control::A);
        assert_eq!(pad.screen.take_tasks(), [Task::Agent(file.clone())]);
        if let Some(chat) = &mut pad.screen.chat {
            let said = Page::new(vec![Line::Claude("Found.".into())], None);
            chat.reader = Some(Box::new(Chat::of_agent(file, "Find it".into(), said)));
        }
        pad.tap(Control::X);
        pad.tap(Control::Y);
        let copied = Task::Copy("Found.".into());
        assert_eq!(pad.screen.take_tasks(), [copied]);
    }

    #[test]
    fn scrolls_while_you_talk() {
        let mut pad = with_things();
        let talk = Talk::sample(Phase::Listening, "and then");
        pad.screen.sample_voice(talk, None);
        pad.down(-1);
        assert!((chat(&pad).scroll - STEP).abs() < 0.1);
        assert!(pad.screen.voice.is_some());
    }

    #[test]
    fn a_alone_chooses_and_then_uses() {
        let mut pad = with_things();
        pad.tap(Control::A);
        assert_eq!(chat(&pad).focus, None, "it may be the first of two");
        pad.wait(LATER);
        assert_eq!(chat(&pad).focus, Some(3));
        pad.tap(Control::A);
        assert!(chat(&pad).viewer.is_some());

        let mut pad = with_things();
        pad.tap(Control::A);
        assert!(matches!(pad.tap(Control::A), Some(Leave::Go(_))));
    }

    #[test]
    fn the_mouse_chooses_what_it_goes_over() {
        let mut pad = with_things();
        let at = |pad: &mut Pad, x: f32, rt: bool| {
            pad.keys(Keys {
                mouse: Some((x, 20.0)),
                rt,
                ..Keys::default()
            });
        };
        at(&mut pad, 30.0, false);
        assert_eq!(chat(&pad).focus, None, "at rest it chooses nothing");
        at(&mut pad, 35.0, false);
        assert_eq!(chat(&pad).focus, Some(0));
        at(&mut pad, 35.0, true);
        let link = Thing::Link("https://a.dev".into());
        assert_eq!(pad.screen.take_tasks(), [Task::Visit(link)]);
        assert!(
            pad.screen.sheet.is_none(),
            "RT clicks, and takes no picture"
        );
        at(&mut pad, 90.0, false);
        assert_eq!(chat(&pad).focus, None);
        // What the arrows choose stays when the mouse moves elsewhere.
        pad.tap(Control::Left);
        at(&mut pad, 95.0, false);
        at(&mut pad, 99.0, false);
        assert_eq!(chat(&pad).focus, Some(3));
    }

    #[test]
    fn what_you_read_stays_when_more_is_said() {
        let mut pad = with_things();
        pad.tap(Control::Left);
        pad.tap(Control::Left);
        pad.tap(Control::Left);
        let before = chat(&pad);
        let mut lines = before.page.map(|p| p.lines.clone()).unwrap_or_default();
        lines.remove(1);
        lines.push(Line::You("more".into()));
        if let Some(chat) = &mut pad.screen.chat {
            chat.set_page(Page::new(lines, None));
            assert_eq!(chat.focus, Some(1), "the code is still in focus");
            draw(chat, &[260.0, 0.0]);
        }
        pad.keys(Keys::default());
        assert!((chat(&pad).scroll - before.scroll - 60.0).abs() < 0.1);
        pad.keys(Keys::default());
        assert!((chat(&pad).scroll - before.scroll - 60.0).abs() < 0.1);
    }
}
