//! Claude Code's «/» commands: the list it gives of itself for a folder (its own, your skills and
//! plugins, and the models), ordered like the switcher's apps — the ones you use first, then all
//! from A to Z. Asking for it starts no conversation and spends nothing.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc::channel;
use std::time::Duration;

use serde_json::Value;

use crate::usage::Usage;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Command {
    /// Without its slash.
    pub name: String,
    /// What it does, in Claude Code's words; empty when it does not say.
    pub note: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Model {
    pub value: String,
    pub name: String,
    pub note: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Catalog {
    /// The ones you use, best first, and then the rest from A to Z.
    pub list: Vec<Command>,
    /// How many of them are the ones you use.
    pub used: usize,
    pub models: Vec<Model>,
}

/// How long Claude Code may take to answer.
const PATIENCE: Duration = Duration::from_secs(15);
/// The ones it would be a mistake to send: they end the session.
const ENDING: [&str; 2] = ["exit", "quit"];

/// The commands for a session of `config` in `folder`. How much each is used counts what you
/// typed with every account.
pub fn load(config: &Path, folder: &Path, configs: &[PathBuf]) -> Result<Catalog, String> {
    let answer = ask(config, folder).ok_or_else(|| t!("commands.not_loaded"))?;
    let mut uses: Vec<(u64, String)> = configs.iter().flat_map(|c| typed(c)).collect();
    uses.sort();
    Ok(arrange(&answer, &uses, crate::usage::now()))
}

fn ask(config: &Path, folder: &Path) -> Option<Value> {
    let claude = "-p --input-format stream-json --output-format stream-json --verbose";
    let folder = crate::agents::quote(&folder.to_string_lossy());
    let claude = crate::agents::command(config, claude);
    let mut child = crate::agents::shell(&format!("cd {folder} && {claude}"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut input = child.stdin.take()?;
    let output = child.stdout.take()?;
    let ask = r#"{"type":"control_request","request_id":"1","request":{"subtype":"initialize"}}"#;
    writeln!(input, "{ask}").ok()?;
    let (found, answer) = channel();
    std::thread::spawn(move || {
        let lines = BufReader::new(output).lines().map_while(Result::ok);
        let mut values = lines.filter_map(|l| serde_json::from_str::<Value>(&l).ok());
        if let Some(mut v) = values.find(|v| v["type"] == "control_response") {
            let _ = found.send(v["response"]["response"].take());
        }
    });
    let answer = answer.recv_timeout(PATIENCE).ok();
    // Nothing more to say: it leaves by itself.
    drop(input);
    std::thread::spawn(move || {
        for _ in 0..30 {
            std::thread::sleep(Duration::from_millis(100));
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
        }
        let _ = child.kill();
        let _ = child.wait();
    });
    answer
}

/// The commands typed with an account, from Claude Code's own history: when (seconds) and which.
fn typed(config: &Path) -> Vec<(u64, String)> {
    let text = std::fs::read(config.join("history.jsonl")).unwrap_or_default();
    String::from_utf8_lossy(&text)
        .lines()
        .filter(|l| l.contains(r#""display":"/"#))
        .filter_map(|l| {
            let v: Value = serde_json::from_str(l).ok()?;
            let name = v["display"].as_str()?.split_whitespace().next()?;
            let name = name.strip_prefix('/').filter(|n| is_name(n))?;
            Some((v["timestamp"].as_u64()? / 1000, name.to_string()))
        })
        .collect()
}

/// A command, not a path.
fn is_name(name: &str) -> bool {
    let valid = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':');
    name.starts_with(|c: char| c.is_ascii_lowercase()) && name.chars().all(valid)
}

fn arrange(answer: &Value, uses: &[(u64, String)], now: u64) -> Catalog {
    let field = |v: &Value, name: &str| v[name].as_str().unwrap_or_default().to_string();
    let items = |name: &str| answer[name].as_array().cloned().unwrap_or_default();
    let mut list: Vec<Command> = items("commands")
        .iter()
        .map(|c| Command {
            name: field(c, "name"),
            note: field(c, "description").replace('\n', " "),
        })
        .filter(|c| is_name(&c.name) && !ENDING.contains(&&*c.name))
        // Kept only to say where they went.
        .filter(|c| !c.note.starts_with("(removed)") && !c.note.starts_with("Renamed to"))
        .collect();
    let mut usage = Usage::default();
    for (at, name) in uses {
        usage.record(name, *at);
    }
    // The ones with their own menu are not in Claude Code's list; the ones you use are worth it.
    // Typed once may be a mistake.
    for (_, name) in uses {
        let known = list.iter().any(|c| c.name == *name) || ENDING.contains(&&**name);
        let times = uses.iter().filter(|(_, n)| n == name).count();
        if !known && times > 1 && usage.is_used(name, now) {
            list.push(Command {
                name: name.clone(),
                note: String::new(),
            });
        }
    }
    let (used, mut rest) = usage.split(list, |c| &c.name, now);
    rest.sort_by_key(|c| c.name.to_lowercase());
    let count = used.len();
    let models = items("models")
        .iter()
        .map(|m| Model {
            value: field(m, "value"),
            name: field(m, "displayName"),
            note: field(m, "description"),
        })
        .filter(|m| !m.value.is_empty())
        .collect();
    Catalog {
        list: used.into_iter().chain(rest).collect(),
        used: count,
        models,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn puts_the_ones_you_use_first() {
        let answer = json!({
            "commands": [
                {"name": "model", "description": "Set the model"},
                {"name": "compact", "description": "Free up\ncontext"},
                {"name": "clear", "description": "Start over"},
                {"name": "agents", "description": "(removed) Ask Claude"},
                {"name": "__internal", "description": "x"},
            ],
            "models": [{"value": "opus", "displayName": "Opus", "description": "For complex work"}],
        });
        let now = 100 * 24 * 3600;
        let uses = |list: &[(&str, u64)]| -> Vec<(u64, String)> {
            let one = |(n, ago): &(&str, u64)| (now - ago * 24 * 3600, (*n).to_string());
            list.iter().map(one).collect()
        };
        let typed = uses(&[
            ("clear", 60),
            ("clear", 60), // a lot, long ago
            ("compact", 2),
            ("mcp", 1),
            ("mcp", 1),
            ("typo", 0),
            ("exit", 0),
            ("exit", 0),
        ]);
        let catalog = arrange(&answer, &typed, now);
        let names: Vec<&str> = catalog.list.iter().map(|c| &*c.name).collect();
        assert_eq!(names, ["mcp", "compact", "clear", "model"]);
        assert_eq!(catalog.used, 2);
        assert_eq!(catalog.list[1].note, "Free up context");
        assert_eq!(catalog.models[0].value, "opus");
    }

    #[test]
    fn a_path_is_not_a_command() {
        assert!(is_name("engineering:code-review") && is_name("compact"));
        assert!(!is_name("Users/me/x") && !is_name("") && !is_name("__internal"));
    }
}
