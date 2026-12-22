//! The subagents of a conversation: what each one was asked, what it is doing and how it went.
//! Claude Code keeps them beside it (`<session>/subagents/agent-<id>.jsonl`, with a `.meta.json`).
//! The format is not documented: what is not understood is skipped.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Running,
    Done,
    /// It was stopped, or its session ended.
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agent {
    /// Its conversation.
    pub file: PathBuf,
    /// What it was asked, in a few words.
    pub name: String,
    /// `Explore`, `general-purpose`…
    pub kind: String,
    /// The call that started it.
    pub call: String,
    pub state: State,
    /// The step it is in, while it runs.
    pub step: Option<String>,
    /// How long it has worked.
    pub time: Duration,
    started: Option<SystemTime>,
}

/// One that says nothing for this long is not running: a command takes ten minutes at most.
const SILENT: Duration = Duration::from_secs(15 * 60);

/// Where the subagents of this conversation are kept: beside it, or with it if it is one.
fn folder(conversation: &Path) -> PathBuf {
    let own = |f: &&Path| f.file_name().is_some_and(|n| n == "subagents");
    match conversation.ancestors().find(own) {
        Some(folder) => folder.to_path_buf(),
        None => conversation.with_extension("").join("subagents"),
    }
}

/// Whether this conversation is that of a subagent.
pub fn is_one(conversation: &Path) -> bool {
    let name = conversation.file_name().unwrap_or_default();
    name.to_string_lossy().starts_with("agent-")
}

/// Their conversations, also those of its workflows.
fn files(conversation: &Path) -> Vec<PathBuf> {
    let inside = |folder: PathBuf| std::fs::read_dir(folder).into_iter().flatten().flatten();
    let folder = folder(conversation);
    let flows = inside(folder.join("workflows")).map(|f| f.path());
    std::iter::once(folder.clone())
        .chain(flows)
        .flat_map(inside)
        .map(|f| f.path())
        .filter(|f| is_one(f) && f.extension().is_some_and(|e| e == "jsonl"))
        .collect()
}

/// Changes when any of them says something more or ends.
pub fn trace(conversation: &Path) -> u64 {
    let size = |f: &Path| f.metadata().map_or(0, |m| m.len());
    let both = |f: PathBuf| size(&f) + size(&f.with_extension("meta.json"));
    files(conversation).into_iter().map(both).sum()
}

/// All of them, the first one started first.
pub fn list(conversation: &Path) -> Vec<Agent> {
    let mut list: Vec<Agent> = files(conversation).into_iter().filter_map(read).collect();
    list.sort_by_key(|a| a.started);
    list
}

fn read(file: PathBuf) -> Option<Agent> {
    let about = std::fs::read(file.with_extension("meta.json")).ok()?;
    let about: Value = serde_json::from_slice(&about).ok()?;
    let data = file.metadata().ok()?;
    let (started, last) = (data.created().ok(), data.modified().ok()?);
    let silent = last.elapsed().unwrap_or_default();
    let on = |field: &str| about[field].as_bool() == Some(true);
    let text = |field: &str| about[field].as_str().unwrap_or_default().to_string();
    let mut step = None;
    let state = if on("finished") {
        State::Done
    } else if on("stoppedByUser") || (silent > SILENT && !on("inWorkflowRun")) {
        State::Stopped
    } else if silent > SILENT {
        // Those of a workflow are not marked when they finish.
        State::Done
    } else {
        let (now, answered) = crate::history::progress(&file);
        step = now;
        // A moment later it may still go on.
        if answered && silent > Duration::from_secs(5) {
            State::Done
        } else {
            State::Running
        }
    };
    let until = if state == State::Running {
        SystemTime::now()
    } else {
        last
    };
    let time = started.and_then(|s| until.duration_since(s).ok());
    let name = crate::sessions::visible(&text("description"));
    Some(Agent {
        name: if name.is_empty() {
            text("agentType")
        } else {
            name.replace('\n', " ")
        },
        kind: crate::sessions::visible(&text("agentType")),
        call: text("toolUseId"),
        state,
        step,
        time: time.unwrap_or_default(),
        started,
        file,
    })
}

/// Made-up ones, to look at them.
pub fn samples() -> Vec<Agent> {
    [
        (t!("panel.sample_agent_search"), "Explore", State::Done, 48),
        (t!("panel.sample_agent_tests"), "claude", State::Running, 95),
        (t!("panel.sample_agent_docs"), "claude", State::Running, 12),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (name, kind, state, seconds))| Agent {
        file: format!("/work/agent-{i}.jsonl").into(),
        name: name.to_string(),
        kind: kind.into(),
        call: i.to_string(),
        state,
        step: (state == State::Running)
            .then(|| t!("history.editing", file = "cart_test.rs").to_string()),
        time: Duration::from_secs(seconds),
        started: None,
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn follows_the_agents_of_a_conversation() {
        let root = std::env::temp_dir().join(format!("padlab-agents-{}", std::process::id()));
        let conversation = root.join("one.jsonl");
        let folder = root.join("one/subagents");
        let flow = folder.join("workflows/wf_1");
        std::fs::create_dir_all(&flow).unwrap_or_default();
        let write = |at: PathBuf, about: Value, last: Value| {
            let said = json!({"type": "assistant", "isSidechain": true,
                "message": {"content": [last]}});
            std::fs::write(&at, said.to_string()).unwrap_or_default();
            std::fs::write(at.with_extension("meta.json"), about.to_string()).unwrap_or_default();
        };
        let tool = json!({"type": "tool_use", "name": "Bash",
            "input": {"command": "ls", "description": "List files"}});
        write(
            folder.join("agent-a.jsonl"),
            json!({"agentType": "Explore", "description": "Find it", "toolUseId": "t1",
                "finished": true}),
            json!({"type": "text", "text": "Found."}),
        );
        write(
            flow.join("agent-b.jsonl"),
            json!({"agentType": "claude", "description": "Check it", "inWorkflowRun": true}),
            tool,
        );
        let list = list(&conversation);
        let trace = (trace(&conversation), trace(&root.join("two.jsonl")));
        let beside = super::folder(&flow.join("agent-b.jsonl"));
        std::fs::remove_dir_all(&root).unwrap_or_default();
        let got: Vec<_> = list
            .iter()
            .map(|a| (&*a.name, a.state, a.step.as_deref()))
            .collect();
        assert_eq!(
            got,
            [
                ("Find it", State::Done, None),
                ("Check it", State::Running, Some("List files")),
            ]
        );
        assert_eq!(list[0].call, "t1");
        assert!(trace.0 > 0 && trace.1 == 0);
        assert_eq!(beside, folder);
    }
}
