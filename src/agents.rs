//! Claude Code from the outside: the accounts on this computer (one configuration folder each),
//! and starting, closing and interrupting agents with its own command line.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// One Claude Code configuration: its own login, settings and conversations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub config: PathBuf,
    pub name: String,
}

/// The accounts that have conversations, the default one first. `names` are the ones you chose,
/// by the folder's name.
pub fn accounts(names: &std::collections::BTreeMap<String, String>) -> Vec<Account> {
    crate::claude_hooks::config_dirs()
        .into_iter()
        .filter(|dir| dir.join("projects").is_dir())
        .map(|config| {
            let folder = file_name(&config);
            let name = names.get(&folder).cloned();
            Account {
                name: name.unwrap_or_else(|| default_name(&folder)),
                config,
            }
        })
        .collect()
}

/// `.claude-side-project` → "Side project".
fn default_name(folder: &str) -> String {
    let suffix = folder.trim_start_matches(".claude").trim_matches('-');
    let mut letters = suffix.chars();
    letters.next().map_or_else(
        || t!("agents.main_account").to_string(),
        |first| {
            let name = first.to_uppercase().collect::<String>() + letters.as_str();
            name.replace('-', " ")
        },
    )
}

pub fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// Text as one word for the shell.
pub fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// The shell command that runs `claude` with an account.
pub fn command(config: &Path, arguments: &str) -> String {
    if config.ends_with(".claude") {
        return format!("env -u CLAUDE_CONFIG_DIR claude {arguments}");
    }
    let config = quote(&config.to_string_lossy());
    format!("CLAUDE_CONFIG_DIR={config} claude {arguments}")
}

/// The shell command of an empty prompt in a folder, to write there by voice.
pub fn prompt_in(config: &Path, folder: &Path) -> String {
    let folder = quote(&folder.to_string_lossy());
    format!("cd {folder} && {}", command(config, ""))
}

/// A shell where `claude` is found: an app opened from the Dock does not have your PATH. What a
/// Claude session tells its own commands is left out, so the new one starts clean.
pub fn shell(command: &str) -> Command {
    let path = "PATH=\"$PATH:/opt/homebrew/bin:/usr/local/bin:$HOME/.local/bin\"";
    let mut shell = Command::new("/bin/sh");
    shell.args(["-c", &format!("export {path}; {command}")]);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("CLAUDE") {
            shell.env_remove(name);
        }
    }
    shell
}

/// The background sessions copied from this one (`/fork`), by their short id.
pub fn forks(config: &Path, session: &str) -> Vec<String> {
    let jobs = std::fs::read_dir(config.join("jobs"));
    let copied = |folder: PathBuf| {
        let state = std::fs::read(folder.join("state.json")).ok()?;
        let state: serde_json::Value = serde_json::from_slice(&state).ok()?;
        (state["forkParentSessionId"] == session).then(|| file_name(&folder))
    };
    let jobs = jobs.into_iter().flatten().flatten();
    jobs.filter_map(|j| copied(j.path())).collect()
}

/// What a new agent needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    pub config: PathBuf,
    pub folder: PathBuf,
    /// The conversation it goes on with; none for a new one.
    pub resume: Option<String>,
}

impl Start {
    fn command(&self, prompt: &str, fork: bool) -> String {
        let resume = self.resume.as_ref();
        let resume = resume.map_or_else(String::new, |id| {
            // One that another account started goes on as a new one.
            let fork = if fork { "--fork-session " } else { "" };
            format!("--resume {} {fork}", quote(id))
        });
        // One that starts with a dash would be read as an option.
        let prompt = quote(&format!(
            "{}{prompt}",
            if prompt.starts_with('-') { " " } else { "" }
        ));
        let claude = command(&self.config, &format!("--bg {resume}{prompt}"));
        format!("cd {} && {claude}", quote(&self.folder.to_string_lossy()))
    }

    /// Starts it in the background and returns its short id.
    pub fn run(&self, prompt: &str, fork: bool) -> Result<String, String> {
        let out = shell(&self.command(prompt, fork)).output();
        let out = out.map_err(|e| t!("agents.not_started", error = e))?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        started(&text).ok_or_else(|| {
            let error = String::from_utf8_lossy(&out.stderr).into_owned() + &text;
            if error.contains("not trusted") {
                return t!("agents.not_trusted").into();
            }
            let error = error.lines().find(|l| !l.trim().is_empty());
            t!("agents.not_started", error = error.unwrap_or("?").trim())
        })
    }
}

/// Whether a session waits on a question from before it starts, which nobody sees in the
/// background. The program that runs those sessions may have been started by another app, with its
/// own list of trusted folders: it asks even when this account already answered.
pub fn asks_first(job: &crate::sessions::Job) -> bool {
    let file = job.config.join("jobs").join(&job.id).join("state.json");
    std::fs::read_to_string(file).is_ok_and(|text| blocked(&text))
}

fn blocked(state: &str) -> bool {
    let state: serde_json::Value = serde_json::from_str(state).unwrap_or_default();
    let needs = state["needs"].as_str().is_some_and(|n| !n.is_empty());
    needs && state["tempo"] == "blocked"
}

/// The id in `backgrounded · 1a2b3c4d`.
fn started(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let id = line.trim().strip_prefix("backgrounded · ")?;
        let id = id.split_whitespace().next()?;
        id.chars()
            .all(|c| c.is_ascii_alphanumeric())
            .then(|| id.to_string())
    })
}

/// Closes a session; its conversation is kept. A background one is stopped through Claude Code,
/// which would start it again if only its process ended.
pub fn close(session: &crate::sessions::Session) -> Result<(), String> {
    let gone = |tries: u32| {
        (0..tries).any(|_| {
            std::thread::sleep(Duration::from_millis(250));
            let listed = crate::sessions::registry();
            !listed.iter().any(|l| l.id == session.id)
        })
    };
    // One that was just resting may come back once: the second time it stays closed.
    for _ in 0..2 {
        match &session.job {
            Some(job) => {
                let stop = command(&job.config, &format!("stop {}", job.id));
                let _ = shell(&stop).output();
            }
            None => terminate(session.pid),
        }
        if gone(10) {
            return Ok(());
        }
    }
    Err(t!("agents.not_closed", name = session.title()))
}

fn terminate(pid: i32) {
    #[cfg(unix)]
    if pid > 1 {
        // SAFETY: only sends a signal; Claude Code saves the conversation and leaves.
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
    #[cfg(not(unix))]
    let _ = pid;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_agent_starts_with_its_account_and_folder() {
        let mut start = Start {
            config: "/home/me/.claude".into(),
            folder: "/work/it's here".into(),
            resume: None,
        };
        assert_eq!(
            start.command("fix $(rm x) 'now'", false),
            r"cd '/work/it'\''s here' && env -u CLAUDE_CONFIG_DIR claude --bg 'fix $(rm x) '\''now'\'''"
        );
        start.config = "/home/me/.claude-work".into();
        start.resume = Some("ab-12".into());
        assert_eq!(
            start.command("--help", false),
            r"cd '/work/it'\''s here' && CLAUDE_CONFIG_DIR='/home/me/.claude-work' claude --bg --resume 'ab-12' ' --help'"
        );
    }

    #[test]
    fn reads_the_new_agents_id() {
        let output = "note: something\nbackgrounded · defa9761\n  claude agents   list";
        assert_eq!(started(output).as_deref(), Some("defa9761"));
        assert_eq!(started("Workspace not trusted."), None);
    }

    #[test]
    fn knows_when_one_asks_before_starting() {
        let asks = r#"{"state":"working","tempo":"blocked","needs":"open this session"}"#;
        assert!(blocked(asks));
        assert!(!blocked(r#"{"state":"working","tempo":"active"}"#));
        assert!(!blocked("{"));
    }

    #[test]
    fn names_accounts_after_their_folder() {
        assert_eq!(default_name(".claude-side-project"), "Side project");
        assert_eq!(default_name(".claude"), t!("agents.main_account"));
    }
}
