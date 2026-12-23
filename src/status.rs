//! How a conversation is set: how much it may do alone, its model and effort, how full its context
//! is, its branch and its pull requests. Claude Code keeps all of it in its own files, which are
//! not documented: what is missing is not shown.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// What Claude may do without asking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Manual,
    Edits,
    Plan,
    Auto,
    /// Only seen, never offered: it is chosen when a session starts.
    Bypass,
}

impl Mode {
    /// The ones to choose from, in the order Shift+Tab goes through them.
    pub const ALL: [Mode; 4] = [Mode::Manual, Mode::Edits, Mode::Plan, Mode::Auto];

    fn from_id(id: &str) -> Option<Mode> {
        Some(match id {
            "default" | "manual" => Mode::Manual,
            "acceptEdits" => Mode::Edits,
            "plan" => Mode::Plan,
            "auto" => Mode::Auto,
            "bypassPermissions" => Mode::Bypass,
            _ => return None,
        })
    }

    /// Reads it under the prompt: «⏵⏵ accept edits on (shift+tab to cycle)».
    #[cfg(any(unix, test))]
    pub fn read(line: &str) -> Option<Mode> {
        let line = line.trim();
        let rest = line
            .strip_prefix("⏵⏵ ")
            .or_else(|| line.strip_prefix("⏸ "))?;
        let known = [
            ("manual mode on", Mode::Manual),
            ("accept edits on", Mode::Edits),
            ("plan mode on", Mode::Plan),
            ("auto mode on", Mode::Auto),
            ("bypass permissions on", Mode::Bypass),
        ];
        known
            .iter()
            .find(|(t, _)| rest.starts_with(t))
            .map(|(_, m)| *m)
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Manual => t!("status.manual"),
            Mode::Edits => t!("status.edits"),
            Mode::Plan => t!("status.plan"),
            Mode::Auto => t!("status.auto"),
            Mode::Bypass => t!("status.bypass"),
        }
    }

    pub fn note(self) -> &'static str {
        match self {
            Mode::Manual => t!("status.manual_note"),
            Mode::Edits => t!("status.edits_note"),
            Mode::Plan => t!("status.plan_note"),
            Mode::Auto => t!("status.auto_note"),
            Mode::Bypass => "",
        }
    }
}

/// The levels `/effort` takes.
pub const EFFORTS: [&str; 6] = ["low", "medium", "high", "xhigh", "max", "auto"];

pub fn effort_name(level: &str) -> &str {
    match level {
        "low" => t!("status.low"),
        "medium" => t!("status.medium"),
        "high" => t!("status.high"),
        "xhigh" => t!("status.xhigh"),
        "max" => t!("status.max"),
        "auto" => t!("status.auto_effort"),
        other => other,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub mode: Option<Mode>,
    /// Its id, as `claude-opus-5-6`.
    pub model: String,
    pub effort: String,
    /// Tokens in the context, and how many fit before Claude Code sums up.
    pub used: u64,
    pub room: u64,
    pub branch: String,
}

impl Status {
    /// From the entries of a conversation. `settings` are its account's.
    pub fn of(entries: &[Value], settings: &Value) -> Status {
        let own = |e: &&Value| e["isSidechain"].as_bool() != Some(true);
        let last =
            |ready: &dyn Fn(&Value) -> bool| entries.iter().rev().filter(own).find(|e| ready(e));
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let mode = last(&|e| e["type"] == "permission-mode");
        let said = last(&|e| {
            // Claude Code's own notices name no model.
            e["message"]["usage"].is_object() && e["message"]["model"] != "<synthetic>"
        });
        let mut status = Status {
            mode: mode.and_then(|e| Mode::from_id(e["permissionMode"].as_str()?)),
            branch: last(&|e| e["gitBranch"].is_string())
                .map(|e| text(&e["gitBranch"]))
                .filter(|b| b != "HEAD")
                .unwrap_or_default(),
            ..Status::default()
        };
        if let Some(said) = said {
            let usage = &said["message"]["usage"];
            let tokens = |field: &str| usage[field].as_u64().unwrap_or_default();
            status.model = text(&said["message"]["model"]);
            status.effort = text(&said["effort"]);
            status.used = tokens("input_tokens")
                + tokens("cache_creation_input_tokens")
                + tokens("cache_read_input_tokens")
                + tokens("output_tokens");
            status.room = room(&status.model, settings);
        }
        // Summed up after that: it starts again from the summary.
        let at =
            |e: Option<&Value>| e.and_then(|e| entries.iter().position(|o| std::ptr::eq(o, e)));
        let summed = last(&|e| e["subtype"] == "compact_boundary");
        if at(summed) > at(said)
            && let Some(left) = summed.and_then(|e| e["compactMetadata"]["postTokens"].as_u64())
        {
            status.used = left;
        }
        status
    }

    /// `claude-opus-5-6` → «Opus 5.6».
    pub fn model_name(&self) -> String {
        let parts = self.model.trim_start_matches("claude-").split('-');
        // Some end with their date.
        let parts: Vec<&str> = parts.filter(|p| p.len() < 6 || !is_number(p)).collect();
        let word = |p: &&&str| !is_number(p);
        let name = parts.iter().filter(word).map(|p| capital(p));
        let number: Vec<&str> = parts.iter().filter(|p| is_number(p)).copied().collect();
        let mut all: Vec<String> = name.collect();
        if !number.is_empty() {
            all.push(number.join("."));
        }
        all.join(" ")
    }

    /// How full the context is, from 0 to 100.
    pub fn percent(&self) -> Option<u64> {
        (self.room > 0 && self.used > 0).then(|| (self.used * 100 / self.room).min(100))
    }

    pub fn sample() -> Status {
        Status {
            mode: Some(Mode::Edits),
            model: "claude-opus-5-6".into(),
            effort: "high".into(),
            used: 248_000,
            room: 400_000,
            branch: "cart-total".into(),
        }
    }
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_digit())
}

fn capital(word: &str) -> String {
    let mut letters = word.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters.clone()).collect()
}

/// How many tokens fit before Claude Code sums the conversation up: what the settings say, or its
/// own figure for the model.
fn room(model: &str, settings: &Value) -> u64 {
    let numbers: Vec<u32> = model.split('-').filter_map(|p| p.parse().ok()).collect();
    let version = (
        numbers.first().copied().unwrap_or(0),
        numbers.get(1).copied().filter(|n| *n < 100).unwrap_or(0),
    );
    let small = (model.contains("opus") && version < (4, 7))
        || (model.contains("sonnet") && version < (5, 0))
        || (model.contains("haiku") && version < (5, 5));
    let window = if small { 200_000 } else { 1_000_000 };
    let chosen = settings["modelSettings"][model]["autoCompactWindow"].as_u64();
    let chosen = chosen.or(settings["autoCompactWindow"].as_u64());
    if settings["autoCompactEnabled"].as_bool() == Some(false) {
        return window;
    }
    // On the largest windows it sums up near 400 thousand by itself.
    chosen.unwrap_or(400_000).min(window)
}

/// A pull request (or a merge request) a conversation opened or worked on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pull {
    pub url: String,
    pub number: String,
    pub state: Option<Checks>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checks {
    Running,
    Passed,
    Failed,
    Merged,
    Closed,
}

impl Checks {
    pub fn name(self) -> &'static str {
        match self {
            Checks::Running => t!("status.checks_running"),
            Checks::Passed => t!("status.checks_passed"),
            Checks::Failed => t!("status.checks_failed"),
            Checks::Merged => t!("status.merged"),
            Checks::Closed => t!("status.closed"),
        }
    }

    /// From what `gh pr view` says.
    fn read(answer: &Value) -> Option<Checks> {
        match answer["state"].as_str()? {
            "MERGED" => return Some(Checks::Merged),
            "CLOSED" => return Some(Checks::Closed),
            _ => {}
        }
        let checks = answer["statusCheckRollup"].as_array()?;
        fn ended(check: &Value) -> &str {
            let word = check["conclusion"].as_str().or(check["state"].as_str());
            word.unwrap_or_default()
        }
        const GOOD: [&str; 3] = ["SUCCESS", "NEUTRAL", "SKIPPED"];
        const WAITS: [&str; 3] = ["", "PENDING", "EXPECTED"];
        let mut all = checks.iter().map(ended);
        if checks.is_empty() {
            None
        } else if all
            .clone()
            .any(|c| !GOOD.contains(&c) && !WAITS.contains(&c))
        {
            Some(Checks::Failed)
        } else if all.any(|c| WAITS.contains(&c)) {
            Some(Checks::Running)
        } else {
            Some(Checks::Passed)
        }
    }
}

impl Pull {
    fn new(url: &str) -> Option<Pull> {
        // It is opened in the browser and goes in a command.
        let safe = |c: char| c.is_ascii_alphanumeric() || "-_./:%~+".contains(c);
        let web = url.starts_with("https://") && url.chars().all(safe);
        let number = url.trim_end_matches('/').rsplit('/').next()?;
        let merge = url.contains("/merge_requests/");
        (web && is_number(number)).then(|| Pull {
            url: url.into(),
            // As each site writes them.
            number: format!("{}{number}", if merge { '!' } else { '#' }),
            state: None,
        })
    }

    /// Asks GitHub how its checks went, with its own program and account.
    pub fn look(&self) -> Option<Checks> {
        if !self.url.starts_with("https://github.com/") {
            return None;
        }
        let url = crate::agents::quote(&self.url);
        let ask = format!("gh pr view {url} --json state,statusCheckRollup");
        let out = crate::agents::shell(&ask).output().ok()?;
        Checks::read(&serde_json::from_slice(&out.stdout).ok()?)
    }
}

/// The pull requests of a background session, the last one first.
pub fn pulls(config: &Path, job: &str) -> Vec<Pull> {
    let state = std::fs::read(config.join("jobs").join(job).join("state.json"));
    let state: Value = serde_json::from_slice(&state.unwrap_or_default()).unwrap_or_default();
    pulls_in(&state)
}

fn pulls_in(state: &Value) -> Vec<Pull> {
    let children = state["children"].as_array().into_iter().flatten();
    let of = children.filter(|c| c["kind"] == "pr");
    let mut list: Vec<Pull> = of.filter_map(|c| Pull::new(c["href"].as_str()?)).collect();
    list.reverse();
    list
}

/// The background sessions pinned in an account's list: Claude Code keeps them running.
pub fn pinned(config: &Path) -> Vec<String> {
    let text = std::fs::read(pins_file(config)).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_default()
}

fn pins_file(config: &Path) -> PathBuf {
    config.join("jobs").join("pins.json")
}

/// Pins a session, or lets it go, in Claude Code's own list.
pub fn pin(config: &Path, job: &str, on: bool) -> std::io::Result<()> {
    let file = pins_file(config);
    // One that cannot be read is not written over.
    let mut list: Vec<String> = match std::fs::read(&file) {
        Ok(text) => serde_json::from_slice(&text)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    list.retain(|id| id != job);
    if on {
        list.push(job.into());
    }
    let new = file.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&new, serde_json::to_string_pretty(&list)?)?;
    std::fs::rename(&new, &file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_how_a_conversation_is_set() {
        let entries = [
            json!({"type": "permission-mode", "permissionMode": "plan"}),
            json!({"type": "assistant", "effort": "high", "gitBranch": "cart",
                "message": {"model": "claude-opus-5-6", "usage": {"input_tokens": 2,
                    "cache_creation_input_tokens": 98, "cache_read_input_tokens": 99_800,
                    "output_tokens": 100}}}),
            json!({"type": "assistant", "message": {"model": "<synthetic>", "usage": {}}}),
            json!({"type": "assistant", "isSidechain": true, "gitBranch": "other",
                "message": {"model": "claude-haiku-5-5", "usage": {"input_tokens": 9}}}),
        ];
        let status = Status::of(&entries, &json!({}));
        assert_eq!(
            (status.mode, &*status.model_name()),
            (Some(Mode::Plan), "Opus 5.6")
        );
        assert_eq!((&*status.effort, &*status.branch), ("high", "cart"));
        assert_eq!(status.percent(), Some(25));
        let own = json!({"modelSettings": {"claude-opus-5-6": {"autoCompactWindow": 200_000}}});
        assert_eq!(Status::of(&entries, &own).percent(), Some(50));
        let mut summed = entries.to_vec();
        summed.push(json!({"subtype": "compact_boundary",
            "compactMetadata": {"postTokens": 40_000}}));
        assert_eq!(Status::of(&summed, &json!({})).percent(), Some(10));
        assert_eq!(Status::of(&[], &json!({})), Status::default());
        assert_eq!(room("claude-sonnet-4-6", &json!({})), 200_000);
        assert_eq!(room("claude-haiku-4-5-20251001", &json!({})), 200_000);
        assert_eq!(
            room("claude-fable-5-2", &json!({"autoCompactEnabled": false})),
            1_000_000
        );
    }

    #[test]
    fn reads_the_mode_under_the_prompt() {
        let read = |line| Mode::read(line);
        assert_eq!(
            read("  ⏸ manual mode on · ← for agents"),
            Some(Mode::Manual)
        );
        assert_eq!(
            read("  ⏵⏵ accept edits on (shift+tab to cycle)"),
            Some(Mode::Edits)
        );
        assert_eq!(read("the plan mode on"), None);
    }

    #[test]
    fn knows_the_pull_requests_and_how_they_go() {
        let state = json!({"children": [
            {"kind": "pr", "href": "https://github.com/a/b/pull/7"},
            {"kind": "frame", "href": "https://example.com/1"},
            {"kind": "pr", "href": "https://gitlab.com/a/b/-/merge_requests/12"},
            {"kind": "pr", "href": "https://github.com/a/b/pull/7';rm"},
        ]});
        let numbers: Vec<String> = pulls_in(&state).into_iter().map(|p| p.number).collect();
        assert_eq!(numbers, ["!12", "#7"]);
        let with =
            |checks: Value| Checks::read(&json!({"state": "OPEN", "statusCheckRollup": checks}));
        let (good, bad) = (
            json!({"conclusion": "SUCCESS"}),
            json!({"conclusion": "FAILURE"}),
        );
        let waits = json!({"conclusion": "", "status": "IN_PROGRESS"});
        assert_eq!(with(json!([])), None);
        assert_eq!(with(json!([good, waits])), Some(Checks::Running));
        assert_eq!(with(json!([good, waits, bad])), Some(Checks::Failed));
        assert_eq!(
            with(json!([good, {"state": "SUCCESS"}])),
            Some(Checks::Passed)
        );
        assert_eq!(
            Checks::read(&json!({"state": "MERGED"})),
            Some(Checks::Merged)
        );
    }

    #[test]
    fn pins_without_losing_the_others() {
        let root = std::env::temp_dir().join(format!("padlab-pins-{}", std::process::id()));
        std::fs::create_dir_all(root.join("jobs")).unwrap_or_default();
        let first = pin(&root, "aa", true).and_then(|()| pin(&root, "bb", true));
        let both = pinned(&root);
        let last = pin(&root, "aa", false);
        let left = pinned(&root);
        let _ = std::fs::write(pins_file(&root), "{odd");
        let odd = pin(&root, "cc", true);
        let kept = std::fs::read_to_string(pins_file(&root));
        std::fs::remove_dir_all(&root).unwrap_or_default();
        assert!(first.is_ok() && last.is_ok() && odd.is_err());
        assert_eq!(
            (both, left),
            (vec!["aa".into(), "bb".into()], vec!["bb".to_string()])
        );
        assert_eq!(kept.ok().as_deref(), Some("{odd"));
    }
}
