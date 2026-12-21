//! Vibration when Claude Code finishes or needs an answer.
//!
//! Claude Code runs a command on its `Stop` and `Notification` hooks; PadLab installs
//! `padlab notify <event>` there. That command hands the event to the running PadLab through a
//! Unix socket next to its settings, and the app plays a pattern on the pad. When PadLab is not
//! running the command just exits, so Claude Code never waits on it.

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
}

impl Event {
    fn parse(word: &str) -> Option<Event> {
        match word.trim() {
            "done" | "stop" => Some(Event::Done),
            "input" | "notification" => Some(Event::NeedsInput),
            _ => None,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Event::Done => "done",
            Event::NeedsInput => "input",
        }
    }
}

fn socket_path() -> Option<PathBuf> {
    crate::mando::settings_dir().map(|d| d.join("claude.sock"))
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
        let _ = stream.write_all(event.word().as_bytes());
    }
}

/// Listens for hook events on its own thread and calls `on_event` for each one.
pub fn listen(on_event: impl Fn(Event) + Send + 'static) {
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
                    let mut word = String::new();
                    let _ = stream.take(64).read_to_string(&mut word);
                    if let Some(event) = Event::parse(&word) {
                        on_event(event);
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

/// Whether a settings document already runs PadLab on both hooks.
pub fn has_hooks(settings: &Value) -> bool {
    ["Stop", "Notification"].iter().all(|event| {
        settings["hooks"][event]
            .as_array()
            .is_some_and(|list| list.iter().any(is_ours))
    })
}

/// Adds (or refreshes) PadLab's entries on `Stop` and `Notification`, keeping everything else.
pub fn with_hooks(mut settings: Value, stop: &str, notification: &str) -> Value {
    if !settings.is_object() {
        settings = json!({});
    }
    if !settings["hooks"].is_object() {
        settings["hooks"] = json!({});
    }
    for (event, cmd) in [("Stop", stop), ("Notification", notification)] {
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
        for event in ["Stop", "Notification"] {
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
        Ok(text) => serde_json::from_str(&text)
            .map_err(|e| format!("{} no es JSON válido: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(format!("No se pudo leer {}: {e}", path.display())),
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
    std::fs::write(&path, text + "\n")
        .map_err(|e| format!("No se pudo guardar {}: {e}", path.display()))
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
    let (Some(stop), Some(notification)) = (command("stop"), command("notification")) else {
        return Err("No se encontró la ruta de PadLab.".into());
    };
    let mut changed = 0;
    for dir in config_dirs() {
        let settings = read_settings(&dir)?;
        let updated = with_hooks(settings.clone(), &stop, &notification);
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
        let once = with_hooks(
            original.clone(),
            "\"/x/padlab\" notify stop",
            "\"/x/padlab\" notify notification",
        );
        let twice = with_hooks(
            once.clone(),
            "\"/x/padlab\" notify stop",
            "\"/x/padlab\" notify notification",
        );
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
        let out = serde_json::to_string(&with_hooks(
            value,
            "padlab notify stop",
            "padlab notify notification",
        ))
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
    }
}
