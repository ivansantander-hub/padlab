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
}

impl Event {
    fn parse(word: &str) -> Option<Event> {
        match word.trim() {
            "done" | "stop" => Some(Event::Done),
            "input" | "notification" => Some(Event::NeedsInput),
            "resumed" | "prompt" => Some(Event::Resumed),
            _ => None,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Event::Done => "done",
            Event::NeedsInput => "input",
            Event::Resumed => "resumed",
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
    /// Whether this session runs inside the app at `bundle_path` (or with that pid).
    pub fn in_app(&self, pid: i32, bundle_path: &str) -> bool {
        if self.pids.contains(&pid) {
            return true;
        }
        if bundle_path.is_empty() {
            return false;
        }
        let prefix = format!("{}/", bundle_path.trim_end_matches('/'));
        self.paths.iter().any(|p| p.starts_with(&prefix))
    }
}

/// A Claude session that finished or needs you, and since when.
#[derive(Clone, Debug)]
pub struct Waiting {
    pub event: Event,
    pub origin: Origin,
    pub at: std::time::Instant,
}

/// The parent chain of this process from one `ps` listing (pids and executable paths).
fn ancestors() -> (Vec<i32>, Vec<String>) {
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
    chain(&table, i32::try_from(std::process::id()).unwrap_or(0))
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

/// The message the hook sends: one JSON object.
fn message(event: Event, origin: &Origin) -> String {
    json!({
        "event": event.word(),
        "session": origin.session,
        "pids": origin.pids,
        "paths": origin.paths,
        "terminal": origin.terminal,
    })
    .to_string()
}

/// Reads a message (JSON, or a bare word from older hooks).
fn read_message(text: &str) -> Option<(Event, Origin)> {
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        return Event::parse(text).map(|e| (e, Origin::default()));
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
    Some((event, origin))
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
/// passes the event to the app. Never fails: a missing app is not an error for Claude.
pub fn notify(hook: &str) {
    let mut payload = String::new();
    if !std::io::stdin().is_terminal() {
        let _ = std::io::stdin().take(1 << 20).read_to_string(&mut payload);
    }
    let Some(event) = classify(hook, &payload) else {
        return;
    };
    #[cfg(unix)]
    if let Some(path) = socket_path()
        && let Ok(mut stream) = std::os::unix::net::UnixStream::connect(path)
    {
        let (pids, paths) = ancestors();
        let origin = Origin {
            session: serde_json::from_str::<Value>(&payload)
                .ok()
                .and_then(|v| v["session_id"].as_str().map(str::to_string))
                .unwrap_or_default(),
            pids,
            paths,
            terminal: std::env::var("ORCA_TERMINAL_HANDLE")
                .ok()
                .filter(|h| !h.is_empty()),
        };
        let _ = stream.write_all(message(event, &origin).as_bytes());
    }
}

/// Listens for hook events on its own thread and calls `on_event` for each one.
pub fn listen(on_event: impl Fn(Event, Origin) + Send + 'static) {
    #[cfg(unix)]
    {
        let Some(path) = socket_path() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::remove_file(&path);
        let Ok(listener) = std::os::unix::net::UnixListener::bind(&path) else {
            return;
        };
        std::thread::Builder::new()
            .name("claude-hooks".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let mut text = String::new();
                    let _ = stream.take(1 << 16).read_to_string(&mut text);
                    if let Some((event, origin)) = read_message(&text) {
                        on_event(event, origin);
                    }
                }
            })
            .ok();
    }
    #[cfg(not(unix))]
    {
        let _ = on_event;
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

/// The Claude Code hooks PadLab listens to, and the word its command passes for each.
const HOOKS: [(&str, &str); 3] = [
    ("Stop", "stop"),
    ("Notification", "notification"),
    ("UserPromptSubmit", "prompt"),
];

/// Whether a settings document already runs PadLab on every hook.
pub fn has_hooks(settings: &Value) -> bool {
    HOOKS.iter().all(|(event, _)| {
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
    for (event, word) in HOOKS {
        let cmd = command(word);
        let list = &mut settings["hooks"][event];
        if !list.is_array() {
            *list = json!([]);
        }
        if let Some(list) = list.as_array_mut() {
            list.retain(|h| !is_ours(h));
            list.push(json!({ "hooks": [{ "type": "command", "command": cmd, "timeout": 5 }] }));
        }
    }
    settings
}

/// Removes PadLab's entries (and the events left empty).
pub fn without_hooks(mut settings: Value) -> Value {
    if let Some(hooks) = settings["hooks"].as_object_mut() {
        for (event, _) in HOOKS {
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
        let (event, back) = read_message(&message(Event::Done, &origin))
            .unwrap_or((Event::Resumed, Origin::default()));
        assert_eq!(event, Event::Done);
        assert_eq!(back, origin);
        assert_eq!(
            read_message("input"),
            Some((Event::NeedsInput, Origin::default()))
        );
        assert!(
            origin.in_app(99, "/Applications/Orca.app"),
            "a helper inside the bundle"
        );
        assert!(
            !origin.in_app(99, "/Applications/Or"),
            "not a mere prefix of the name"
        );
        assert!(origin.in_app(20, ""), "or a parent pid");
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
