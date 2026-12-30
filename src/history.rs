//! Claude Code's saved conversations (`<config>/projects/<folder>/<session>.jsonl`): the list of
//! past ones and the text of one. A file may take hundreds of megabytes, so only its end is read.
//! The format is not documented: what is not understood is skipped.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::page::{Page, plain};
use crate::status::Status;
use crate::steps::{Did, Step};

/// A piece of a conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    You(String),
    Claude(String),
    /// What Claude did in between, in a few words.
    Work(String),
    /// The same with its commands and edits, each with how it went.
    Steps(Vec<Step>),
    /// Pictures you sent, or that Claude looked at.
    Pictures {
        yours: bool,
        files: Vec<PathBuf>,
    },
    /// The call that started a subagent, and what it was asked.
    Agent {
        call: String,
        name: String,
    },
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
    /// Why it is hidden unless you ask for it.
    pub away: Option<Away>,
}

/// You put a conversation aside in Claude Code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Away {
    /// With `/resume` (Ctrl+E): `<session>/archived.json`.
    Archived,
    /// It ran in the background and is no longer in the list of `claude agents`.
    Removed,
}

/// The background sessions Claude Code still lists. `None` if that is not known.
struct Listed(Option<Vec<String>>);

impl Listed {
    fn of(config: &Path) -> Self {
        let jobs = std::fs::read_dir(config.join("jobs")).ok();
        Listed(jobs.map(|jobs| {
            let mut ids = Vec::new();
            for job in jobs.flatten() {
                // The folder has the start of the id.
                ids.push(job.file_name().to_string_lossy().into_owned());
                let state = std::fs::read(job.path().join("state.json")).unwrap_or_default();
                let state: Value = serde_json::from_slice(&state).unwrap_or_default();
                let of = |field: &str| state[field].as_str().map(str::to_string);
                ids.extend(["sessionId", "resumeSessionId"].into_iter().filter_map(of));
            }
            ids.retain(|id| id.len() >= 8);
            ids
        }))
    }

    fn has(&self, id: &str) -> bool {
        let Listed(Some(ids)) = self else { return true };
        ids.iter().any(|i| id.starts_with(&**i))
    }
}

/// Archives a conversation, or brings it back, with the mark `/resume` leaves.
pub fn put_aside(file: &Path, archived: bool) -> std::io::Result<()> {
    let folder = file.with_extension("");
    std::fs::create_dir_all(&folder)?;
    let at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let mark = serde_json::json!({"archived": archived, "at": at, "by": "cli"});
    std::fs::write(folder.join("archived.json"), mark.to_string())
}

/// Lists one that an agent of the brain had, which is yours from now on.
pub fn adopt(file: &Path, title: &str) -> std::io::Result<()> {
    let folder = file.with_extension("");
    std::fs::create_dir_all(&folder)?;
    let mark = serde_json::json!({"title": title});
    std::fs::write(folder.join(ADOPTED), mark.to_string())
}

/// The mark of the ones that were an agent's.
const ADOPTED: &str = "padlab.json";

/// The name it had as an agent's, if it was adopted.
fn adopted(file: &Path) -> Option<String> {
    let mark = std::fs::read(file.with_extension("").join(ADOPTED)).ok()?;
    let mark: Value = serde_json::from_slice(&mark).ok()?;
    mark["title"].as_str().map(str::to_string)
}

/// Whether it was put aside, and has not been used since.
fn away(file: &Path, id: &str, at: u64, background: bool, listed: &Listed) -> Option<Away> {
    let mark = std::fs::read(file.with_extension("").join("archived.json")).ok();
    let mark: Option<Value> = mark.and_then(|m| serde_json::from_slice(&m).ok());
    if let Some(mark) = mark
        && let Some(archived) = mark["archived"].as_bool()
        && mark["at"]
            .as_str()
            .and_then(unix_ms)
            .is_none_or(|m| m >= at)
    {
        return archived.then_some(Away::Archived);
    }
    (background && !listed.has(id)).then_some(Away::Removed)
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
    let listed: Vec<Listed> = configs.iter().map(|c| Listed::of(c)).collect();
    let listed = |config: &PathBuf| {
        let at = configs.iter().position(|c| c == config)?;
        listed.get(at)
    };
    let mut list: Vec<Past> = files
        .into_iter()
        .filter_map(|(_, file, config)| glance(&file, config, listed(config)?))
        .collect();
    list.sort_by_key(|p| std::cmp::Reverse(p.at));
    list
}

pub fn transcripts(config: &Path) -> Vec<PathBuf> {
    let folders = std::fs::read_dir(config.join("projects"));
    // A project that moved may have a link from its new name to the old one: the same files.
    let folders: std::collections::BTreeSet<PathBuf> = folders
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|folder| folder.path().canonicalize().ok())
        .collect();
    folders
        .into_iter()
        .filter_map(|folder| std::fs::read_dir(folder).ok())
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
    Some((standing(entries), start == 0))
}

/// Without what you went back from: Claude Code keeps it in the file, in a branch that nothing
/// follows. Only a message of yours starts one; other loose ends are part of the conversation.
fn standing(mut entries: Vec<Value>) -> Vec<Value> {
    use std::collections::{HashMap, HashSet};

    let id = |e: &Value| e["uuid"].as_str().map(String::from);
    // A summary starts again, but after what it sums up or what it left as it was.
    let before = |e: &Value| {
        let left = e["compactMetadata"]["preservedSegment"]["tailUuid"].as_str();
        let parent = e["parentUuid"].as_str().or(left);
        parent.or(e["logicalParentUuid"].as_str()).map(String::from)
    };
    let places: HashMap<String, usize> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| Some((id(e)?, i)))
        .collect();
    let last = entries
        .iter()
        .rposition(|e| id(e).is_some() && !is_aside(e, &entries));
    let mut followed = HashSet::new();
    let mut at = last;
    while let Some(i) = at.filter(|i| followed.insert(*i)) {
        at = before(&entries[i]).and_then(|b| places.get(&b).copied());
    }
    // The last one that goes on from each place.
    let mut went: HashMap<Option<String>, usize> = HashMap::new();
    // What was summed up was not taken back.
    let goes_on = |i: &&usize| entries[**i]["subtype"] != "compact_boundary";
    for i in followed.iter().filter(goes_on) {
        let place = went.entry(before(&entries[*i])).or_default();
        *place = (*place).max(*i);
    }
    let mut left: HashSet<String> = HashSet::new();
    for (i, e) in entries.iter().enumerate() {
        let from = before(e);
        let starts = e["type"] == "user"
            && !followed.contains(&i)
            && !is_aside(e, &entries)
            && went.get(&from).is_some_and(|later| *later > i)
            && by_you(&e["origin"])
            && !said(e).is_empty();
        if (starts || from.is_some_and(|f| left.contains(&f)))
            && !followed.contains(&i)
            && let Some(id) = id(e)
        {
            left.insert(id);
        }
    }
    if !left.is_empty() {
        entries.retain(|e| {
            let id = e["uuid"].as_str().or(e["messageId"].as_str());
            !id.is_some_and(|id| left.contains(id))
        });
    }
    entries
}

/// A message of yours in a conversation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sent {
    pub text: String,
    /// Milliseconds since 1970.
    pub at: u64,
    /// Claude has not read it yet.
    pub waits: bool,
    /// Claude changed files after it, and can put them back as they were.
    pub edits: bool,
}

fn sent(entries: &[Value]) -> Vec<Sent> {
    let mut out: Vec<Sent> = Vec::new();
    // What came while Claude worked: it has no copy of the files.
    let mut amid = Vec::new();
    for e in entries {
        let kind = e["type"].as_str().unwrap_or_default();
        if kind == "file-history-delta" {
            let whole = out.iter_mut().filter(|s| !amid.contains(&s.at));
            whole.for_each(|s| s.edits = true);
            continue;
        }
        let at = e["timestamp"].as_str().and_then(unix_ms);
        let at = at.unwrap_or_default();
        if kind == "queue-operation" {
            let text = unwrapped(e["content"].as_str().unwrap_or_default());
            let text = clean(&text);
            if text.is_empty() || text.starts_with('<') {
                continue;
            }
            if e["operation"] == "enqueue" {
                out.push(Sent {
                    text,
                    at,
                    waits: true,
                    edits: false,
                });
            } else if let Some(i) = out.iter().position(|s| s.waits && s.text == text) {
                out.remove(i);
            }
            continue;
        }
        let queued = kind == "attachment" && e["attachment"]["type"] == "queued_command";
        let origin = if queued {
            &e["attachment"]["origin"]
        } else {
            &e["origin"]
        };
        if !(kind == "user" || queued)
            || is_aside(e, entries)
            || e["isMeta"].as_bool() == Some(true)
            || e["isCompactSummary"].as_bool() == Some(true)
            || !by_you(origin)
        {
            continue;
        }
        let text = said(e);
        if text.is_empty() || text.starts_with("[Request interrupted") {
            continue;
        }
        if let Some(i) = out.iter().position(|s| s.waits && s.text == text) {
            out.remove(i);
        }
        if queued {
            amid.push(at);
        }
        out.push(Sent {
            text,
            at,
            waits: false,
            edits: false,
        });
    }
    out
}

/// What you wrote in this folder with an account, in any conversation: the latest first, once
/// each.
pub fn written(config: &Path, folder: &Path) -> Vec<Sent> {
    let text = std::fs::read(config.join("history.jsonl")).unwrap_or_default();
    written_in(&String::from_utf8_lossy(&text), folder)
}

/// How many of them.
const WRITTEN: usize = 60;

fn written_in(history: &str, folder: &Path) -> Vec<Sent> {
    let mut out: Vec<Sent> = Vec::new();
    for line in history.lines().rev() {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if entry["project"].as_str().map(Path::new) != Some(folder) {
            continue;
        }
        let text = clean(entry["display"].as_str().unwrap_or_default());
        let text = pictures(&text, true).trim().to_string();
        // Commands have their own list, and of a long paste only its mark is kept.
        if text.is_empty() || text.starts_with('/') || text.contains("[Pasted text #") {
            continue;
        }
        if out.iter().all(|s| s.text != text) {
            out.push(Sent {
                text,
                at: entry["timestamp"].as_u64().unwrap_or_default(),
                ..Sent::default()
            });
        }
        if out.len() >= WRITTEN {
            break;
        }
    }
    out
}

/// A saved conversation, whether or not it was put aside.
pub fn past(file: &Path, config: &Path) -> Option<Past> {
    glance(file, config, &Listed(None))
}

fn glance(file: &Path, config: &Path, listed: &Listed) -> Option<Past> {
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
        // One a script drives is nobody's conversation, unless you took it.
        let name = adopted(file);
        if name.is_none() && field("entrypoint").is_some_and(crate::sessions::is_headless) {
            return None;
        }
        let folder = PathBuf::from(field("cwd")?);
        let title = field("customTitle")
            .or_else(|| field("aiTitle"))
            .or_else(|| field("agentName"))
            .map(|t| crate::sessions::title(&t.replace('-', " ")));
        let title = name.or(title);
        let you = plain(&you.unwrap_or_default());
        let claude = claude.unwrap_or_default();
        if you.is_empty() && claude.is_empty() {
            return None;
        }
        let at = field("timestamp").and_then(unix_ms)?;
        // Going on with it in a terminal takes it out of the background.
        let message = |e: &&Value| e["type"] == "user" || e["type"] == "assistant";
        let last = entries.iter().rev().find(message);
        let background = last.is_some_and(|e| e["sessionKind"] == "bg");
        return Some(Past {
            away: away(file, &id, at, background, listed),
            title: title.unwrap_or_else(|| you.lines().next().unwrap_or_default().to_string()),
            at,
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
pub fn read(file: &Path) -> Page {
    let mut said = Vec::new();
    let mut last = Vec::new();
    for bytes in READ {
        let Some((entries, whole)) = tail(file, bytes) else {
            break;
        };
        said = lines(&entries);
        let words = |l: &&Line| matches!(l, Line::You(_) | Line::Claude(_));
        let messages = said.iter().filter(words).count();
        last = entries;
        if whole || messages >= MESSAGES {
            break;
        }
    }
    let extra = said.len().saturating_sub(MESSAGES * 2);
    said.drain(..extra);
    save_pictures(&last, &said);
    let now = doing(&last);
    let sent = sent(&last);
    let page = Page::with_agents(
        said,
        now,
        &crate::subagents::list(file),
        // Its own are in its text; the rest belong to the main conversation.
        !crate::subagents::is_one(file),
    );
    // <config>/projects/<folder>/<session>.jsonl
    let config = file.ancestors().nth(3).unwrap_or(file);
    let settings = std::fs::read(config.join("settings.json")).unwrap_or_default();
    let settings = serde_json::from_slice(&settings).unwrap_or_default();
    let status = Status::of(&last, &settings);
    Page {
        sent,
        status,
        ..page
    }
}

/// The step a subagent is in, and whether the last thing it said was its answer.
pub fn progress(file: &Path) -> (Option<String>, bool) {
    let Some((entries, _)) = tail(file, GLANCE[0]) else {
        return (None, false);
    };
    let now = doing(&entries);
    let last = entries.iter().rev().find(|e| {
        let kind = e["type"].as_str().unwrap_or_default();
        kind == "assistant" || kind == "user"
    });
    let text = |e: &Value| {
        let last = e["message"]["content"].as_array().and_then(|b| b.last());
        e["type"] == "assistant" && last.is_some_and(|b| b["type"] == "text")
    };
    (now, last.is_some_and(text))
}

/// Whether an entry belongs to a subagent and not to the conversation it is in.
fn is_aside(entry: &Value, all: &[Value]) -> bool {
    let aside = |e: &Value| e["isSidechain"].as_bool() == Some(true);
    // In a subagent's own conversation they all do.
    aside(entry) && !all.first().is_some_and(aside)
}

/// The step Claude is in, if the last thing it did was to use a tool.
fn doing(entries: &[Value]) -> Option<String> {
    let last = entries.iter().rev().find(|e| {
        !is_aside(e, entries)
            && (e["type"] == "assistant" || (e["type"] == "user" && !said(e).is_empty()))
    })?;
    let blocks = last["message"]["content"].as_array()?;
    let tool = blocks.iter().rev().find(|b| b["type"] == "tool_use")?;
    let (name, input) = (tool["name"].as_str()?, &tool["input"]);
    let text = |field: &str| input[field].as_str().filter(|t| !t.is_empty());
    let file = || Some(crate::agents::file_name(Path::new(text("file_path")?)));
    let step = match name {
        "Edit" | "Write" | "MultiEdit" => file().map(|f| t!("history.editing", file = f)),
        "Read" => file().map(|f| t!("history.reading", file = f)),
        _ => text("description").or(text("command")).map(String::from),
    };
    let step = step.unwrap_or_else(|| name.to_string());
    Some(crate::sessions::visible(step.lines().next()?))
}

/// The pictures in a message or in what a tool answered: the file each one is kept in, and its
/// data.
fn pictures_in(entry: &Value) -> Vec<(PathBuf, &str)> {
    fn find<'a>(content: &'a Value, out: &mut Vec<(&'a str, &'a str)>) {
        for block in content.as_array().into_iter().flatten() {
            let source = &block["source"];
            if block["type"] == "tool_result" {
                find(&block["content"], out);
            } else if block["type"] == "image"
                && let (Some(kind), Some(data)) =
                    (source["media_type"].as_str(), source["data"].as_str())
            {
                out.push((kind, data));
            }
        }
    }
    let mut found = Vec::new();
    find(&entry["message"]["content"], &mut found);
    find(&entry["attachment"]["prompt"], &mut found);
    // It is part of a file's name.
    let id = entry["uuid"].as_str().unwrap_or_default();
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Vec::new();
    }
    let kept = found
        .into_iter()
        .enumerate()
        .filter_map(|(i, (kind, data))| {
            let kind = match kind {
                "image/png" => "png",
                "image/jpeg" => "jpg",
                "image/gif" => "gif",
                "image/webp" => "webp",
                _ => return None,
            };
            Some((crate::shot::place(&format!("chat-{id}-{i}.{kind}")), data))
        });
    kept.collect()
}

/// Writes the pictures these lines show, the ones that are not there yet.
fn save_pictures(entries: &[Value], lines: &[Line]) {
    let mut missing: Vec<&PathBuf> = lines
        .iter()
        .filter_map(|l| match l {
            Line::Pictures { files, .. } => Some(files),
            _ => None,
        })
        .flatten()
        .filter(|f| !f.exists())
        .collect();
    if missing.is_empty() || crate::shot::folder().is_err() {
        return;
    }
    for (file, data) in entries.iter().flat_map(pictures_in) {
        if let Some(at) = missing.iter().position(|m| **m == file) {
            missing.swap_remove(at);
            let _ = std::fs::write(&file, from_base64(data));
        }
    }
}

pub(crate) fn from_base64(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut count) = (0_u32, 0);
    for byte in text.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        bits = (bits << 6) | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    out
}

/// What Claude did between two messages.
#[derive(Default)]
struct Work {
    steps: Vec<Step>,
    /// The pictures it looked at.
    seen: Vec<PathBuf>,
}

/// How many of the pictures it looked at are shown: the last ones.
const SEEN: usize = 5;

impl Work {
    fn told(&mut self, out: &mut Vec<Line>) {
        let mut done = std::mem::take(self);
        let shown = |s: &Step| matches!(s.did, Did::Ran | Did::Edited);
        if done.steps.iter().any(shown) {
            out.push(Line::Steps(done.steps));
        } else if !done.steps.is_empty() {
            out.push(Line::Work(crate::steps::summary(&done.steps)));
        }
        if !done.seen.is_empty() {
            let files = done.seen.split_off(done.seen.len().saturating_sub(SEEN));
            let yours = false;
            out.push(Line::Pictures { yours, files });
        }
    }
}

/// Gives a tool's answer to the step that asked for it, which may be some messages above.
fn answered(entry: &Value, work: &mut Work, out: &mut [Line]) {
    let blocks = entry["message"]["content"].as_array().into_iter().flatten();
    for block in blocks.filter(|b| b["type"] == "tool_result") {
        let Some(call) = block["tool_use_id"].as_str() else {
            continue;
        };
        let told = out.iter_mut().rev().filter_map(|l| match l {
            Line::Steps(steps) => Some(steps),
            _ => None,
        });
        let mut steps = std::iter::once(&mut work.steps).chain(told).flatten();
        if let Some(step) = steps.find(|s| s.call == call) {
            step.answer(block, entry);
        }
    }
}

pub fn lines(entries: &[Value]) -> Vec<Line> {
    let mut out = Vec::new();
    let mut work = Work::default();
    for e in entries {
        if is_aside(e, entries)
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
                            let text = clean(block["text"].as_str().unwrap_or_default());
                            if !text.is_empty() {
                                work.told(&mut out);
                                out.push(Line::Claude(text));
                            }
                        }
                        Some("tool_use") if block["name"] == "Agent" || block["name"] == "Task" => {
                            let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
                            let name = clean(&text(&block["input"]["description"]));
                            work.told(&mut out);
                            let call = text(&block["id"]);
                            out.push(Line::Agent { call, name });
                        }
                        Some("tool_use") => work.steps.push(Step::new(block)),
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
                let text = said(e);
                let files = pictures_in(e).into_iter().map(|(file, _)| file);
                let answers = content.as_array().into_iter().flatten();
                if answers.into_iter().any(|b| b["type"] == "tool_result") {
                    work.seen.extend(files);
                    answered(e, &mut work, &mut out);
                    continue;
                }
                if text.starts_with("[Request interrupted") {
                    work.told(&mut out);
                    out.push(Line::Work(t!("history.interrupted").into()));
                } else if by_you(&e["origin"]) {
                    yours(text, files.collect(), &mut work, &mut out);
                }
            }
            // What you wrote while Claude was working.
            Some("attachment")
                if e["attachment"]["type"] == "queued_command"
                    && by_you(&e["attachment"]["origin"]) =>
            {
                let files = pictures_in(e).into_iter().map(|(file, _)| file);
                yours(said(e), files.collect(), &mut work, &mut out);
            }
            _ => {}
        }
    }
    work.told(&mut out);
    out
}

/// What you sent: your words, and then your pictures.
fn yours(text: String, files: Vec<PathBuf>, work: &mut Work, out: &mut Vec<Line>) {
    if text.is_empty() && files.is_empty() {
        return;
    }
    work.told(out);
    if !text.is_empty() {
        out.push(Line::You(text));
    }
    if !files.is_empty() {
        out.push(Line::Pictures { yours: true, files });
    }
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
    let answer = crate::console::plain(part("local-command-stdout")?);
    let answer: Vec<&str> = answer
        .lines()
        .map(|l| l.trim_matches(|c: char| c.is_whitespace() || "⛁⛀⛶⛝".contains(c)))
        .filter(|l| !l.is_empty())
        .collect();
    (!answer.is_empty()).then(|| Line::Work(plain(&answer.join("\n"))))
}

/// Text without its marks for pictures, or with a word in their place when they are not shown.
fn pictures(text: &str, shown: bool) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("[Image #") {
        let Some(end) = rest[at..].find(']') else {
            break;
        };
        out.push_str(&rest[..at]);
        if !shown {
            out.push_str(t!("history.picture"));
        }
        rest = &rest[at + end + 1..];
    }
    out + rest
}

fn by_you(origin: &Value) -> bool {
    origin["kind"].as_str().is_none_or(|kind| kind == "human")
}

/// The words of a message of yours, without what Claude Code adds to it.
fn said(entry: &Value) -> String {
    let content = match &entry["attachment"]["prompt"] {
        Value::Null => &entry["message"]["content"],
        prompt => prompt,
    };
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
    let text = unwrapped(&text);
    let text = text.trim();
    // Commands, their output and notices of background tasks.
    if text.starts_with('<') {
        return String::new();
    }
    let shown = !pictures_in(entry).is_empty();
    pictures(&clean(text), shown).trim().to_string()
}

/// Without the marks Claude Code puts around what was pasted.
fn unwrapped(text: &str) -> String {
    let mut out = text.to_string();
    for mark in ["<pasted_content", "</pasted_content"] {
        while let Some(start) = out.find(mark)
            && let Some(end) = out[start..].find('>')
        {
            out.replace_range(start..=start + end, "");
        }
    }
    out
}

/// As it was written, but for what would deceive the eye. Tabs stay: code may need them.
pub fn clean(text: &str) -> String {
    let text = text.trim().replace("\r\n", "\n");
    let parts: Vec<String> = text.split('\t').map(crate::sessions::visible).collect();
    parts.join("\t")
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

#[cfg(test)]
mod tests {
    use super::*;

    /// `PADLAB_FILE=…jsonl cargo test -- --ignored reads_a_file --nocapture`: only how much of each kind.
    #[test]
    #[ignore = "reads one of your conversations"]
    fn reads_a_file() {
        let file = std::env::var("PADLAB_FILE").expect("PADLAB_FILE says which");
        let since = std::time::Instant::now();
        let page = read(Path::new(&file));
        let of = |is: fn(&Line) -> bool| page.lines.iter().filter(|l| is(l)).count();
        println!(
            "you {} · claude {} · steps {} · things {} · in {:?}",
            of(|l| matches!(l, Line::You(_))),
            of(|l| matches!(l, Line::Claude(_))),
            of(|l| matches!(l, Line::Steps(_) | Line::Work(_))),
            page.things.len(),
            since.elapsed()
        );
    }
    use serde_json::json;

    fn user(text: &str) -> Value {
        json!({"type": "user", "message": {"content": text}, "cwd": "/work/shop",
            "timestamp": "2026-01-02T03:04:05.000Z", "entrypoint": "cli"})
    }

    /// An entry in its place: its id, and the one it goes after.
    fn placed(mut entry: Value, id: &str, after: &str) -> Value {
        entry["uuid"] = id.into();
        entry["parentUuid"] = if after.is_empty() {
            Value::Null
        } else {
            after.into()
        };
        entry
    }

    #[test]
    fn what_you_went_back_from_is_not_shown() {
        let says = |text: &str| claude(&json!([{"type": "text", "text": text}]));
        let tool = |id: &str| claude(&json!([{"type": "tool_use", "id": id, "name": "Bash"}]));
        let changed =
            |by: &str| json!({"type": "file-history-delta", "messageId": by, "trackingPath": "a"});
        let entries = vec![
            placed(user("one"), "1", ""),
            // Two tools at once are two branches of the same answer.
            placed(tool("x"), "2", "1"),
            placed(tool("y"), "3", "2"),
            placed(says("done"), "4", "2"),
            placed(user("two"), "5", "4"),
            placed(says("wrong"), "6", "5"),
            changed("6"),
            placed(user("two, better"), "7", "4"),
            placed(says("right"), "8", "7"),
        ];
        let kept = standing(entries.clone());
        let ids: Vec<_> = kept.iter().filter_map(|e| e["uuid"].as_str()).collect();
        assert_eq!(ids, ["1", "2", "3", "4", "7", "8"]);
        assert!(sent(&kept).iter().all(|s| !s.edits), "it was undone too");
        // Until there is something in its place, it stands.
        assert_eq!(standing(entries[..6].to_vec()).len(), 6);
        // The first one of all, too; and a summary goes on from what it sums up.
        let mut summary = placed(
            json!({"type": "system", "subtype": "compact_boundary"}),
            "c",
            "",
        );
        summary["logicalParentUuid"] = "b".into();
        let again = vec![
            placed(user("no"), "0", ""),
            placed(user("yes"), "a", ""),
            placed(says("ok"), "b", "a"),
            summary,
            placed(user("next"), "d", "c"),
        ];
        assert_eq!(standing(again.clone()).len(), 4);
        // Summed up to «yes», which stays; and then from it on.
        let mut up_to = again.clone();
        up_to[3]["logicalParentUuid"] = "0".into();
        let stays = json!({"preservedSegment": {"headUuid": "a", "tailUuid": "b"}});
        up_to[3]["compactMetadata"] = stays;
        assert_eq!(standing(up_to).len(), 4);
        let mut from = again;
        from[1]["parentUuid"] = "0".into();
        from[3]["logicalParentUuid"] = "0".into();
        assert_eq!(standing(from).len(), 5);
    }

    #[test]
    fn lists_your_messages_and_what_waits() {
        let queue = |what: &str, text: &str| json!({"type": "queue-operation", "operation": what, "content": text});
        let amid = |text: &str| json!({"type": "attachment", "timestamp": "2026-01-02T03:05:00.000Z", "attachment": {"type": "queued_command", "prompt": text}});
        let entries = [
            user("fix it"),
            queue("enqueue", "and the page"),
            queue("enqueue", "<task-notification>\nx"),
            queue("remove", "and the page"),
            amid("and the page"),
            json!({"type": "file-history-delta", "messageId": "x"}),
            user("\n\n<pasted_content id=\"4e\">\none\ntwo\n</pasted_content id=\"4e\">\n"),
            queue("enqueue", "taken back"),
            queue("popAll", "taken back"),
            queue("enqueue", "later"),
        ];
        let list = sent(&entries);
        let got: Vec<_> = list.iter().map(|s| (&*s.text, s.waits, s.edits)).collect();
        let want = [
            ("fix it", false, true),
            ("and the page", false, false),
            ("one\ntwo", false, false),
            ("later", true, false),
        ];
        assert_eq!(got, want);
        assert!(lines(&entries).contains(&Line::You("one\ntwo".into())));
    }

    #[test]
    fn finds_what_you_wrote_in_a_folder() {
        let line = |text: &str, folder: &str, at: u64| {
            json!({"display": text, "project": folder, "timestamp": at}).to_string()
        };
        let history = [
            line("fix it", "/work/shop", 1),
            line("other", "/work", 2),
            line("/model", "/work/shop", 3),
            line("see [Pasted text #1 +9 lines]", "/work/shop", 4),
            line("go on", "/work/shop", 5),
            line("fix it", "/work/shop", 6),
        ];
        let list = written_in(&history.join("\n"), Path::new("/work/shop"));
        let got: Vec<_> = list.iter().map(|s| (&*s.text, s.at)).collect();
        assert_eq!(got, [("fix it", 6), ("go on", 5)]);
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
        let mut said = lines(&entries);
        let Some(Line::Steps(steps)) = said.get(3).cloned() else {
            panic!("{said:?}")
        };
        let ran = crate::i18n::plural("history.ran", 1);
        let work = Line::Work(match crate::i18n::lang() {
            crate::i18n::Lang::Es => format!("Editó 1 archivo · {ran}"),
            crate::i18n::Lang::En => format!("Edited 1 file · {ran}"),
        });
        said[3] = Line::Work(crate::steps::summary(&steps));
        assert_eq!(
            said,
            [
                Line::You("Fix it".into()),
                Line::You("/model opus".into()),
                Line::Work("Set to Opus\n13% used".into()),
                work,
                Line::You(format!("{} look", t!("history.picture"))),
                Line::You("and hurry".into()),
                Line::Claude("## Done\n**Two** things in `a`:\n- one\n```\nlet **x**;\n```".into()),
            ]
        );
    }

    #[test]
    fn an_answer_finds_its_step_after_other_words() {
        let entries = [
            claude(&json!([{"type": "tool_use", "id": "a", "name": "Bash",
                "input": {"command": "make"}}])),
            claude(&json!([{"type": "text", "text": "Meanwhile"}])),
            json!({"type": "user", "message": {"content": [
                {"type": "tool_result", "tool_use_id": "a", "content": "no", "is_error": true}]}}),
        ];
        let said = lines(&entries);
        let Some(Line::Steps(steps)) = said.first() else {
            panic!("{said:?}")
        };
        assert_eq!(
            (steps[0].went, &*steps[0].out),
            (crate::steps::Went::Failed, "no")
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
        // One of an agent, once it is yours.
        let file = find(&config, "script").expect("its file");
        adopt(&file, "Look for flights").expect("marked");
        let taken = past(&file, &config).map(|p| p.title);
        std::fs::remove_dir_all(&root).unwrap_or_default();
        let titles: Vec<&str> = list.iter().map(|p| p.title.as_str()).collect();
        assert_eq!(titles, ["add a cart", "Hello"]);
        assert_eq!(taken, Some("Look for flights".into()));
        assert_eq!((&*list[0].you, &*list[0].claude), ("Later", "Done."));
        assert_eq!(list[0].folder, Path::new("/work/shop"));
        assert_eq!(said.map(|p| p.lines), Some(vec![Line::You("Hello".into())]));
    }

    #[cfg(unix)]
    #[test]
    fn a_moved_project_is_listed_once() {
        let root = std::env::temp_dir().join(format!("padlab-moved-{}", std::process::id()));
        let projects = root.join("projects");
        std::fs::create_dir_all(projects.join("old")).unwrap();
        std::fs::write(projects.join("old/a.jsonl"), "{}").unwrap();
        std::os::unix::fs::symlink("old", projects.join("new")).unwrap();
        assert_eq!(transcripts(&root).len(), 1);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn shows_the_pictures_each_one_sent() {
        assert_eq!(from_base64("aGk="), b"hi");
        assert_eq!(from_base64("aGkh"), b"hi!");
        let image = json!({"type": "image",
            "source": {"type": "base64", "media_type": "image/png", "data": "aGk="}});
        let mut mine = user("");
        mine["uuid"] = json!(format!("test-{}", std::process::id()));
        mine["message"]["content"] = json!([{"type": "text", "text": "[Image #1] look"}, image]);
        let mut seen = user("");
        seen["uuid"] = json!("../../bad");
        seen["message"]["content"] = json!([{"type": "tool_result", "content": [image]}]);
        let step = json!([{"type": "tool_use", "name": "Bash",
            "input": {"command": "ls", "description": "List files"}}]);
        let entries = [mine, seen, claude(&step)];
        let said = lines(&entries);
        let Line::Pictures { yours: true, files } = &said[1] else {
            panic!("{said:?}")
        };
        assert_eq!(said[0], Line::You("look".into()));
        assert_eq!(said.len(), 3, "a name that leaves the folder is not used");
        save_pictures(&entries, &said);
        let kept = std::fs::read(&files[0]).unwrap_or_default();
        let _ = std::fs::remove_file(&files[0]);
        assert_eq!(kept, b"hi");
        assert_eq!(doing(&entries), Some("List files".into()));
        assert_eq!(doing(&entries[..1]), None);
    }

    #[test]
    fn knows_what_you_put_aside() {
        let root = std::env::temp_dir().join(format!("padlab-aside-{}", std::process::id()));
        let folder = root.join("projects/one");
        let job = root.join("jobs/bbbbbbbb");
        std::fs::create_dir_all(&job).unwrap_or_default();
        let state = json!({"sessionId": "cccccccc-1", "resumeSessionId": "dddddddd-1"});
        std::fs::write(job.join("state.json"), state.to_string()).unwrap_or_default();
        let write = |id: &str, kind: Option<&str>, mark: Option<(bool, &str)>| {
            std::fs::create_dir_all(folder.join(id)).unwrap_or_default();
            let said = json!({"type": "user", "cwd": "/work", "sessionKind": kind,
                "timestamp": "2026-12-22T10:00:00.000Z", "message": {"content": "hi"}});
            let file = folder.join(format!("{id}.jsonl"));
            std::fs::write(file, said.to_string()).unwrap_or_default();
            if let Some((archived, at)) = mark {
                let mark = json!({"archived": archived, "at": at, "by": "cli"});
                let file = folder.join(id).join("archived.json");
                std::fs::write(file, mark.to_string()).unwrap_or_default();
            }
        };
        let bg = Some("bg");
        let (before, after) = ("2026-12-22T09:00:00.000Z", "2026-12-22T11:00:00.000Z");
        write("aaaaaaaa-1", bg, None);
        write("bbbbbbbb-1", bg, None);
        write("cccccccc-1", bg, None);
        write("dddddddd-1", bg, None);
        write("eeeeeeee-1", None, None);
        write("ffffffff-1", None, Some((true, after)));
        write("ffffffff-2", None, Some((true, before)));
        write("ffffffff-3", bg, Some((false, after)));
        let by_us = [("aaaaaaaa-2", true), ("aaaaaaaa-3", false)].map(|(id, archived)| {
            write(id, bg, None);
            put_aside(&folder.join(format!("{id}.jsonl")), archived).is_ok()
        });
        let mut list = list(std::slice::from_ref(&root));
        let unknown = Listed::of(&root.join("none")).has("aaaaaaaa-1");
        std::fs::remove_dir_all(&root).unwrap_or_default();
        list.sort_by(|a, b| a.id.cmp(&b.id));
        let away: Vec<_> = list.iter().map(|p| p.away).collect();
        let (archived, removed) = (Some(Away::Archived), Some(Away::Removed));
        let none = None;
        assert_eq!(
            away,
            [
                removed, archived, none, none, none, none, none, archived, none, none
            ]
        );
        assert_eq!(by_us, [true, true]);
        assert!(unknown, "without the list nothing is hidden");
    }
}
