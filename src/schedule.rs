//! What Claude does again and again: the tasks each open conversation scheduled, which live as long
//! as it does, and the ones Claude's desktop app keeps on this computer.

use std::path::{Path, PathBuf};

use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scheduled {
    /// What it is asked, or its name.
    pub title: String,
    pub prompt: String,
    /// When, in Claude Code's words; empty when that is not known.
    pub when: String,
    /// The conversation it belongs to, by its id and title; none for the desktop app's.
    pub from: Option<(String, String)>,
}

/// The tasks of these conversations (id, title and file) and of these accounts.
pub fn list(open: &[(String, String, PathBuf)], configs: &[PathBuf], now: u64) -> Vec<Scheduled> {
    let mut list = Vec::new();
    for (id, title, file) in open {
        let text = std::fs::read(file).unwrap_or_default();
        let tasks = in_conversation(&String::from_utf8_lossy(&text), now);
        list.extend(tasks.into_iter().map(|(prompt, when)| Scheduled {
            title: crate::page::plain(&prompt).replace('\n', " "),
            prompt,
            when,
            from: Some((id.clone(), title.clone())),
        }));
    }
    list.extend(configs.iter().flat_map(|c| of_desktop(c)));
    list
}

/// The prompt and the hour of each task that is still there.
fn in_conversation(text: &str, now: u64) -> Vec<(String, String)> {
    let mut asked: Vec<(String, String)> = Vec::new();
    let mut tasks: Vec<(String, String, String)> = Vec::new();
    // Few lines of a very long file name them.
    let named = |l: &&str| l.contains("Cron") || l.contains("humanSchedule");
    let entries = text.lines().filter(named);
    for entry in entries.filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        let word = |v: &Value| v.as_str().unwrap_or_default().to_string();
        for block in entry["message"]["content"].as_array().into_iter().flatten() {
            let input = &block["input"];
            match block["name"].as_str() {
                Some("CronCreate") => asked.push((word(&block["id"]), word(&input["prompt"]))),
                Some("CronDelete") => tasks.retain(|(id, ..)| Some(&**id) != input["id"].as_str()),
                _ => {}
            }
            let result = &entry["toolUseResult"];
            let call = block["tool_use_id"].as_str();
            if let Some(at) = asked.iter().position(|(id, _)| Some(&**id) == call) {
                let (_, prompt) = asked.remove(at);
                let next = result["nextFireAt"].as_u64().unwrap_or(u64::MAX);
                let age = result["maxAgeMs"].as_u64().unwrap_or(u64::MAX);
                let again = result["recurring"].as_bool() == Some(true);
                // One of a single time that passed, or one that expired, is gone.
                let ends = if again {
                    next.saturating_add(age)
                } else {
                    next
                };
                if result["id"].is_string() && ends > now && !prompt.trim().is_empty() {
                    tasks.push((word(&result["id"]), prompt, word(&result["humanSchedule"])));
                }
            }
        }
    }
    tasks
        .into_iter()
        .map(|(_, prompt, when)| (prompt, when))
        .collect()
}

/// `<config>/scheduled-tasks/<name>/SKILL.md`: its name and what it is for between two `---`, and
/// then the prompt.
fn of_desktop(config: &Path) -> Vec<Scheduled> {
    let folders = std::fs::read_dir(config.join("scheduled-tasks"));
    let files = folders.into_iter().flatten().flatten().map(|f| f.path());
    let read = |folder: PathBuf| {
        let text = std::fs::read_to_string(folder.join("SKILL.md")).ok()?;
        let (head, prompt) = text.strip_prefix("---")?.split_once("\n---")?;
        let field = |name: &str| {
            let line = head.lines().find_map(|l| l.strip_prefix(name))?;
            Some(line.trim().trim_matches('"').to_string())
        };
        let title = field("description:").or_else(|| field("name:"));
        Some(Scheduled {
            title: title.unwrap_or_else(|| crate::agents::file_name(&folder)),
            prompt: prompt.trim().to_string(),
            when: String::new(),
            from: None,
        })
    };
    let mut list: Vec<Scheduled> = files.filter_map(read).collect();
    list.retain(|t| !t.prompt.is_empty());
    list.sort_by(|a, b| a.title.cmp(&b.title));
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lists_what_is_still_scheduled() {
        let ask = |call: &str, prompt: &str| {
            json!({"message": {"content": [{"type": "tool_use", "id": call,
                "name": "CronCreate", "input": {"prompt": prompt}}]}})
        };
        let made = |call: &str, id: &str, again: bool, next: u64| {
            json!({"message": {"content": [{"type": "tool_result", "tool_use_id": call}]},
                "toolUseResult": {"id": id, "humanSchedule": "Every day at 7:03 AM",
                    "recurring": again, "nextFireAt": next, "maxAgeMs": 1000}})
        };
        let failed = json!({"message": {"content": [{"type": "tool_result", "tool_use_id": "e"}]},
            "toolUseResult": "Error: Cron"});
        let drop = json!({"message": {"content": [{"type": "tool_use", "name": "CronDelete",
            "input": {"id": "2"}}]}});
        let lines = [
            ask("a", "check **CI**"),
            made("a", "1", true, 100),
            ask("b", "gone"),
            made("b", "2", true, 100),
            ask("c", "once"),
            made("c", "3", false, 100),
            ask("d", "later"),
            made("d", "4", false, 900),
            ask("e", "bad"),
            failed,
            drop,
        ];
        let text: Vec<String> = lines.iter().map(Value::to_string).collect();
        let list = in_conversation(&text.join("\n"), 500);
        let prompts: Vec<&str> = list.iter().map(|(p, _)| &**p).collect();
        assert_eq!(prompts, ["check **CI**", "later"]);
        assert_eq!(list[0].1, "Every day at 7:03 AM");
    }

    #[test]
    fn reads_the_ones_of_the_desktop_app() {
        let root = std::env::temp_dir().join(format!("padlab-tasks-{}", std::process::id()));
        let folder = root.join("scheduled-tasks/daily-review");
        std::fs::create_dir_all(&folder).unwrap_or_default();
        let text = "---\nname: daily-review\ndescription: Review the day\n---\n\nLook at it.\n";
        let _ = std::fs::write(folder.join("SKILL.md"), text);
        let found = list(&[], std::slice::from_ref(&root), 0);
        std::fs::remove_dir_all(&root).unwrap_or_default();
        let got: Vec<_> = found.iter().map(|t| (&*t.title, &*t.prompt)).collect();
        assert_eq!(got, [("Review the day", "Look at it.")]);
    }
}
