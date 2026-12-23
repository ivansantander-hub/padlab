//! Vibration when Claude Code finishes or needs an answer.
//!
//! Claude Code runs a command on its `Stop` and `Notification` hooks; PadLab installs
//! `padlab notify <event>` there. That command hands the event to the running PadLab through a
//! Unix socket next to its settings, and the app plays a pattern on the pad. When PadLab is not
//! running the command just exits, so Claude Code never waits on it.
//!
//! The command also says where Claude is running — its chain of parent processes, which ends in
//! the app holding the terminal (Terminal, iTerm, VS Code, Orca…) — so the switcher can mark that
//! app, and, inside Orca, the exact terminal. `UserPromptSubmit` clears the mark when you answer.
//!
//! `PermissionRequest` is the one hook that waits: its command keeps the socket open until the
//! Claude panel answers, and prints the answer for Claude Code. The terminal shows its own dialog
//! meanwhile, so answering there works as always; PadLab then lets the command go.

// The hand-off to the app is a Unix socket; on Windows the hook side only builds.
#![cfg_attr(not(unix), allow(dead_code, unused_imports, unused_variables))]
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// What Claude Code told us.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    /// Claude finished its turn.
    Done,
    /// Claude is waiting for you (a permission or a question).
    NeedsInput,
    /// You sent Claude a message: it is no longer waiting.
    Resumed,
    /// Claude asks to use a tool or asks a question; the hook waits for the answer.
    Permission,
    AgentStarted,
    AgentStopped,
}

impl Event {
    fn parse(word: &str) -> Option<Event> {
        match word.trim() {
            "done" | "stop" => Some(Event::Done),
            "input" | "notification" => Some(Event::NeedsInput),
            "resumed" | "prompt" => Some(Event::Resumed),
            "permission" => Some(Event::Permission),
            "agent-start" => Some(Event::AgentStarted),
            "agent-stop" => Some(Event::AgentStopped),
            _ => None,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Event::Done => "done",
            Event::NeedsInput => "input",
            Event::Resumed => "resumed",
            Event::Permission => "permission",
            Event::AgentStarted => "agent-start",
            Event::AgentStopped => "agent-stop",
        }
    }
}

/// Where a Claude session runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Origin {
    /// Claude Code's session id, to replace or clear that session's mark.
    pub session: String,
    /// The hook's parent processes, nearest first.
    pub pids: Vec<i32>,
    /// Their executable paths; one of them sits inside the host app's bundle.
    pub paths: Vec<String>,
    /// Orca's handle of the terminal, when Claude runs in Orca.
    pub terminal: Option<String>,
}

impl Origin {
    /// Whether this session runs inside the app with this bundle id, at `bundle_path` (or with
    /// that pid).
    pub fn in_app(&self, pid: i32, bundle: &str, bundle_path: &str) -> bool {
        // Orca keeps its terminals in a process of its own, outside the app.
        let orca = self.terminal.is_some() && bundle == crate::switcher::ORCA;
        if orca || self.pids.contains(&pid) {
            return true;
        }
        if bundle_path.is_empty() {
            return false;
        }
        let prefix = format!("{}/", bundle_path.trim_end_matches('/'));
        self.paths.iter().any(|p| p.starts_with(&prefix))
    }
}

/// The way back to a hook that waits for an answer.
#[derive(Clone, Debug, Default)]
pub struct Reply(std::sync::Arc<std::sync::Mutex<Line>>);

#[derive(Debug, Default)]
struct Line {
    #[cfg(unix)]
    stream: Option<std::os::unix::net::UnixStream>,
    #[cfg(test)]
    sent: Option<Value>,
    #[cfg(test)]
    closed: bool,
}

impl Reply {
    /// Hands the hook its output. False when the hook is gone.
    pub fn send(&self, output: &Value) -> bool {
        let Ok(mut line) = self.0.lock() else {
            return false;
        };
        #[cfg(test)]
        {
            line.sent = Some(output.clone());
        }
        #[cfg(unix)]
        if let Some(mut stream) = line.stream.take() {
            let sent = stream.write_all(output.to_string().as_bytes()).is_ok();
            let _ = stream.shutdown(std::net::Shutdown::Write);
            return sent;
        }
        let _ = (&mut line, output);
        false
    }

    /// Lets the hook go without an answer.
    pub fn close(&self) {
        if let Ok(mut line) = self.0.lock() {
            #[cfg(test)]
            {
                line.closed = true;
            }
            #[cfg(unix)]
            if let Some(stream) = line.stream.take() {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
            let _ = &mut line;
        }
    }

    #[cfg(test)]
    pub fn sent(&self) -> Option<Value> {
        self.0.lock().ok()?.sent.clone()
    }

    #[cfg(test)]
    pub fn closed(&self) -> bool {
        self.0.lock().is_ok_and(|l| l.closed)
    }
}

/// Everything a hook tells the app.
#[derive(Clone, Debug)]
pub struct Message {
    pub event: Event,
    pub origin: Origin,
    /// Claude Code's own process, 0 when unknown.
    pub pid: i32,
    pub cwd: String,
    /// Run by a script (`claude -p`, the SDK): nobody is there to answer.
    pub headless: bool,
    /// What Claude said last, or what you asked.
    pub text: String,
    pub tool: String,
    pub input: Value,
    /// The subagent it comes from, if any.
    pub agent: String,
    /// Set on a request that waits for an answer.
    pub reply: Option<Reply>,
}

impl Message {
    pub fn new(event: Event) -> Message {
        Message {
            event,
            origin: Origin::default(),
            pid: 0,
            cwd: String::new(),
            headless: false,
            text: String::new(),
            tool: String::new(),
            input: Value::Null,
            agent: String::new(),
            reply: None,
        }
    }

    /// What the hook knows from Claude's payload.
    fn from_payload(event: Event, payload: &Value) -> Message {
        let field = |name: &str| payload[name].as_str().unwrap_or_default().to_string();
        let tool = field("tool_name");
        let whole = matches!(tool.as_str(), "AskUserQuestion" | "ExitPlanMode");
        // Claude Code also sends as a prompt its own notices of background tasks.
        let prompt = field("prompt");
        let notice = prompt.trim_start().starts_with("<task-notification>");
        let prompt = if notice { Default::default() } else { prompt };
        let text = [field("last_assistant_message"), prompt].concat();
        Message {
            origin: Origin {
                session: field("session_id"),
                ..Origin::default()
            },
            cwd: field("cwd"),
            text: text.chars().take(2000).collect(),
            input: if whole {
                // Sent back with the answer, so it must stay as it is.
                payload["tool_input"].clone()
            } else {
                shortened(&payload["tool_input"])
            },
            tool,
            agent: field("agent_id"),
            ..Message::new(event)
        }
    }

    fn write(&self) -> String {
        json!({
            "event": self.event.word(),
            "session": self.origin.session,
            "pids": self.origin.pids,
            "paths": self.origin.paths,
            "terminal": self.origin.terminal,
            "pid": self.pid,
            "cwd": self.cwd,
            "headless": self.headless,
            "text": self.text,
            "tool": self.tool,
            "input": self.input,
            "agent": self.agent,
        })
        .to_string()
    }
}

/// A tool's input with its long texts cut (a whole file being written, for instance): the panel
/// shows only the start.
fn shortened(value: &Value) -> Value {
    const MAX: usize = 4000;
    match value {
        Value::String(s) if s.chars().count() > MAX => {
            s.chars().take(MAX).collect::<String>().into()
        }
        Value::Array(list) => list.iter().map(shortened).collect(),
        Value::Object(map) => map
            .iter()
            .map(|(k, v)| (k.clone(), shortened(v)))
            .collect::<serde_json::Map<_, _>>()
            .into(),
        other => other.clone(),
    }
}

/// A Claude session that finished or needs you, and since when.
#[derive(Clone, Debug)]
pub struct Waiting {
    pub event: Event,
    pub origin: Origin,
    pub at: std::time::Instant,
}

/// The parent chain of a process from one `ps` listing (pids and executable paths).
fn ancestors(pid: i32) -> (Vec<i32>, Vec<String>) {
    let Ok(out) = std::process::Command::new("/bin/ps")
        .args(["-A", "-o", "pid=,ppid=,comm="])
        .output()
    else {
        return (Vec::new(), Vec::new());
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let table: std::collections::HashMap<i32, (i32, String)> = text
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let pid = parts.next()?.parse().ok()?;
            let ppid = parts.next()?.parse().ok()?;
            let rest = parts.collect::<Vec<_>>().join(" ");
            Some((pid, (ppid, rest)))
        })
        .collect();
    chain(&table, pid)
}

/// Where a session runs, read from its process: its parents, and its Orca terminal if any.
pub fn origin_of(pid: i32) -> Origin {
    let (mut pids, paths) = ancestors(pid);
    pids.insert(0, pid);
    Origin {
        session: String::new(),
        pids,
        paths,
        terminal: orca_terminal(pid),
    }
}

/// The Orca terminal a process was started in, from its environment.
fn orca_terminal(pid: i32) -> Option<String> {
    let out = std::process::Command::new("/bin/ps")
        .args(["-E", "-ww", "-o", "command=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let handle = text.split_once("ORCA_TERMINAL_HANDLE=")?.1;
    handle.split_whitespace().next().map(str::to_string)
}

/// The process showing a background session (`claude attach <id>`), if one is open.
pub fn showing(arguments: &str) -> Option<i32> {
    let out = std::process::Command::new("/bin/ps")
        .args(["-A", "-o", "pid=,command="])
        .output()
        .ok()?;
    shown_by(&String::from_utf8_lossy(&out.stdout), arguments)
}

fn shown_by(processes: &str, arguments: &str) -> Option<i32> {
    processes.lines().find_map(|line| {
        let (pid, command) = line.trim().split_once(' ')?;
        let (program, rest) = command.trim().split_once(' ')?;
        // Orca adds its own options after them.
        let after = rest.trim().strip_prefix(arguments)?;
        let shows = program.rsplit('/').next() == Some("claude")
            && (after.is_empty() || after.starts_with(' '));
        if shows { pid.parse().ok() } else { None }
    })
}

/// The terminal device a process runs in (`/dev/ttys003`).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn tty(pid: i32) -> Option<String> {
    let out = std::process::Command::new("/bin/ps")
        .args(["-o", "tty=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
    name.starts_with("tty").then(|| format!("/dev/{name}"))
}

/// Whether a process is still running.
pub fn alive(pid: i32) -> bool {
    #[cfg(unix)]
    {
        unsafe extern "C" {
            fn kill(pid: i32, signal: i32) -> i32;
        }
        // SAFETY: signal 0 only checks that the process exists.
        pid > 0 && unsafe { kill(pid, 0) } == 0
    }
    #[cfg(not(unix))]
    {
        pid > 0
    }
}

fn chain(
    table: &std::collections::HashMap<i32, (i32, String)>,
    start: i32,
) -> (Vec<i32>, Vec<String>) {
    let (mut pids, mut paths) = (Vec::new(), Vec::new());
    let mut pid = table.get(&start).map_or(0, |e| e.0);
    while pid > 1 && pids.len() < 64 && !pids.contains(&pid) {
        let Some((ppid, path)) = table.get(&pid) else {
            break;
        };
        pids.push(pid);
        paths.push(path.clone());
        pid = *ppid;
    }
    (pids, paths)
}

/// Reads a message (JSON, or a bare word from older hooks).
fn read_message(text: &str) -> Option<Message> {
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        return Event::parse(text).map(Message::new);
    };
    let event = Event::parse(v["event"].as_str()?)?;
    let origin = Origin {
        session: v["session"].as_str().unwrap_or_default().to_string(),
        pids: v["pids"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|p| i32::try_from(p.as_i64()?).ok())
                    .collect()
            })
            .unwrap_or_default(),
        paths: v["paths"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|p| Some(p.as_str()?.to_string()))
                    .collect()
            })
            .unwrap_or_default(),
        terminal: v["terminal"].as_str().map(str::to_string),
    };
    let field = |name: &str| v[name].as_str().unwrap_or_default().to_string();
    Some(Message {
        event,
        origin,
        pid: v["pid"]
            .as_i64()
            .and_then(|p| i32::try_from(p).ok())
            .unwrap_or_default(),
        cwd: field("cwd"),
        headless: v["headless"].as_bool().unwrap_or(false),
        text: field("text"),
        tool: field("tool"),
        input: v["input"].clone(),
        agent: field("agent"),
        reply: None,
    })
}

fn socket_path() -> Option<PathBuf> {
    crate::controller::settings_dir().map(|d| d.join("claude.sock"))
}

/// Which event a hook call stands for. A `Notification` payload says why it fired: the reminder
/// after a minute idle (`idle_prompt`) comes after `Stop` already buzzed, so it stays quiet.
pub fn classify(hook: &str, payload: &str) -> Option<Event> {
    let event = Event::parse(hook)?;
    if event == Event::NeedsInput {
        let kind = serde_json::from_str::<Value>(payload)
            .ok()
            .and_then(|v| v["notification_type"].as_str().map(str::to_string));
        if kind.as_deref() == Some("idle_prompt") {
            return None;
        }
    }
    Some(event)
}

/// `padlab notify <event>`: the hook side. Reads Claude's payload (so the pipe is drained) and
/// passes the event to the app; a permission request then waits for the answer and prints it.
/// Never fails: a missing app is not an error for Claude.
pub fn notify(hook: &str) {
    let mut payload = String::new();
    if !std::io::stdin().is_terminal() {
        let _ = std::io::stdin().take(16 << 20).read_to_string(&mut payload);
    }
    let Some(event) = classify(hook, &payload) else {
        return;
    };
    let payload = serde_json::from_str(&payload).unwrap_or(Value::Null);
    let mut message = Message::from_payload(event, &payload);
    message.headless =
        std::env::var("CLAUDE_CODE_ENTRYPOINT").is_ok_and(|e| crate::sessions::is_headless(&e));
    if message.headless && event == Event::Permission {
        return; // a script must not wait for a person
    }
    message.pid = std::env::var("CLAUDE_PID")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or_default();
    #[cfg(unix)]
    if let Some(path) = socket_path()
        && let Ok(mut stream) = std::os::unix::net::UnixStream::connect(path)
    {
        (message.origin.pids, message.origin.paths) =
            ancestors(i32::try_from(std::process::id()).unwrap_or(0));
        message.origin.terminal = std::env::var("ORCA_TERMINAL_HANDLE")
            .ok()
            .filter(|h| !h.is_empty());
        let sent = stream
            .write_all((message.write() + "\n").as_bytes())
            .is_ok();
        if sent && event == Event::Permission {
            let mut answer = String::new();
            if stream.read_to_string(&mut answer).is_ok() && !answer.is_empty() {
                println!("{answer}");
            }
        }
    }
}

/// Listens for hook events and calls `on_message` for each one. For a request that waits,
/// `on_message` returns its id and `on_gone` is called with it when its hook ends, answered or not.
pub fn listen(
    on_message: impl Fn(Message) -> Option<u64> + Send + Sync + 'static,
    on_gone: impl Fn(u64) + Send + Sync + 'static,
) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let Some(path) = socket_path() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::remove_file(&path);
        let Ok(listener) = std::os::unix::net::UnixListener::bind(&path) else {
            return;
        };
        // Requests and answers go through it: only this user.
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        let handlers = std::sync::Arc::new((on_message, on_gone));
        std::thread::Builder::new()
            .name("claude-hooks".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let handlers = std::sync::Arc::clone(&handlers);
                    // A request keeps its connection open for as long as it waits.
                    std::thread::spawn(move || serve(stream, &handlers.0, &handlers.1));
                }
            })
            .ok();
    }
    #[cfg(not(unix))]
    {
        let _ = (on_message, on_gone);
    }
}

#[cfg(unix)]
fn serve(
    stream: std::os::unix::net::UnixStream,
    on_message: &impl Fn(Message) -> Option<u64>,
    on_gone: &impl Fn(u64),
) {
    use std::io::BufRead;
    let mut text = String::new();
    let mut reader = std::io::BufReader::new(&stream);
    if reader.by_ref().take(8 << 20).read_line(&mut text).is_err() {
        return;
    }
    let Some(mut message) = read_message(&text) else {
        return;
    };
    if message.event != Event::Permission {
        on_message(message);
        return;
    }
    let Ok(back) = stream.try_clone() else { return };
    let line = Line {
        stream: Some(back),
        #[cfg(test)]
        sent: None,
        #[cfg(test)]
        closed: false,
    };
    message.reply = Some(Reply(std::sync::Arc::new(std::sync::Mutex::new(line))));
    if let Some(id) = on_message(message) {
        // Nothing else comes; this returns when the hook ends.
        let _ = reader.read(&mut [0_u8; 1]);
        on_gone(id);
    }
}

/// Claude Code configuration folders in the home folder: `~/.claude` and any `~/.claude-*`
/// (a second account set with CLAUDE_CONFIG_DIR).
pub fn config_dirs() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&home)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            (name == ".claude" || name.starts_with(".claude-")) && e.path().is_dir()
        })
        .map(|e| e.path())
        .collect();
    dirs.sort();
    dirs
}

/// The command the hooks run, with this binary's own path.
fn command(event: &str) -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\" notify {event}", exe.display()))
}

fn is_ours(hook: &Value) -> bool {
    hook["hooks"].as_array().is_some_and(|list| {
        list.iter().any(|h| {
            h["command"]
                .as_str()
                .is_some_and(|c| c.contains("padlab") && c.contains(" notify "))
        })
    })
}

/// How long a request waits for the panel, in seconds.
const ANSWER_WITHIN: u32 = 12 * 3600;

/// The Claude Code hooks PadLab listens to, the word its command passes for each and its timeout.
const HOOKS: [(&str, &str, u32); 6] = [
    ("Stop", "stop", 5),
    ("Notification", "notification", 5),
    ("UserPromptSubmit", "prompt", 5),
    ("PermissionRequest", "permission", ANSWER_WITHIN),
    ("SubagentStart", "agent-start", 5),
    ("SubagentStop", "agent-stop", 5),
];

/// Whether a settings document already runs PadLab on every hook.
pub fn has_hooks(settings: &Value) -> bool {
    HOOKS.iter().all(|(event, ..)| {
        settings["hooks"][event]
            .as_array()
            .is_some_and(|list| list.iter().any(is_ours))
    })
}

/// Adds (or refreshes) PadLab's entries on its hooks, keeping everything else. `command` gives
/// the command for each hook word.
pub fn with_hooks(mut settings: Value, command: impl Fn(&str) -> String) -> Value {
    if !settings.is_object() {
        settings = json!({});
    }
    if !settings["hooks"].is_object() {
        settings["hooks"] = json!({});
    }
    for (event, word, timeout) in HOOKS {
        let cmd = command(word);
        let list = &mut settings["hooks"][event];
        if !list.is_array() {
            *list = json!([]);
        }
        if let Some(list) = list.as_array_mut() {
            list.retain(|h| !is_ours(h));
            list.push(
                json!({ "hooks": [{ "type": "command", "command": cmd, "timeout": timeout }] }),
            );
        }
    }
    settings
}

/// Removes PadLab's entries (and the events left empty).
pub fn without_hooks(mut settings: Value) -> Value {
    if let Some(hooks) = settings["hooks"].as_object_mut() {
        for (event, ..) in HOOKS {
            if let Some(list) = hooks.get_mut(event).and_then(Value::as_array_mut) {
                list.retain(|h| !is_ours(h));
                if list.is_empty() {
                    hooks.remove(event);
                }
            }
        }
    }
    settings
}

fn read_settings(dir: &Path) -> Result<Value, String> {
    let path = dir.join("settings.json");
    match std::fs::read_to_string(&path) {
        Ok(text) if text.trim().is_empty() => Ok(json!({})),
        Ok(text) => serde_json::from_str(&text).map_err(|e| {
            t!(
                "claude_hooks.invalid_json",
                path = path.display(),
                error = e
            )
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(t!(
            "claude_hooks.read_failed",
            path = path.display(),
            error = e
        )),
    }
}

fn write_settings(dir: &Path, settings: &Value) -> Result<(), String> {
    let path = dir.join("settings.json");
    // Keep the user's original once, before PadLab first touches it.
    let backup = dir.join("settings.json.padlab-backup");
    if path.exists() && !backup.exists() {
        let _ = std::fs::copy(&path, &backup);
    }
    let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    std::fs::write(&path, text + "\n").map_err(|e| {
        t!(
            "claude_hooks.write_failed",
            path = path.display(),
            error = e
        )
    })
}

/// How many Claude Code configurations run PadLab's hooks, out of how many there are.
pub fn status() -> (usize, usize) {
    let dirs = config_dirs();
    let ready = dirs
        .iter()
        .filter(|d| read_settings(d).is_ok_and(|s| has_hooks(&s)))
        .count();
    (ready, dirs.len())
}

/// Installs the hooks in every Claude Code configuration; returns how many were changed.
pub fn install() -> Result<usize, String> {
    if command("stop").is_none() {
        return Err(t!("claude_hooks.executable_not_found").into());
    }
    let mut changed = 0;
    for dir in config_dirs() {
        let settings = read_settings(&dir)?;
        let updated = with_hooks(settings.clone(), |word| command(word).unwrap_or_default());
        if updated != settings {
            write_settings(&dir, &updated)?;
            changed += 1;
        }
    }
    Ok(changed)
}

/// Removes the hooks from every Claude Code configuration.
pub fn uninstall() -> Result<usize, String> {
    let mut changed = 0;
    for dir in config_dirs() {
        let settings = read_settings(&dir)?;
        let updated = without_hooks(settings.clone());
        if updated != settings {
            write_settings(&dir, &updated)?;
            changed += 1;
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_of_a_background_task_is_not_your_words() {
        let read =
            |prompt: &str| Message::from_payload(Event::Resumed, &json!({ "prompt": prompt })).text;
        assert_eq!(read("Go ahead"), "Go ahead");
        assert_eq!(read("<task-notification>\n<task-id>x</task-id>"), "");
    }

    #[test]
    fn finds_the_terminal_that_shows_a_background_session() {
        let ps = "  10 zsh -c claude attach ab12\n  11 /opt/bin/claude attach ab12 --plugin-dir /x\n 12 claude";
        assert_eq!(shown_by(ps, "attach ab12"), Some(11));
        assert_eq!(shown_by(ps, "attach cd34"), None);
        assert_eq!(shown_by(ps, "attach ab1"), None);
    }

    #[test]
    fn hooks_are_added_once_and_keep_the_rest() {
        let original = json!({
            "theme": "dark",
            "hooks": { "Stop": [{ "hooks": [{ "type": "command", "command": "orca-hook" }] }] }
        });
        let cmd = |word: &str| format!("\"/x/padlab\" notify {word}");
        let once = with_hooks(original.clone(), cmd);
        let twice = with_hooks(once.clone(), cmd);
        assert_eq!(once, twice);
        assert!(has_hooks(&once));
        assert!(!has_hooks(&original));
        assert_eq!(once["theme"], "dark");
        assert_eq!(once["hooks"]["Stop"].as_array().map(Vec::len), Some(2));
        assert_eq!(without_hooks(once), original);
    }

    #[test]
    fn keys_keep_their_order() {
        let text = r#"{"zeta":1,"alpha":2}"#;
        let value: Value = serde_json::from_str(text).unwrap_or_default();
        let out = serde_json::to_string(&with_hooks(value, |w| format!("padlab notify {w}")))
            .unwrap_or_default();
        assert!(out.find("zeta") < out.find("alpha"));
    }

    #[test]
    fn the_idle_reminder_does_not_buzz() {
        assert_eq!(classify("stop", "{}"), Some(Event::Done));
        assert_eq!(
            classify(
                "notification",
                r#"{"notification_type":"permission_prompt"}"#
            ),
            Some(Event::NeedsInput)
        );
        assert_eq!(classify("notification", ""), Some(Event::NeedsInput));
        assert_eq!(
            classify("notification", r#"{"notification_type":"idle_prompt"}"#),
            None
        );
        assert_eq!(classify("other", ""), None);
        assert_eq!(classify("prompt", "{}"), Some(Event::Resumed));
    }

    #[test]
    fn messages_round_trip_and_old_words_still_work() {
        let origin = Origin {
            session: "s1".into(),
            pids: vec![30, 20, 10],
            paths: vec![
                "claude".into(),
                "/bin/zsh".into(),
                "/Applications/Orca.app/Contents/Frameworks/Orca Helper.app/Contents/MacOS/Orca Helper"
                    .into(),
            ],
            terminal: Some("term_1".into()),
        };
        let mut sent = Message::new(Event::Done);
        sent.origin = origin.clone();
        sent.pid = 30;
        let back = read_message(&sent.write()).unwrap_or(Message::new(Event::Resumed));
        assert_eq!(back.event, Event::Done);
        assert_eq!(back.origin, origin);
        assert_eq!(back.pid, 30);
        assert_eq!(
            read_message("input").map(|m| m.event),
            Some(Event::NeedsInput)
        );
        assert!(
            origin.in_app(99, "", "/Applications/Orca.app"),
            "a helper inside the bundle"
        );
        assert!(
            !origin.in_app(99, "", "/Applications/Or"),
            "not a mere prefix of the name"
        );
        assert!(origin.in_app(20, "", ""), "or a parent pid");
        let orca = Origin {
            terminal: Some("term_1".into()),
            ..Origin::default()
        };
        assert!(orca.in_app(99, crate::switcher::ORCA, "/A.app"));
        assert!(!orca.in_app(99, "com.apple.Terminal", "/B.app"));
    }

    #[test]
    fn long_inputs_are_cut_except_the_ones_sent_back() {
        let long = "x".repeat(9000);
        let write = json!({"tool_name": "Write", "tool_input": {"content": long}});
        let m = Message::from_payload(Event::Permission, &write);
        assert_eq!(m.input["content"].as_str().map(str::len), Some(4000));
        let plan = json!({"tool_name": "ExitPlanMode", "tool_input": {"plan": long}});
        let m = Message::from_payload(Event::Permission, &plan);
        assert_eq!(m.input["plan"].as_str().map(str::len), Some(9000));
    }

    #[cfg(unix)]
    #[test]
    fn a_request_waits_for_its_answer_and_says_when_it_is_gone() {
        use std::os::unix::net::UnixStream;
        use std::sync::mpsc::channel;
        let ask = |answer: bool| {
            let Ok((mut hook, app)) = UnixStream::pair() else {
                return (String::new(), None);
            };
            let (replies, reply) = channel();
            let (gone, ended) = channel();
            std::thread::spawn(move || {
                serve(
                    app,
                    &move |m: Message| {
                        let _ = replies.send(m.reply);
                        Some(7)
                    },
                    &move |id| {
                        let _ = gone.send(id);
                    },
                );
            });
            let text = Message::new(Event::Permission).write() + "\n";
            let _ = hook.write_all(text.as_bytes());
            let wait = std::time::Duration::from_secs(5);
            let reply = reply.recv_timeout(wait).ok().flatten().unwrap_or_default();
            assert!(ended.try_recv().is_err(), "still waiting");
            if answer {
                assert!(reply.send(&json!({"ok": 1})));
            } else {
                reply.close();
            }
            let mut out = String::new();
            let _ = hook.read_to_string(&mut out);
            drop(hook);
            (out, ended.recv_timeout(wait).ok())
        };
        assert_eq!(ask(true), (r#"{"ok":1}"#.to_string(), Some(7)));
        assert_eq!(ask(false), (String::new(), Some(7)));
    }

    #[test]
    fn walks_the_parent_chain() {
        let table = [
            (5, (4, "hook")),
            (4, (3, "sh")),
            (3, (1, "app")),
            (1, (0, "launchd")),
        ]
        .into_iter()
        .map(|(pid, (ppid, path))| (pid, (ppid, path.to_string())))
        .collect();
        assert_eq!(
            chain(&table, 5),
            (vec![4, 3], vec!["sh".to_string(), "app".to_string()])
        );
    }
}
