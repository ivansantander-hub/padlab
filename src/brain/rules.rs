//! What an agent may do without asking. It is decided here, from the tool it calls, and never from
//! what a page or a file says.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Agent, Saved};

/// What a skill may do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// It reads, and changes nothing.
    Look,
    /// It asks once per task.
    #[default]
    Ask,
    /// It asks only before what cannot be undone.
    Act,
}

impl Mode {
    pub const ALL: [Self; 3] = [Self::Look, Self::Ask, Self::Act];

    pub fn name(self) -> &'static str {
        match self {
            Self::Look => t!("brain.mode_look"),
            Self::Ask => t!("brain.mode_ask"),
            Self::Act => t!("brain.mode_act"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Yes,
    /// Why not, for Claude.
    No(&'static str),
    /// `family`: what a yes allows for the rest of the task; `None` when it is for this once.
    Ask {
        text: String,
        family: Option<String>,
    },
}

const BROWSER: &str = "mcp__claude-in-chrome__";

/// What a call needs.
#[derive(Debug, PartialEq, Eq)]
enum Need {
    /// It only reads.
    Nothing,
    /// It changes something of this kind.
    Use(String),
    /// It cannot be undone, or others will see it.
    Firm(String),
}

pub fn judge(
    saved: &Saved,
    agent: &Agent,
    granted: &[String],
    tool: &str,
    input: &Value,
) -> Verdict {
    if names_private(saved, input) {
        return Verdict::No("The person does not let anyone look at that. Go on without it.");
    }
    if matches!(tool, "Bash" | "Write" | "Edit") && asks_password(input) {
        return Verdict::No(
            "That asks the person for their password. Do not: end with NEEDS_PERSON, as you were told.",
        );
    }
    let need = need(tool, input);
    let family = match &need {
        Need::Nothing => return Verdict::Yes,
        Need::Use(family) | Need::Firm(family) => family.clone(),
    };
    let skill = skill_of(saved, &family);
    if skill.is_some_and(|s| !s.on) {
        return Verdict::No("The person turned that skill off. Go on without it.");
    }
    // One it was not given: it asks.
    let has = skill.filter(|s| agent.skills.contains(&s.id));
    let mode = has.map(|s| s.mode).unwrap_or_default();
    let firm = matches!(need, Need::Firm(_));
    match mode {
        Mode::Look => Verdict::No("The person only lets you read there. Go on without it."),
        Mode::Act if !firm => Verdict::Yes,
        Mode::Ask if !firm && granted.contains(&family) => Verdict::Yes,
        _ => Verdict::Ask {
            text: wish(tool, &family, input),
            family: (!firm).then_some(family),
        },
    }
}

fn skill_of<'a>(saved: &'a Saved, family: &str) -> Option<&'a super::Skill> {
    saved.skill(family).or_else(|| {
        let family = family.to_lowercase();
        let of = |s: &&super::Skill| !s.is_first() && family.contains(&s.id);
        saved.skills.iter().find(of)
    })
}

/// Whether a script or a command would ask for a password, or take one from where it is kept.
fn asks_password(input: &Value) -> bool {
    const ASKS: [&str; 7] = [
        "getpass",
        "read -s",
        "read -rs",
        "stty -echo",
        "hidden answer",
        "find-generic-password",
        "find-internet-password",
    ];
    ["command", "content", "new_string"].iter().any(|name| {
        let text = input[*name].as_str().unwrap_or_default();
        ASKS.iter().any(|a| text.contains(a))
    })
}

/// Whether an address or an app in a call is one nobody may look at.
fn names_private(saved: &Saved, input: &Value) -> bool {
    match input {
        Value::String(text) => saved.is_private(text),
        Value::Array(list) => list.iter().any(|v| names_private(saved, v)),
        Value::Object(map) => map.values().any(|v| names_private(saved, v)),
        _ => false,
    }
}

fn need(tool: &str, input: &Value) -> Need {
    if let Some(action) = tool.strip_prefix(BROWSER) {
        return in_browser(action, input);
    }
    if let Some(rest) = tool.strip_prefix("mcp__") {
        let (server, action) = rest.rsplit_once("__").unwrap_or((rest, rest));
        return in_service(server, action);
    }
    match tool {
        "Read" | "Glob" | "Grep" | "LS" | "WebSearch" | "WebFetch" | "ToolSearch" | "Skill"
        | "TodoWrite" | "Agent" | "Task" | "AskUserQuestion" => Need::Nothing,
        t if t.starts_with("Task") || t.starts_with("List") || t.starts_with("Read") => {
            Need::Nothing
        }
        "Write" | "Edit" | "NotebookEdit" => Need::Use("files".into()),
        "Bash" => {
            let command = input["command"].as_str().unwrap_or_default();
            if crate::sessions::is_risky(command) {
                Need::Firm("code".into())
            } else if only_lists(command) || only_reads_page(command) {
                Need::Nothing
            } else {
                Need::Use("code".into())
            }
        }
        other => Need::Use(other.to_string()),
    }
}

/// A single command that only tells what there is. Anything else the shell could do with it (a
/// second command, a file to write) makes it one that asks.
fn only_lists(command: &str) -> bool {
    let plain = |c: char| c.is_alphanumeric() || " /.,_-~".contains(c);
    let program = command.split_whitespace().next().unwrap_or_default();
    matches!(program, "ls" | "pwd" | "date" | "wc" | "du" | "stat") && command.chars().all(plain)
}

/// `curl` with an address and nothing else: a page of this Mac cannot be read in any other way.
fn only_reads_page(command: &str) -> bool {
    let mut words = command.split_whitespace();
    let fine = |w: &str| {
        let plain = |c: char| c.is_ascii_alphanumeric() || "/.:_-~%=".contains(c);
        let address = w.starts_with("http://") || w.starts_with("https://");
        matches!(
            w,
            "-s" | "-S" | "-L" | "-f" | "-sS" | "-sL" | "-fsSL" | "-sSL"
        ) || address && w.chars().all(plain)
    };
    words.next() == Some("curl") && words.clone().count() > 0 && words.all(fine)
}

fn in_browser(action: &str, input: &Value) -> Need {
    let browser = || "browser".to_string();
    match action {
        "computer" => match input["action"].as_str().unwrap_or_default() {
            "screenshot" | "scroll" | "scroll_to" | "wait" | "zoom" | "hover" => Need::Nothing,
            _ => Need::Use(browser()),
        },
        "browser_batch" => {
            let list = input["actions"].as_array().cloned().unwrap_or_default();
            let needs = list.iter().map(|a| {
                let name = a["name"].as_str().unwrap_or_default();
                in_browser(name.trim_start_matches(BROWSER), &a["input"])
            });
            needs.fold(Need::Nothing, |all, one| match (&all, &one) {
                (Need::Firm(_), _) | (_, Need::Nothing) => all,
                _ => one,
            })
        }
        "file_upload" | "upload_image" => Need::Firm(browser()),
        "form_input" | "javascript_tool" | "" => Need::Use(browser()),
        _ => Need::Nothing,
    }
}

/// A connection of your Claude: what a call does is only known by its name.
fn in_service(server: &str, action: &str) -> Need {
    const READS: [&str; 10] = [
        "get", "list", "search", "read", "find", "fetch", "describe", "query", "view", "status",
    ];
    const FIRM: [&str; 18] = [
        "send", "delete", "remove", "publish", "pay", "post", "trash", "cancel", "share",
        "forward", "reply", "deploy", "purchase", "transfer", "refund", "destroy", "merge", "drop",
    ];
    let words: Vec<String> = action
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| !w.is_empty())
        .collect();
    let has = |list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
    // «get_post_results» reads, whatever comes after.
    let first = words.first().map(String::as_str).unwrap_or_default();
    if READS.contains(&first) {
        Need::Nothing
    } else if has(&FIRM) {
        Need::Firm(server.into())
    } else if has(&READS) {
        Need::Nothing
    } else {
        Need::Use(server.into())
    }
}

/// What it wants to do, in the interface language.
fn wish(tool: &str, family: &str, input: &Value) -> String {
    const LONG: usize = 160;
    let text = |name: &str| super::cut(input[name].as_str().unwrap_or_default(), LONG);
    match family {
        "browser" => t!("brain.wants_browser").into(),
        "files" => {
            let path = std::path::PathBuf::from(text("file_path"));
            t!("brain.wants_file", file = crate::agents::file_name(&path))
        }
        "code" => t!("brain.wants_command", command = text("command")),
        _ => {
            let action = tool.rsplit("__").next().unwrap_or(tool).replace('_', " ");
            let service = family.replace("claude_ai_", "").replace('_', " ");
            t!("brain.wants_service", action = action, service = service)
        }
    }
}

/// Whether a text to remember carries a password or a key.
pub fn is_secret(text: &str) -> bool {
    let words = crate::arrange::words(text);
    let named = words.iter().any(|w| {
        crate::arrange::has(
            "contrasena contrasenas clave claves password passwords pin token tokens cvv secreto secret",
            w,
        )
    });
    // A long run with letters and digits, or a card number.
    let odd = |w: &str| {
        let digits = w.chars().filter(char::is_ascii_digit).count();
        digits >= 12 || (w.len() >= 20 && digits >= 3 && !w.contains('/') && !w.contains('.'))
    };
    let card: String = text.chars().filter(|c| !" -".contains(*c)).collect();
    let run = card
        .split(|c: char| !c.is_ascii_digit())
        .any(|digits| (13..=19).contains(&digits.len()));
    named || run || text.split_whitespace().any(odd)
}
