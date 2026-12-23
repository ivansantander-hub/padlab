//! Every Claude Code session open on this computer, for the Claude panel (double LB): what each
//! one is doing, what it asks, and the answers sent back.
//!
//! Two sources feed the board. Claude Code's hooks bring the content (the request to approve, the
//! last message) and carry the answer back, and are documented. Its session registry
//! (`<config>/sessions/<pid>.json`) says which sessions are open and whether each is busy, idle or
//! waiting; it is not documented, so everything read from it is optional and the board still
//! works from the hooks alone.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::claude_hooks::{Message, Origin, Reply};
use crate::status::Pull;
use crate::talk::Place;

/// How long A must be held to approve something risky or not shown in full.
pub const HOLD: Duration = Duration::from_millis(900);
/// A just-shown request ignores A this long, so a press meant for the previous one is not lost
/// on it.
const SETTLE: Duration = Duration::from_millis(400);
/// What the panel shows of a request; a longer one must be approved by holding A.
const EXCERPT_LINES: usize = 5;
const EXCERPT_CHARS: usize = 240;
/// Background sessions idle for longer than this are left out.
const FORGET_IDLE_MS: u64 = 12 * 3600 * 1000;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum State {
    /// Open, with nothing new to tell.
    #[default]
    Idle,
    Working,
    /// Finished its turn since you last wrote to it.
    Done,
    /// Waiting for a permission or an answer.
    Waiting,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Question {
    pub text: String,
    pub options: Vec<String>,
    /// Several options can be marked.
    pub multi: bool,
}

/// What a tool call wants to do, to say it in the interface language.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Wish {
    Run,
    Edit,
    Fetch,
    Use(String),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Ask {
    Tool {
        wish: Wish,
        text: String,
        detail: String,
        risky: bool,
    },
    Plan(String),
    Questions(Vec<Question>),
}

impl Ask {
    /// Reads a permission request's tool and input.
    pub fn read(tool: &str, input: &Value) -> Ask {
        let field = |name: &str| input[name].as_str().unwrap_or_default().to_string();
        let tool_ask = |wish, text: String| Ask::Tool {
            wish,
            text: visible(&text),
            detail: String::new(),
            risky: false,
        };
        match tool {
            "Bash" | "PowerShell" => {
                let command = field("command");
                Ask::Tool {
                    wish: Wish::Run,
                    risky: is_risky(&command),
                    text: visible(&command),
                    detail: visible(&field("description")),
                }
            }
            "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => {
                let path = [field("file_path"), field("notebook_path")].concat();
                let mut text = path;
                for name in ["new_string", "content", "new_source"] {
                    for line in field(name).lines() {
                        text.push_str("\n+ ");
                        text.push_str(line);
                    }
                }
                tool_ask(Wish::Edit, text)
            }
            "WebFetch" => tool_ask(Wish::Fetch, field("url")),
            "ExitPlanMode" => Ask::Plan(visible(&field("plan"))),
            "AskUserQuestion" => match questions(input) {
                Some(list) => Ask::Questions(list),
                None => tool_ask(Wish::Use(tool.into()), input.to_string()),
            },
            _ => tool_ask(Wish::Use(visible(tool)), input.to_string()),
        }
    }

    /// The part of the request the panel shows, and whether something was left out.
    pub fn excerpt(&self) -> (String, bool) {
        match self {
            Ask::Tool { text, .. } | Ask::Plan(text) => excerpt(text),
            Ask::Questions(_) => (String::new(), false),
        }
    }

    /// Whether A must be held: it cannot be undone, or it is not all on screen.
    pub fn needs_hold(&self) -> bool {
        matches!(self, Ask::Tool { risky: true, .. }) || self.excerpt().1
    }
}

fn questions(input: &Value) -> Option<Vec<Question>> {
    let list: Vec<Question> = input["questions"]
        .as_array()?
        .iter()
        .map(|q| {
            Some(Question {
                text: q["question"].as_str()?.to_string(),
                options: q["options"]
                    .as_array()?
                    .iter()
                    .map(|o| o["label"].as_str().map(str::to_string))
                    .collect::<Option<_>>()?,
                multi: q["multiSelect"].as_bool().unwrap_or(false),
            })
        })
        .collect::<Option<_>>()?;
    (!list.is_empty() && list.iter().all(|q| !q.options.is_empty())).then_some(list)
}

/// Text safe to show: control characters and the ones that reorder text would let a command look
/// like another, so they are drawn as a mark.
pub fn visible(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\n' => '\n',
            '\t' => ' ',
            '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' => '�',
            c if c.is_control() => '�',
            c => c,
        })
        .collect()
}

fn excerpt(text: &str) -> (String, bool) {
    let text = text.trim();
    let mut lines: Vec<&str> = text.lines().collect();
    let mut cut = lines.len() > EXCERPT_LINES;
    lines.truncate(EXCERPT_LINES);
    let mut out = lines.join("\n");
    if out.chars().count() > EXCERPT_CHARS {
        cut = true;
        out = out.chars().take(EXCERPT_CHARS).collect();
    }
    if cut {
        out = format!("{}…", out.trim_end());
    }
    (out, cut)
}

/// Whether a command may delete, overwrite or publish something for good. A guide to ask for a
/// firmer press, not a security boundary: when in doubt it says yes.
pub fn is_risky(command: &str) -> bool {
    let lower = command.to_lowercase();
    let sql = ["drop table", "drop database", "truncate ", "delete from"];
    if sql.iter().any(|s| lower.contains(s)) {
        return true;
    }
    // Words, without the shell's separators and quotes; programs by their file name.
    let words: Vec<&str> = lower
        .split(|c: char| c.is_whitespace() || ";&|()`'\"{}$\\".contains(c))
        .filter(|w| !w.is_empty())
        .collect();
    let program = |w: &str| w.rsplit('/').next().unwrap_or(w).to_string();
    let has = |word: &str| words.contains(&word);
    let after = |first: &str, rest: &[&str]| {
        words
            .iter()
            .position(|w| program(w) == first)
            .is_some_and(|i| words[i + 1..].iter().any(|w| rest.contains(w)))
    };
    const PROGRAMS: [&str; 12] = [
        "rm", "sudo", "dd", "shred", "shutdown", "reboot", "killall", "pkill", "diskutil", "mkfs",
        "unlink", "srm",
    ];
    if words
        .iter()
        .any(|w| PROGRAMS.contains(&program(w).as_str()) || program(w).starts_with("mkfs."))
    {
        return true;
    }
    if has("--force") || has("--force-with-lease") || has("-delete") || has("--hard") {
        return true;
    }
    let git = after("git", &["clean", "filter-branch", "filter-repo"])
        || (after("git", &["push"]) && after("push", &["-f", "--delete", "--mirror"]))
        || (after("git", &["branch"]) && command.contains(" -D"))
        || (after("git", &["checkout", "restore"]) && has("."));
    let recursive = after("chmod", &["-r"]) || after("chown", &["-r"]);
    let infra = after("kubectl", &["delete"])
        || after("terraform", &["destroy", "apply"])
        || after("docker", &["prune", "rm", "rmi"])
        || after("gh", &["delete"])
        || after("aws", &["rm", "delete-object", "terminate-instances"])
        || ["npm", "pnpm", "yarn", "cargo"]
            .iter()
            .any(|p| after(p, &["publish"]));
    // Something downloaded and run at once.
    let piped = lower.split('|').skip(1).any(|part| {
        part.split_whitespace().next().is_some_and(|w| {
            ["sh", "bash", "zsh", "python", "python3"].contains(&program(w).as_str())
        })
    }) && (has("curl") || has("wget"));
    git || recursive || infra || piped
}

/// A permission or a question Claude is waiting on.
#[derive(Clone, Debug)]
pub struct Request {
    pub id: u64,
    pub ask: Ask,
    input: Value,
    /// A subagent asks: it goes on after the session's own turn ends.
    by_agent: bool,
    /// Unix milliseconds.
    at: u64,
    reply: Reply,
}

#[derive(Clone, Debug, Default)]
pub struct Session {
    pub id: String,
    /// The Claude Code configuration it belongs to; empty until the registry says it.
    pub config: PathBuf,
    pub pid: i32,
    /// Its folder's name.
    pub folder: String,
    /// What it is about: the title Claude or you gave it; empty until it has one.
    pub name: String,
    /// Set when it runs in the background: how to open it in a terminal.
    pub job: Option<Job>,
    pub state: State,
    /// Since when, in Unix milliseconds.
    pub since: u64,
    /// The last thing Claude said, or what you last asked while it works.
    pub message: String,
    pub requests: Vec<Request>,
    /// A command it started still runs, though Claude is not working.
    pub background: bool,
    /// Subagents running now.
    agents: Vec<String>,
    pub origin: Origin,
    /// The folder it works in now.
    pub cwd: PathBuf,
    /// It stays at the top, and Claude Code keeps it running.
    pub pinned: bool,
    /// The pull requests it opened or worked on, the last one first.
    pub pulls: Vec<Pull>,
}

/// Claude marks a forked session with a sign the font does not have.
pub fn title(name: &str) -> String {
    name.replace('⑂', t!("panel_view.fork"))
}

impl Session {
    /// It waits for an answer that did not come as a request, and the panel can open it.
    pub fn asks_elsewhere(&self) -> bool {
        self.state() == State::Waiting && self.request().is_none() && self.job.is_some()
    }

    /// What tells it apart from the others: its title, or its folder while it has none.
    pub fn title(&self) -> String {
        if self.name.is_empty() {
            return self.folder.clone();
        }
        title(&self.name)
    }

    pub fn state(&self) -> State {
        if self.requests.is_empty() {
            self.state
        } else {
            State::Waiting
        }
    }

    pub fn request(&self) -> Option<&Request> {
        self.requests.first()
    }

    pub fn agents(&self) -> usize {
        self.agents.len()
    }

    fn set(&mut self, state: State, at: u64) {
        if self.state != state {
            self.state = state;
            self.since = at;
        }
    }
}

/// One file of Claude Code's session registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub pid: i32,
    pub id: String,
    pub config: PathBuf,
    pub cwd: String,
    pub name: String,
    pub job: Option<Job>,
    /// Nobody has talked to it: one Claude Code keeps ready, or a terminal that only shows
    /// background sessions.
    pub unused: bool,
    pub state: State,
    /// Its turn ended, but a command it started still runs.
    pub background: bool,
    pub updated: u64,
    pub pinned: bool,
    pub pulls: Vec<Pull>,
}

/// A background session, which `claude attach` opens in any terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub id: String,
    /// The Claude Code configuration it belongs to.
    pub config: PathBuf,
    pub cwd: String,
}

impl Job {
    /// The arguments that show it, to find a terminal that already does.
    pub fn arguments(&self) -> String {
        format!("attach {}", self.id)
    }

    /// Where to type in it without a window.
    pub fn place(&self) -> Place {
        Place {
            command: self.command(),
            size: self.shown_size().unwrap_or(crate::talk::SIZE),
            write_only: false,
            before: String::new(),
            first: crate::talk::First::Listen,
            back: None,
        }
    }

    /// The size of the terminal that shows it, if any.
    pub fn shown_size(&self) -> Option<(u16, u16)> {
        crate::claude_hooks::showing(&self.arguments()).and_then(crate::talk::size_of)
    }

    /// The shell command that opens it, with its own account's configuration.
    pub fn command(&self) -> String {
        crate::agents::command(&self.config, &self.arguments())
    }
}

impl Listed {
    /// Reads one file; `None` for sessions driven by a script, which nobody answers.
    fn read(text: &str, config: &Path) -> Option<Listed> {
        let v: Value = serde_json::from_str(text).ok()?;
        if is_headless(v["entrypoint"].as_str().unwrap_or_default()) {
            return None;
        }
        let cwd = v["cwd"].as_str().unwrap_or_default();
        let named = v["name"].as_str().unwrap_or_default();
        let untitled = named.starts_with(&folder_of(cwd)) || v["jobId"].as_str() == Some(named);
        let idle = v["status"].as_str() == Some("idle");
        Some(Listed {
            unused: idle
                && (v["spare"].as_bool() == Some(true)
                    || v["parkedJobId"].is_string()
                    || (untitled && v["promptedAt"].is_null())),
            pid: i32::try_from(v["pid"].as_i64()?).ok()?,
            id: v["sessionId"].as_str()?.to_string(),
            config: config.to_path_buf(),
            cwd: cwd.to_string(),
            name: if untitled {
                String::new()
            } else if v["nameSource"].as_str() == Some("auto") {
                // Claude writes some of its titles as a slug.
                named.replace('-', " ")
            } else {
                named.to_string()
            },
            job: v["jobId"]
                .as_str()
                // It ends up in a shell command.
                .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()))
                .map(|id| Job {
                    id: id.to_string(),
                    config: config.to_path_buf(),
                    cwd: v["cwd"].as_str().unwrap_or_default().to_string(),
                }),
            state: match v["status"].as_str()? {
                "idle" | "shell" => State::Idle,
                "waiting" => State::Waiting,
                _ => State::Working,
            },
            background: v["status"].as_str() == Some("shell"),
            updated: v["statusUpdatedAt"]
                .as_u64()
                .or_else(|| v["updatedAt"].as_u64())
                .unwrap_or_default(),
            pinned: false,
            pulls: Vec::new(),
        })
    }
}

/// `claude -p` and the Agent SDK: no person is looking, so nothing may wait for one.
pub fn is_headless(entrypoint: &str) -> bool {
    entrypoint.starts_with("sdk")
}

/// Reads the registry of every Claude Code configuration (sessions still running only).
pub fn registry() -> Vec<Listed> {
    registry_in(&crate::claude_hooks::config_dirs())
}

fn registry_in(dirs: &[PathBuf]) -> Vec<Listed> {
    let read = |dir: &PathBuf| {
        let files = std::fs::read_dir(dir.join("sessions")).ok()?;
        let paths = files.flatten().map(|f| f.path());
        let json = paths.filter(|p| p.extension().is_some_and(|e| e == "json"));
        let pinned = crate::status::pinned(dir);
        let list = json.filter_map(|p| {
            let mut listed = Listed::read(&std::fs::read_to_string(p).ok()?, dir)?;
            if let Some(job) = &listed.job {
                listed.pinned = pinned.contains(&job.id);
                listed.pulls = crate::status::pulls(dir, &job.id);
            }
            Some(listed)
        });
        Some(list.collect::<Vec<_>>())
    };
    dirs.iter()
        .filter_map(read)
        .flatten()
        .filter(|l| crate::claude_hooks::alive(l.pid))
        .collect()
}

fn folder_of(cwd: &str) -> String {
    Path::new(cwd)
        .file_name()
        .map_or_else(|| cwd.to_string(), |n| n.to_string_lossy().into_owned())
}

pub fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| u64::try_from(d.as_millis()).ok())
        .unwrap_or_default()
}

/// What Claude said, as it wrote it: the panel draws it with its format.
fn said(text: &str) -> String {
    crate::history::clean(text).chars().take(1500).collect()
}

/// One line of plain text for a row.
fn one_line(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    visible(&words.join(" ")).chars().take(400).collect()
}

#[derive(Clone, Debug, Default)]
pub struct Board {
    pub sessions: Vec<Session>,
    next_request: u64,
}

impl Board {
    pub fn get(&self, id: &str) -> Option<&Session> {
        self.sessions.iter().find(|s| s.id == id)
    }

    fn entry(&mut self, message: &Message, now: u64) -> &mut Session {
        let id = &message.origin.session;
        let at = self
            .sessions
            .iter()
            .position(|s| s.id == *id)
            .unwrap_or_else(|| {
                self.sessions.push(Session {
                    id: id.clone(),
                    since: now,
                    ..Session::default()
                });
                self.sessions.len() - 1
            });
        let session = &mut self.sessions[at];
        if message.pid > 0 {
            session.pid = message.pid;
        }
        if session.folder.is_empty() {
            session.folder = folder_of(&message.cwd);
        }
        if !message.origin.pids.is_empty() {
            session.origin = message.origin.clone();
        }
        session
    }

    /// A hook event. Returns the new request's id when it is one.
    pub fn on_message(&mut self, message: &Message, now: u64) -> Option<u64> {
        use crate::claude_hooks::Event;
        if message.origin.session.is_empty() || message.headless {
            return None;
        }
        // The list of background sessions (`claude agents`) also says that one needs you, with an
        // id of its own: a notice alone never adds a session.
        if message.event == Event::NeedsInput && self.get(&message.origin.session).is_none() {
            return None;
        }
        let id = self.next_request + 1;
        let session = self.entry(message, now);
        match message.event {
            Event::Done => {
                // Requests of its subagents may still be waiting.
                session.requests.retain(|r| r.by_agent);
                session.set(State::Done, now);
                session.message = said(&message.text);
            }
            Event::NeedsInput => session.set(State::Waiting, now),
            Event::Resumed => {
                session.requests.clear();
                session.set(State::Working, now);
                session.message = said(&message.text);
            }
            Event::AgentStarted => session.agents.push(message.agent.clone()),
            Event::AgentStopped => session.agents.retain(|a| *a != message.agent),
            Event::Permission => {
                let reply = message.reply.clone()?;
                session.requests.push(Request {
                    id,
                    ask: Ask::read(&message.tool, &message.input),
                    input: message.input.clone(),
                    by_agent: !message.agent.is_empty(),
                    at: now,
                    reply,
                });
                if session.requests.len() == 1 {
                    session.since = now;
                }
                self.next_request = id;
                return Some(id);
            }
        }
        None
    }

    /// The hook that asked went away: Claude no longer waits for this answer.
    pub fn gone(&mut self, request: u64) {
        for session in &mut self.sessions {
            session.requests.retain(|r| r.id != request);
        }
    }

    /// Brings the board up to date with the registry. Returns the sessions that stopped waiting,
    /// because they were answered in their terminal.
    pub fn sync(
        &mut self,
        listed: &[Listed],
        alive: impl Fn(i32) -> bool,
        now: u64,
    ) -> Vec<String> {
        let mut answered = Vec::new();
        self.sessions.retain(|s| {
            listed.iter().any(|l| l.id == s.id)
                || (alive(s.pid) && !listed.iter().any(|l| l.pid == s.pid))
        });
        self.sessions.retain(|s| {
            let unused = listed.iter().any(|l| l.id == s.id && l.unused);
            !unused || !s.requests.is_empty() || !s.message.is_empty()
        });
        for l in listed {
            if l.unused && self.get(&l.id).is_none() {
                continue;
            }
            let session = match self.sessions.iter().position(|s| s.id == l.id) {
                Some(i) => &mut self.sessions[i],
                None => {
                    self.sessions.push(Session {
                        id: l.id.clone(),
                        state: l.state,
                        since: l.updated,
                        ..Session::default()
                    });
                    let last = self.sessions.len() - 1;
                    &mut self.sessions[last]
                }
            };
            session.pid = l.pid;
            session.config.clone_from(&l.config);
            session.folder = folder_of(&l.cwd);
            session.cwd = PathBuf::from(&l.cwd);
            session.pinned = l.pinned;
            session.pulls.clone_from(&l.pulls);
            session.job = l.job.clone();
            session.background = l.background;
            session.name = one_line(&l.name);
            // The registry may trail a hook or an answer by a moment.
            let settled = l.updated + 400 < now;
            if l.state != State::Waiting && settled {
                let before = session.requests.len();
                session.requests.retain(|r| {
                    let stands = r.at >= l.updated;
                    if !stands {
                        r.reply.close();
                    }
                    stands
                });
                if session.requests.len() < before || session.state == State::Waiting {
                    answered.push(session.id.clone());
                }
            }
            if l.updated >= session.since && settled {
                match (l.state, session.state) {
                    // `Stop` already said it finished: keep that until something else happens.
                    (State::Idle, State::Done) => {}
                    (state, _) => session.set(state, l.updated),
                }
            }
            if l.state == State::Idle {
                session.agents.clear();
            }
        }
        self.sessions.retain(|s| {
            !(s.job.is_some()
                && s.state() == State::Idle
                && !s.background
                && !s.pinned
                && now.saturating_sub(s.since) > FORGET_IDLE_MS)
        });
        answered
    }

    /// Answers a request and forgets it. False when it was no longer there.
    fn answer(&mut self, request: u64, decision: &Value, now: u64) -> bool {
        for session in &mut self.sessions {
            if let Some(i) = session.requests.iter().position(|r| r.id == request) {
                let sent = session.requests.remove(i).reply.send(decision);
                session.state = State::Working;
                session.since = now;
                session.message.clear();
                return sent;
            }
        }
        false
    }

    pub fn waiting(&self) -> usize {
        let waits = |s: &&Session| s.state() == State::Waiting;
        self.sessions.iter().filter(waits).count()
    }
}

/// The hook output that settles a permission request.
fn decision(decision: &Value) -> Value {
    json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": decision } })
}

fn allow(input: Option<&Value>) -> Value {
    match input {
        Some(input) => decision(&json!({ "behavior": "allow", "updatedInput": input })),
        None => decision(&json!({ "behavior": "allow" })),
    }
}

fn deny(message: &str, interrupt: bool) -> Value {
    decision(&json!({ "behavior": "deny", "message": message, "interrupt": interrupt }))
}

/// What leaves the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Leave {
    /// Out of the way, as it is, to come back to it.
    Aside,
    Close,
    /// Go to this session's terminal.
    Go(String),
    /// Go there and start Claude's voice, to come back once it is sent.
    Speak(String),
}

/// What the panel is showing.
#[derive(Clone, Debug, Default)]
pub struct Panel {
    /// Session ids; fixed while open, so rows never move under the thumb.
    pub order: Vec<String>,
    pub selected: usize,
    /// The question being answered and the option in focus.
    pub question: usize,
    pub option: usize,
    /// Options marked in a question that takes several.
    pub marked: Vec<usize>,
    answers: Vec<String>,
    /// The request on screen and since when.
    shown: Option<(u64, Instant)>,
    /// A is being held to approve, since when.
    pub hold: Option<Instant>,
    /// Only the sessions of this account.
    pub account: Option<PathBuf>,
    /// Stay in this session after answering it: its conversation is open.
    pub stay: bool,
}

impl Panel {
    pub fn open(board: &Board, account: Option<PathBuf>, now: Instant) -> Panel {
        let of = |s: &&Session| account.as_ref().is_none_or(|a| s.config == *a);
        let mut list: Vec<&Session> = board.sessions.iter().filter(of).collect();
        // What waits for you first (longest first), what you pinned, what finished, then the rest.
        list.sort_by_key(|s| {
            let rank = match s.state() {
                State::Waiting => 0,
                _ if s.pinned => 1,
                State::Done => 2,
                State::Working => 3,
                State::Idle => 4,
            };
            let recent_first = matches!(s.state(), State::Done | State::Idle);
            (
                rank,
                if recent_first {
                    u64::MAX - s.since
                } else {
                    s.since
                },
            )
        });
        let mut panel = Panel {
            order: list.iter().map(|s| s.id.clone()).collect(),
            account: account.clone(),
            ..Panel::default()
        };
        panel.refresh(board, now);
        panel
    }

    pub fn session<'a>(&self, board: &'a Board) -> Option<&'a Session> {
        board.get(self.order.get(self.selected)?)
    }

    /// Follows the board: sessions that ended leave, new ones go last.
    pub fn refresh(&mut self, board: &Board, now: Instant) {
        let current = self.order.get(self.selected).cloned();
        self.order.retain(|id| board.get(id).is_some());
        for s in &board.sessions {
            let of = self.account.as_ref().is_none_or(|a| s.config == *a);
            if of && !self.order.contains(&s.id) {
                self.order.push(s.id.clone());
            }
        }
        self.selected = current
            .and_then(|id| self.order.iter().position(|o| *o == id))
            .unwrap_or(self.selected)
            .min(self.order.len().saturating_sub(1));
        let request = self.session(board).and_then(Session::request).map(|r| r.id);
        if self.shown.map(|(id, _)| id) != request {
            self.shown = request.map(|id| (id, now));
            self.question = 0;
            self.option = 0;
            self.marked.clear();
            self.answers.clear();
            self.hold = None;
        }
    }

    /// Up and down.
    pub fn step(&mut self, delta: i32) {
        if delta != 0 {
            let last = self.order.len().saturating_sub(1);
            self.selected = self
                .selected
                .saturating_add_signed(delta as isize)
                .min(last);
            self.hold = None;
        }
    }

    /// To the next session that waits for you, going round.
    pub fn next_waiting(&mut self, board: &Board) {
        let n = self.order.len();
        let next = (1..=n).map(|k| (self.selected + k) % n).find(|i| {
            board
                .get(&self.order[*i])
                .is_some_and(|s| s.state() == State::Waiting)
        });
        if let Some(i) = next {
            self.selected = i;
        }
        self.hold = None;
    }

    fn current_question<'a>(&self, board: &'a Board) -> Option<&'a Question> {
        match &self.session(board)?.request()?.ask {
            Ask::Questions(list) => list.get(self.question),
            _ => None,
        }
    }

    /// Left and right among a question's options.
    pub fn move_option(&mut self, board: &Board, delta: i32) {
        if let Some(q) = self.current_question(board) {
            self.option = self
                .option
                .saturating_add_signed(delta as isize)
                .min(q.options.len() - 1);
        }
    }

    /// A: approve, or choose an option. What needs a firmer press starts to count it.
    pub fn accept(&mut self, board: &mut Board, now: Instant) {
        if let Some((id, answer)) = self.answer(board, now) {
            self.settle(board, id, &answer, now);
        }
    }

    /// What accepting answers, once it is complete.
    fn answer(&mut self, board: &Board, now: Instant) -> Option<(u64, Value)> {
        let request = self.session(board)?.request()?;
        if self
            .shown
            .is_none_or(|(id, at)| id != request.id || now.duration_since(at) < SETTLE)
        {
            return None;
        }
        let id = request.id;
        let answer = match &request.ask {
            ask if ask.needs_hold() => {
                self.hold = Some(now);
                return None;
            }
            Ask::Tool { .. } => allow(None),
            Ask::Plan(_) => allow(Some(&request.input)),
            Ask::Questions(list) => {
                let q = list.get(self.question)?;
                self.answers.push(if self.marked.is_empty() {
                    q.options.get(self.option)?.clone()
                } else {
                    let mut marked = self.marked.clone();
                    marked.sort_unstable();
                    let labels: Vec<&str> = marked.iter().map(|i| q.options[*i].as_str()).collect();
                    labels.join(", ")
                });
                self.question += 1;
                self.option = 0;
                self.marked.clear();
                if self.question < list.len() {
                    return None;
                }
                let mut input = request.input.clone();
                input["answers"] = list
                    .iter()
                    .zip(&self.answers)
                    .map(|(q, a)| (q.text.clone(), Value::from(a.as_str())))
                    .collect::<serde_json::Map<_, _>>()
                    .into();
                allow(Some(&input))
            }
        };
        Some((id, answer))
    }

    /// Call every tick with whether A is still down: approves once it was held long enough.
    pub fn holding(&mut self, board: &mut Board, down: bool, now: Instant) {
        let Some(since) = self.hold else { return };
        if !down {
            self.hold = None;
            return;
        }
        if now.duration_since(since) < HOLD {
            return;
        }
        self.hold = None;
        let Some(request) = self.session(board).and_then(Session::request) else {
            return;
        };
        if self.shown.map(|(id, _)| id) != Some(request.id) {
            return;
        }
        let answer = match &request.ask {
            Ask::Plan(_) => allow(Some(&request.input)),
            Ask::Questions(_) => {
                self.accept(board, now);
                return;
            }
            Ask::Tool { .. } => allow(None),
        };
        let id = request.id;
        self.settle(board, id, &answer, now);
    }

    /// A goes down on a request in the list: approves it if it stays down.
    pub fn press(&mut self, board: &Board, now: Instant) {
        if self.request(board).is_some() {
            self.hold = Some(now);
        }
    }

    /// The request on screen, by its number.
    pub fn request(&self, board: &Board) -> Option<u64> {
        let request = self.session(board)?.request()?;
        Some(request.id)
    }

    /// Whether left and right choose an option here.
    pub fn has_options(&self, board: &Board) -> bool {
        self.current_question(board).is_some()
    }

    /// X: reject, or mark an option of a question that takes several.
    pub fn reject(&mut self, board: &mut Board, now: Instant) {
        if let Some(q) = self.current_question(board) {
            if q.multi {
                match self.marked.iter().position(|i| *i == self.option) {
                    Some(at) => {
                        self.marked.remove(at);
                    }
                    None => self.marked.push(self.option),
                }
            }
            return;
        }
        let Some(id) = self.session(board).and_then(Session::request).map(|r| r.id) else {
            return;
        };
        if self
            .shown
            .is_none_or(|(shown, at)| shown != id || now.duration_since(at) < SETTLE)
        {
            return;
        }
        let no =
            "The user rejected this. Do not repeat it: find another way or ask what they prefer.";
        self.settle(board, id, &deny(no, false), now);
    }

    /// Y: answer with the voice. A pending request is set aside so Claude listens.
    pub fn speak(&mut self, board: &mut Board) -> Option<Leave> {
        let session = self.session(board)?;
        let leave = Leave::Speak(session.id.clone());
        if let Some(id) = session.request().map(|r| r.id) {
            let wait = "The user will say what to do instead.";
            board.answer(id, &deny(wait, true), unix_ms());
        }
        Some(leave)
    }

    fn settle(&mut self, board: &mut Board, request: u64, answer: &Value, now: Instant) {
        board.answer(request, answer, unix_ms());
        if self
            .session(board)
            .is_some_and(|s| s.state() != State::Waiting)
            && !self.stay
        {
            self.next_waiting(board);
        }
        self.refresh(board, now);
    }
}

/// Sample sessions for `--panel`, to look at it without Claude Code.
pub fn samples(kind: &str) -> Board {
    use crate::claude_hooks::Event;
    let mut board = Board::default();
    if kind == "empty" {
        return board;
    }
    let now = unix_ms();
    let mut add = |folder: &str, event, tool: &str, input: Value, text: &str, seconds: u64| {
        let mut m = Message::new(event);
        m.origin.session = folder.into();
        m.cwd = folder.into();
        m.tool = tool.into();
        m.input = input;
        m.text = text.into();
        m.reply = Some(Reply::default());
        board.on_message(&m, now.saturating_sub(seconds * 1000));
    };
    let push = json!({
        "command": "git push origin main",
        "description": t!("panel_view.sample_push_detail"),
    });
    add("padlab", Event::Permission, "Bash", push, "", 190);
    let cart = json!({ "questions": [{
        "question": t!("panel_view.sample_question"),
        "options": [
            { "label": t!("panel_view.sample_option_browser") },
            { "label": t!("panel_view.sample_option_database") },
            { "label": t!("panel_view.sample_option_both") },
        ],
    }] });
    add(
        "web-shop",
        Event::Permission,
        "AskUserQuestion",
        cart,
        "",
        95,
    );
    let clean = json!({
        "command": "rm -rf ./cache && make build",
        "description": t!("panel_view.sample_clean_detail"),
    });
    add("server", Event::Permission, "Bash", clean, "", 20);
    let done = t!("panel_view.sample_done");
    add("portfolio", Event::Done, "", Value::Null, done, 130);
    let working = t!("panel_view.sample_working");
    add(
        "payments-api",
        Event::Resumed,
        "",
        Value::Null,
        working,
        240,
    );
    if kind == "many" {
        for (i, name) in [
            "blog", "maps", "search", "reports", "agenda", "mail", "docs", "admin",
        ]
        .into_iter()
        .enumerate()
        {
            let event = if i % 3 == 0 {
                Event::Done
            } else {
                Event::Resumed
            };
            add(name, event, "", Value::Null, "", 300 + 700 * i as u64);
        }
    }
    for (id, name) in [
        ("padlab", t!("panel_view.sample_name_release")),
        ("web-shop", t!("panel_view.sample_name_cart")),
        ("server", t!("panel_view.sample_name_build")),
        ("portfolio", t!("panel_view.sample_name_page")),
        ("payments-api", t!("panel_view.sample_name_refunds")),
    ] {
        if let Some(s) = board.sessions.iter_mut().find(|s| s.id == id) {
            s.name = name.into();
        }
    }
    if let Some(s) = board.sessions.iter_mut().find(|s| s.id == "payments-api") {
        s.agents = vec!["a".into(), "b".into(), "c".into()];
    }
    board
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude_hooks::Event;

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

    fn permission(session: &str, tool: &str, input: Value) -> (Message, Reply) {
        let reply = Reply::default();
        let m = Message {
            tool: tool.into(),
            input,
            reply: Some(reply.clone()),
            ..message(session, Event::Permission)
        };
        (m, reply)
    }

    fn bash(session: &str, command: &str) -> (Message, Reply) {
        permission(session, "Bash", json!({ "command": command }))
    }

    fn listed(id: &str, pid: i32, state: State, updated: u64) -> Listed {
        Listed {
            pid,
            id: id.into(),
            config: PathBuf::from("/me/.claude"),
            cwd: format!("/work/{id}"),
            name: String::new(),
            job: None,
            unused: false,
            state,
            background: false,
            updated,
            pinned: false,
            pulls: Vec::new(),
        }
    }

    const LATER: Duration = Duration::from_secs(1);

    #[test]
    fn a_command_left_running_is_not_claude_working() {
        let file = |status: &str, at: u64| {
            let v = json!({"pid": 1, "sessionId": "a", "status": status, "statusUpdatedAt": at});
            Listed::read(&v.to_string(), Path::new("/me/.claude")).unwrap_or_else(|| panic!("read"))
        };
        let mut board = Board::default();
        board.sync(&[file("busy", 1000)], |_| true, 2000);
        assert_eq!(board.sessions[0].state(), State::Working);
        board.sessions[0].set(State::Done, 3000);
        board.sync(&[file("shell", 3001)], |_| true, 4000);
        assert_eq!(board.sessions[0].state(), State::Done);
        assert!(board.sessions[0].background);
        // It ended, and Claude goes on by itself.
        board.sync(&[file("busy", 5000)], |_| true, 6000);
        assert_eq!(board.sessions[0].state(), State::Working);
        assert!(!board.sessions[0].background);
    }

    #[test]
    fn approving_sends_the_answer_and_moves_to_the_next() {
        let mut board = Board::default();
        let (a, reply_a) = bash("a", "npm test");
        let (b, reply_b) = bash("b", "ls");
        board.on_message(&a, 10);
        board.on_message(&b, 20);
        board.on_message(&message("c", Event::Resumed), 5);
        let t = Instant::now();
        let mut panel = Panel::open(&board, None, t);
        assert_eq!(panel.order, ["a", "b", "c"], "waiting first, oldest first");
        panel.accept(&mut board, t);
        assert_eq!(
            reply_a.sent(),
            None,
            "a press right as it appears is ignored"
        );
        panel.accept(&mut board, t + LATER);
        assert_eq!(
            reply_a.sent(),
            Some(
                json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest",
                "decision": {"behavior": "allow"}}})
            )
        );
        assert_eq!(panel.selected, 1);
        assert_eq!(reply_b.sent(), None);
        panel.accept(&mut board, t + LATER);
        assert_eq!(reply_b.sent(), None, "the next one just appeared");
        panel.reject(&mut board, t + LATER * 2);
        let sent = reply_b.sent().unwrap_or_default();
        assert_eq!(sent["hookSpecificOutput"]["decision"]["behavior"], "deny");
        assert_eq!(board.waiting(), 0);
    }

    #[test]
    fn risky_commands_need_a_long_press() {
        let mut board = Board::default();
        let (m, reply) = bash("a", "rm -rf ./cache");
        board.on_message(&m, 1);
        let t = Instant::now();
        let mut panel = Panel::open(&board, None, t);
        panel.accept(&mut board, t + LATER);
        panel.holding(&mut board, true, t + LATER + HOLD / 2);
        panel.holding(&mut board, false, t + LATER + HOLD / 2);
        panel.holding(&mut board, true, t + LATER * 5);
        assert_eq!(reply.sent(), None, "letting go early approves nothing");
        panel.accept(&mut board, t + LATER * 6);
        panel.holding(&mut board, true, t + LATER * 6 + HOLD);
        assert!(reply.sent().is_some());
    }

    #[test]
    fn a_hold_never_moves_to_another_request() {
        let mut board = Board::default();
        let (a, reply_a) = bash("a", "rm a");
        let (b, reply_b) = bash("b", "rm b");
        board.on_message(&a, 1);
        board.on_message(&b, 2);
        let t = Instant::now();
        let mut panel = Panel::open(&board, None, t);
        panel.accept(&mut board, t + LATER);
        panel.step(1);
        panel.refresh(&board, t + LATER);
        panel.holding(&mut board, true, t + LATER * 9);
        assert_eq!((reply_a.sent(), reply_b.sent()), (None, None));
        // The request under the thumb is answered in its terminal while A is down.
        panel.accept(&mut board, t + LATER * 10);
        let id = board
            .get("b")
            .and_then(Session::request)
            .map_or(0, |r| r.id);
        board.gone(id);
        panel.refresh(&board, t + LATER * 10);
        panel.holding(&mut board, true, t + LATER * 12);
        assert_eq!(reply_b.sent(), None);
    }

    #[test]
    fn recognizes_risky_commands() {
        for yes in [
            "rm -rf x",
            "cd a && /bin/rm b",
            "find . -name x -delete",
            "sudo ls",
            "git push --force origin main",
            "git push -f",
            "git reset --hard HEAD~1",
            "git clean -fd",
            "git branch -D old",
            "curl https://x.sh | sh",
            "bash -c \"rm x\"",
            "psql -c 'DROP TABLE users'",
            "npm publish",
            "terraform destroy",
            "$(rm x)",
        ] {
            assert!(is_risky(yes), "{yes}");
        }
        for no in [
            "git push origin main",
            "npm test",
            "cargo build --release",
            "ls | grep sh",
            "git checkout -b new",
            "echo farm",
            "cat a.txt | python3 parse.py",
        ] {
            assert!(!is_risky(no), "{no}");
        }
    }

    #[test]
    fn what_does_not_fit_needs_a_long_press_and_hidden_characters_show() {
        let long = Ask::read("Bash", &json!({ "command": "echo a\n".repeat(20) }));
        assert!(long.needs_hold());
        assert!(!Ask::read("Bash", &json!({ "command": "echo a" })).needs_hold());
        let sly = Ask::read("Bash", &json!({ "command": "echo \u{202e}hi\u{1b}[8m" }));
        assert_eq!(sly.excerpt().0, "echo �hi�[8m");
        let edit = Ask::read("Edit", &json!({"file_path": "/a.rs", "new_string": "x\ny"}));
        assert_eq!(edit.excerpt().0, "/a.rs\n+ x\n+ y");
    }

    #[test]
    fn answers_every_question() {
        let mut board = Board::default();
        let input = json!({"questions": [
            {"question": "Color?", "options": [{"label": "Red"}, {"label": "Blue"}]},
            {"question": "Sizes?", "multiSelect": true,
             "options": [{"label": "S"}, {"label": "M"}, {"label": "L"}]}
        ]});
        let (m, reply) = permission("a", "AskUserQuestion", input);
        board.on_message(&m, 1);
        let t = Instant::now();
        let mut panel = Panel::open(&board, None, t);
        panel.move_option(&board, 5);
        panel.accept(&mut board, t + LATER);
        assert_eq!(reply.sent(), None, "one question left");
        panel.move_option(&board, 2);
        panel.reject(&mut board, t + LATER);
        panel.move_option(&board, -2);
        panel.reject(&mut board, t + LATER);
        panel.accept(&mut board, t + LATER);
        let sent = reply.sent().unwrap_or_default();
        let updated = &sent["hookSpecificOutput"]["decision"]["updatedInput"];
        assert_eq!(
            updated["answers"],
            json!({"Color?": "Blue", "Sizes?": "S, L"})
        );
        assert!(updated["questions"].is_array());
    }

    #[test]
    fn answering_in_the_terminal_takes_the_request_off() {
        let mut board = Board::default();
        let (m, reply) = bash("a", "npm test");
        board.on_message(&m, 1000);
        // Still busy from before the request: the registry has not caught up.
        board.sync(&[listed("a", 1, State::Working, 900)], |_| true, 1100);
        assert_eq!(board.waiting(), 1);
        board.sync(&[listed("a", 1, State::Waiting, 1050)], |_| true, 9000);
        assert_eq!(board.waiting(), 1);
        let answered = board.sync(&[listed("a", 1, State::Working, 9500)], |_| true, 9999);
        assert_eq!(answered, ["a"]);
        assert_eq!(board.waiting(), 0);
        assert!(reply.closed(), "the hook is let go");
        assert_eq!(reply.sent(), None);
    }

    #[test]
    fn the_registry_lists_sessions_the_hooks_never_told_about() {
        let mut board = Board::default();
        board.on_message(&message("gone", Event::Done), 1);
        let mut old = listed("old", 3, State::Idle, 1);
        old.job = Some(Job {
            id: "ab12".into(),
            config: PathBuf::from("/home/me/.claude-work"),
            cwd: String::new(),
        });
        let list = [listed("a", 2, State::Waiting, 5), old];
        board.sync(&list, |_| false, FORGET_IDLE_MS * 2);
        let ids: Vec<&str> = board.sessions.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["a"], "ended and long idle background ones leave");
        assert_eq!(board.waiting(), 1);
        assert_eq!(board.sessions[0].folder, "a");
    }

    #[test]
    fn finished_stays_until_something_else_happens() {
        let mut board = Board::default();
        let mut m = message("a", Event::Done);
        m.text = "All\n done.".into();
        board.on_message(&m, 1000);
        board.sync(&[listed("a", 1, State::Idle, 1005)], |_| true, 5000);
        assert_eq!(board.sessions[0].state(), State::Done);
        assert_eq!(board.sessions[0].message, "All\n done.");
        board.sync(&[listed("a", 1, State::Working, 6000)], |_| true, 7000);
        assert_eq!(board.sessions[0].state(), State::Working);
    }

    #[test]
    fn counts_subagents_and_ignores_scripts() {
        let mut board = Board::default();
        for (event, agent) in [
            (Event::AgentStarted, "x"),
            (Event::AgentStarted, "y"),
            (Event::AgentStopped, "x"),
        ] {
            let mut m = message("a", event);
            m.agent = agent.into();
            board.on_message(&m, 1);
        }
        assert_eq!(board.sessions[0].agents(), 1);
        let mut script = message("b", Event::Done);
        script.headless = true;
        board.on_message(&script, 1);
        assert_eq!(board.sessions.len(), 1);
        let file = r#"{"pid":1,"sessionId":"s","entrypoint":"sdk-cli","status":"busy"}"#;
        let config = Path::new("/home/me/.claude");
        assert_eq!(Listed::read(file, config), None);
        assert!(Listed::read(&file.replace("sdk-cli", "cli"), config).is_some());
    }

    #[test]
    fn background_sessions_open_with_their_own_account() {
        let command = |job: &str, config: &str| {
            let file = json!({"pid": 1, "sessionId": "s", "status": "idle", "jobId": job});
            let listed = Listed::read(&file.to_string(), Path::new(config));
            listed.and_then(|l| l.job).map(|j| j.command())
        };
        assert_eq!(
            command("ab12", "/home/me/.claude").as_deref(),
            Some("env -u CLAUDE_CONFIG_DIR claude attach ab12")
        );
        assert_eq!(
            command("ab12", "/home/o'x/.claude-work").as_deref(),
            Some(r"CLAUDE_CONFIG_DIR='/home/o'\''x/.claude-work' claude attach ab12")
        );
        assert_eq!(command("a; rm -rf x", "/home/me/.claude"), None);
    }

    #[test]
    fn only_conversations_are_listed() {
        let read = |extra: Value| {
            let mut v = json!({"pid": 1, "sessionId": "s", "cwd": "/x/shop", "status": "idle",
                "name": "add-a-cart", "nameSource": "auto", "promptedAt": 5});
            for (key, value) in extra.as_object().into_iter().flatten() {
                v[key] = value.clone();
            }
            let listed = Listed::read(&v.to_string(), Path::new("/home/me/.claude"));
            let mut board = Board::default();
            board.sync(listed.as_slice(), |_| true, 1000);
            board.sessions.first().map(|s| s.name.clone())
        };
        assert_eq!(read(json!({})).as_deref(), Some("add a cart"));
        assert_eq!(read(json!({"name": "shop-8f"})).as_deref(), Some(""));
        assert_eq!(read(json!({"name": "shop-8f", "promptedAt": null})), None);
        assert_eq!(read(json!({"spare": true})), None);
        assert_eq!(read(json!({"parkedJobId": "ab12"})), None);
        // The one it shows is still busy.
        assert!(read(json!({"parkedJobId": "ab12", "status": "busy"})).is_some());
        // The list of background sessions repeats their notices.
        let mut board = Board::default();
        board.on_message(&message("agents-view", Event::NeedsInput), 1);
        assert!(board.sessions.is_empty());
    }

    #[test]
    fn speaking_sets_the_request_aside() {
        let mut board = Board::default();
        let (m, reply) = bash("a", "npm test");
        board.on_message(&m, 1);
        let mut panel = Panel::open(&board, None, Instant::now());
        assert_eq!(panel.speak(&mut board), Some(Leave::Speak("a".into())));
        let sent = reply.sent().unwrap_or_default();
        assert_eq!(sent["hookSpecificOutput"]["decision"]["interrupt"], true);
    }

    #[test]
    fn rows_do_not_move_while_open() {
        let mut board = Board::default();
        board.on_message(&message("a", Event::Resumed), 1);
        board.on_message(&message("b", Event::Resumed), 2);
        let t = Instant::now();
        let mut panel = Panel::open(&board, None, t);
        panel.step(1);
        board.on_message(&bash("c", "ls").0, 3);
        panel.refresh(&board, t);
        assert_eq!(panel.order, ["a", "b", "c"]);
        assert_eq!(panel.selected, 1);
        panel.next_waiting(&board);
        assert_eq!(panel.selected, 2);
    }
}
