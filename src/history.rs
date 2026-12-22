//! Claude Code's saved conversations (`<config>/projects/<folder>/<session>.jsonl`): the list of
//! past ones and the text of one. A file may take hundreds of megabytes, so only its end is read.
//! The format is not documented: what is not understood is skipped.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

/// A piece of a conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    You(String),
    Claude(String),
    /// What Claude did in between, in a few words.
    Work(String),
}

/// A saved conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Past {
    pub id: String,
    pub config: PathBuf,
    pub file: PathBuf,
    /// The folder it worked in.
    pub folder: PathBuf,
    pub title: String,
    /// The last thing you said and the last thing Claude said.
    pub you: String,
    pub claude: String,
    /// Unix milliseconds of its last message.
    pub at: u64,
}

/// How many conversations are listed.
const LIST: usize = 150;
/// How much of the end of a file is read to list it; more only if it says too little.
const GLANCE: [u64; 2] = [256 << 10, 4 << 20];
/// The same to read it, until there are enough messages.
const READ: [u64; 3] = [1 << 20, 6 << 20, 32 << 20];
const MESSAGES: usize = 40;

/// The latest conversations of these accounts, newest first.
pub fn list(configs: &[PathBuf]) -> Vec<Past> {
    let mut files: Vec<(std::time::SystemTime, PathBuf, &PathBuf)> = configs
        .iter()
        .flat_map(|c| transcripts(c).into_iter().map(move |f| (f, c)))
        .filter_map(|(f, c)| Some((f.metadata().ok()?.modified().ok()?, f, c)))
        .collect();
    files.sort_by_key(|(at, ..)| std::cmp::Reverse(*at));
    files.truncate(LIST);
    let mut list: Vec<Past> = files
        .into_iter()
        .filter_map(|(_, file, config)| glance(&file, config))
        .collect();
    list.sort_by_key(|p| std::cmp::Reverse(p.at));
    list
}

fn transcripts(config: &Path) -> Vec<PathBuf> {
    let folders = std::fs::read_dir(config.join("projects"));
    folders
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|folder| std::fs::read_dir(folder.path()).ok())
        .flat_map(|files| files.flatten().map(|f| f.path()))
        .filter(|f| f.extension().is_some_and(|e| e == "jsonl"))
        .collect()
}

/// Where a session's conversation is saved.
pub fn find(config: &Path, id: &str) -> Option<PathBuf> {
    let name = format!("{id}.jsonl");
    let folders = std::fs::read_dir(config.join("projects")).ok()?;
    let mut files = folders.flatten().map(|f| f.path().join(&name));
    files.find(|f| f.is_file())
}

/// The complete entries in the last `bytes` of a file, and whether that was all of it.
fn tail(file: &Path, bytes: u64) -> Option<(Vec<Value>, bool)> {
    let mut f = std::fs::File::open(file).ok()?;
    let start = f.metadata().ok()?.len().saturating_sub(bytes);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut data = Vec::new();
    f.take(bytes).read_to_end(&mut data).ok()?;
    let text = String::from_utf8_lossy(&data);
    let entries = text
        .lines()
        .skip(usize::from(start > 0))
        // Large copies of the requests, which say nothing new.
        .filter(|l| !l.starts_with(r#"{"type":"api-request"#))
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    Some((entries, start == 0))
}

fn glance(file: &Path, config: &Path) -> Option<Past> {
    let id = file.file_stem()?.to_string_lossy().into_owned();
    for bytes in GLANCE {
        let (entries, whole) = tail(file, bytes)?;
        let said = lines(&entries);
        let last = |you: bool| {
            said.iter().rev().find_map(|l| match l {
                Line::You(text) if you && !text.starts_with('/') => Some(text.clone()),
                Line::Claude(text) if !you => Some(text.clone()),
                _ => None,
            })
        };
        let (you, claude) = (last(true), last(false));
        if you.is_none() && claude.is_none() && !whole {
            continue;
        }
        let field = |name: &str| entries.iter().rev().find_map(|e| e[name].as_str());
        // One a script drives is nobody's conversation.
        if field("entrypoint").is_some_and(crate::sessions::is_headless) {
            return None;
        }
        let folder = PathBuf::from(field("cwd")?);
        let title = field("customTitle")
            .or_else(|| field("aiTitle"))
            .or_else(|| field("agentName"))
            .map(|t| crate::sessions::title(&t.replace('-', " ")));
        let (you, claude) = (you.unwrap_or_default(), claude.unwrap_or_default());
        if you.is_empty() && claude.is_empty() {
            return None;
        }
        return Some(Past {
            title: title.unwrap_or_else(|| you.lines().next().unwrap_or_default().to_string()),
            at: field("timestamp").and_then(unix_ms)?,
            id,
            config: config.to_path_buf(),
            file: file.to_path_buf(),
            folder,
            you,
            claude,
        });
    }
    None
}

fn unix_ms(timestamp: &str) -> Option<u64> {
    let at = chrono::DateTime::parse_from_rfc3339(timestamp).ok()?;
    u64::try_from(at.timestamp_millis()).ok()
}

/// The end of a conversation.
pub fn read(file: &Path) -> Vec<Line> {
    let mut said = Vec::new();
    for bytes in READ {
        let Some((entries, whole)) = tail(file, bytes) else {
            break;
        };
        said = lines(&entries);
        let messages = said.iter().filter(|l| !matches!(l, Line::Work(_))).count();
        if whole || messages >= MESSAGES {
            break;
        }
    }
    let extra = said.len().saturating_sub(MESSAGES * 2);
    said.drain(..extra);
    said
}

/// What Claude did between two messages.
#[derive(Default)]
struct Work {
    ran: usize,
    edited: Vec<String>,
    read: usize,
    other: usize,
}

impl Work {
    fn add(&mut self, tool: &str, input: &Value) {
        match tool {
            "Bash" | "PowerShell" => self.ran += 1,
            "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => {
                let path = input["file_path"]
                    .as_str()
                    .or(input["notebook_path"].as_str());
                let path = path.unwrap_or_default().to_string();
                if !self.edited.contains(&path) {
                    self.edited.push(path);
                }
            }
            "Read" | "Grep" | "Glob" => self.read += 1,
            _ => self.other += 1,
        }
    }

    fn told(&mut self, out: &mut Vec<Line>) {
        let done = std::mem::take(self);
        let parts: Vec<String> = [
            ("history.edited", done.edited.len()),
            ("history.ran", done.ran),
            ("history.read", done.read),
            ("history.used", done.other),
        ]
        .into_iter()
        .filter(|(_, n)| *n > 0)
        .map(|(key, n)| crate::i18n::plural(key, n))
        .collect();
        if !parts.is_empty() {
            let text = parts.join(" · ");
            let mut letters = text.chars();
            let first = letters.next().into_iter().flat_map(char::to_uppercase);
            out.push(Line::Work(first.chain(letters.clone()).collect()));
        }
    }
}

fn lines(entries: &[Value]) -> Vec<Line> {
    let mut out = Vec::new();
    let mut work = Work::default();
    for e in entries {
        if e["isSidechain"].as_bool() == Some(true)
            || e["isMeta"].as_bool() == Some(true)
            || e["isCompactSummary"].as_bool() == Some(true)
        {
            continue;
        }
        let content = &e["message"]["content"];
        match e["type"].as_str() {
            Some("assistant") => {
                for block in content.as_array().into_iter().flatten() {
                    match block["type"].as_str() {
                        Some("text") => {
                            let text = plain(block["text"].as_str().unwrap_or_default());
                            if !text.is_empty() {
                                work.told(&mut out);
                                out.push(Line::Claude(text));
                            }
                        }
                        Some("tool_use") => {
                            work.add(block["name"].as_str().unwrap_or_default(), &block["input"]);
                        }
                        _ => {}
                    }
                }
            }
            // Commands and what they answer.
            Some("user" | "system") if command(e).is_some() => {
                work.told(&mut out);
                out.extend(command(e));
            }
            Some("user") => {
                let text = said(content);
                if text.starts_with("[Request interrupted") {
                    work.told(&mut out);
                    out.push(Line::Work(t!("history.interrupted").into()));
                } else if by_you(&e["origin"]) && !text.is_empty() {
                    work.told(&mut out);
                    out.push(Line::You(text));
                }
            }
            // What you wrote while Claude was working.
            Some("attachment") if e["attachment"]["type"] == "queued_command" => {
                let text = said(&e["attachment"]["prompt"]);
                if by_you(&e["attachment"]["origin"]) && !text.is_empty() {
                    work.told(&mut out);
                    out.push(Line::You(text));
                }
            }
            _ => {}
        }
    }
    work.told(&mut out);
    out
}

/// A command you ran, or what it said.
fn command(entry: &Value) -> Option<Line> {
    let text = entry["content"]
        .as_str()
        .or_else(|| entry["message"]["content"].as_str())?;
    let part = |tag: &str| {
        let (_, rest) = text.split_once(&format!("<{tag}>"))?;
        Some(rest.split_once(&format!("</{tag}>"))?.0.trim())
    };
    if !text.trim_start().starts_with('<') {
        return None;
    }
    if let Some(name) = part("command-name").filter(|n| n.starts_with('/')) {
        let arguments = part("command-args").unwrap_or_default();
        return Some(Line::You(format!("{name} {arguments}").trim().to_string()));
    }
    // Without the drawing /context makes with these.
    let answer = without_colors(part("local-command-stdout")?);
    let answer: Vec<&str> = answer
        .lines()
        .map(|l| l.trim_matches(|c: char| c.is_whitespace() || "⛁⛀⛶⛝".contains(c)))
        .filter(|l| !l.is_empty())
        .collect();
    (!answer.is_empty()).then(|| Line::Work(plain(&answer.join("\n"))))
}

/// Without the terminal's color codes.
fn without_colors(text: &str) -> String {
    let mut parts = text.split("\x1b[");
    let first = parts.next().unwrap_or_default().to_string();
    parts.fold(first, |out, part| {
        let end = part.find(|c: char| c.is_ascii_alphabetic());
        out + end.map_or("", |i| &part[i + 1..])
    })
}

/// Pictures are said, not drawn.
fn pictures(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("[Image #") {
        let Some(end) = rest[at..].find(']') else {
            break;
        };
        out.push_str(&rest[..at]);
        out.push_str(t!("history.picture"));
        rest = &rest[at + end + 1..];
    }
    out + rest
}

fn by_you(origin: &Value) -> bool {
    origin["kind"].as_str().is_none_or(|kind| kind == "human")
}

/// The words of a message of yours, without what Claude Code adds to it.
fn said(content: &Value) -> String {
    let text = match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => {
            let texts = blocks.iter().filter(|b| b["type"] == "text");
            let texts: Vec<&str> = texts.filter_map(|b| b["text"].as_str()).collect();
            texts.join("\n")
        }
        _ => return String::new(),
    };
    let text = without(&text, "<system-reminder>", "</system-reminder>");
    let text = text.trim();
    // Commands, their output and notices of background tasks.
    if text.starts_with('<') {
        return String::new();
    }
    pictures(&plain(text))
}

fn without(text: &str, open: &str, close: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find(open) {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start..].find(close) else {
            return out;
        };
        rest = &rest[start + end + close.len()..];
    }
    out + rest
}

/// Text as it is read: without Markdown's marks, which the panel does not draw.
fn plain(text: &str) -> String {
    let mut code = false;
    let mut out: Vec<String> = Vec::new();
    for line in text.trim().lines() {
        if line.trim_start().starts_with("```") {
            code = !code;
            continue;
        }
        if code {
            out.push(line.to_string());
            continue;
        }
        let bare = line.trim_start();
        let indent = &line[..line.len() - bare.len()];
        let heading = bare.trim_start_matches('#');
        let bare = if heading.len() < bare.len() && heading.starts_with(' ') {
            heading.trim_start()
        } else {
            bare
        };
        let item = bare.strip_prefix("- ").or_else(|| bare.strip_prefix("* "));
        let line = item.map_or_else(|| bare.to_string(), |i| format!("• {i}"));
        // The ruler under a table's header.
        if line.starts_with('|') && line.chars().all(|c| "|-: ".contains(c)) {
            continue;
        }
        out.push(format!(
            "{indent}{}",
            line.replace("**", "").replace('`', "")
        ));
    }
    crate::sessions::visible(out.join("\n").trim())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn user(text: &str) -> Value {
        json!({"type": "user", "message": {"content": text}, "cwd": "/work/shop",
            "timestamp": "2026-01-02T03:04:05.000Z", "entrypoint": "cli"})
    }

    fn claude(blocks: &Value) -> Value {
        json!({"type": "assistant", "message": {"content": blocks}})
    }

    #[test]
    fn reads_what_each_one_said_and_did() {
        let tool =
            |name: &str, input: Value| json!({"type": "tool_use", "name": name, "input": input});
        let mut notice = user("Another session says hi");
        notice["origin"] = json!({"kind": "peer"});
        let mut meta = user("[Image: source]");
        meta["isMeta"] = json!(true);
        let entries = [
            user("Fix it<system-reminder>secret</system-reminder>"),
            meta,
            notice,
            user("<command-name>/model</command-name>\n<command-args>opus</command-args>"),
            json!({"type": "system", "content":
                "<local-command-stdout>\u{1b}[1mSet to Opus\u{1b}[22m\n⛁ ⛶\n⛁ ⛶  13% used</local-command-stdout>"}),
            claude(&json!([
                tool("Edit", json!({"file_path": "/a"})),
                tool("Bash", json!({}))
            ])),
            claude(&json!([tool("Edit", json!({"file_path": "/a"}))])),
            json!({"type": "user", "message": {"content": [{"type": "tool_result"}]}}),
            user("[Image #1] look"),
            json!({"type": "attachment", "attachment": {"type": "queued_command",
                "prompt": "and hurry", "origin": {"kind": "human"}}}),
            claude(&json!([{"type": "thinking"}, {"type": "text",
                "text": "## Done\n**Two** things in `a`:\n- one\n```\nlet **x**;\n```"}])),
        ];
        let ran = crate::i18n::plural("history.ran", 1);
        let work = Line::Work(match crate::i18n::lang() {
            crate::i18n::Lang::Es => format!("Editó 1 archivo · {ran}"),
            crate::i18n::Lang::En => format!("Edited 1 file · {ran}"),
        });
        assert_eq!(
            lines(&entries),
            [
                Line::You("Fix it".into()),
                Line::You("/model opus".into()),
                Line::Work("Set to Opus\n13% used".into()),
                work,
                Line::You(format!("{} look", t!("history.picture"))),
                Line::You("and hurry".into()),
                Line::Claude("Done\nTwo things in a:\n• one\nlet **x**;".into()),
            ]
        );
    }

    #[test]
    fn lists_conversations_newest_first() {
        let root = std::env::temp_dir().join(format!("padlab-history-{}", std::process::id()));
        let config = root.join(".claude");
        let project = config.join("projects/-work-shop");
        std::fs::create_dir_all(&project).unwrap_or_default();
        let write = |id: &str, entries: &[Value]| {
            let text: Vec<String> = entries.iter().map(Value::to_string).collect();
            std::fs::write(project.join(format!("{id}.jsonl")), text.join("\n"))
                .unwrap_or_default();
        };
        let mut late = user("Later");
        late["timestamp"] = json!("2026-02-02T03:04:05.000Z");
        let title = json!({"type": "ai-title", "aiTitle": "add-a-cart"});
        // Longer than the first look, which starts in the middle of a line.
        let mut filler = user(&format!("<x>{}", "a".repeat(300 << 10)));
        filler["timestamp"] = late["timestamp"].clone();
        let answer = claude(&json!([{"type": "text", "text": "Done."}]));
        write("new", &[late, answer, title, filler]);
        write("old", &[user("Hello")]);
        write("empty", &[json!({"type": "mode"})]);
        let mut script = user("Run");
        script["entrypoint"] = json!("sdk-cli");
        write("script", &[script]);
        let list = list(std::slice::from_ref(&config));
        let found = find(&config, "old");
        let said = found.as_deref().map(read);
        std::fs::remove_dir_all(&root).unwrap_or_default();
        let titles: Vec<&str> = list.iter().map(|p| p.title.as_str()).collect();
        assert_eq!(titles, ["add a cart", "Hello"]);
        assert_eq!((&*list[0].you, &*list[0].claude), ("Later", "Done."));
        assert_eq!(list[0].folder, Path::new("/work/shop"));
        assert_eq!(said, Some(vec![Line::You("Hello".into())]));
    }
}
