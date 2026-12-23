//! A conversation ready to draw: its Markdown in blocks, and the things in it you can use (links,
//! files, code and pictures).

use std::path::{Path, PathBuf};

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

use crate::changes::{Changes, Row};
use crate::history::Line;
use crate::status::Status;
use crate::steps::{Did, Step, Went};
use crate::subagents::{Agent, State};

/// Something in a conversation to open, enlarge or copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Thing {
    /// A web address.
    Link(String),
    /// A file of this computer.
    File(PathBuf),
    Code(String),
    Picture(PathBuf),
    /// A subagent, by its conversation.
    Agent(PathBuf),
    /// What Claude did between two messages.
    Steps(Vec<Step>),
}

/// A piece of text in one style.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    /// Which of the page's things it leads to.
    pub thing: Option<usize>,
}

pub type Text = Vec<Span>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Text(Text),
    Heading(u8, Text),
    /// An item of a list, with its bullet or number (none in its next paragraphs).
    Item {
        depth: usize,
        mark: String,
        text: Text,
    },
    Quote(Text),
    Code {
        language: String,
        text: String,
        thing: usize,
    },
    /// Its rows; the first one is the header.
    Table(Vec<Vec<Text>>),
    Rule,
    Pictures(Vec<usize>),
    /// Lines of a file, as they are.
    Lines(String),
    /// A subagent: not to be opened while its conversation is not found.
    Agent(Agent, Option<usize>),
    /// How many more subagents run than are shown.
    More(usize),
    /// What Claude did between two messages, in short.
    Steps(Vec<Step>, usize),
    /// Rows of a file that changed. Only the first piece of a file can be in focus.
    Diff(Vec<Row>, Option<usize>),
    /// The name of a file with its added and removed rows, and something about it.
    File {
        path: String,
        added: usize,
        removed: usize,
        note: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    You,
    Claude,
    /// What Claude did in between.
    Work,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub who: Who,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    /// What was said, as it was written.
    pub lines: Vec<Line>,
    /// The same, one for each line, to draw it; and then, the subagents that are running.
    pub messages: Vec<Message>,
    pub things: Vec<Thing>,
    /// What Claude is doing now, if it is working.
    pub now: Option<String>,
    /// Your messages, to go back to one or to write it again.
    pub sent: Vec<crate::history::Sent>,
    /// How the conversation is set.
    pub status: Status,
}

/// How many running subagents are listed at the end of the conversation.
const RUNNING: usize = 6;

impl Page {
    pub fn new(lines: Vec<Line>, now: Option<String>) -> Self {
        Page::with_agents(lines, now, &[], false)
    }

    /// `last` shows the subagents that are running after the last message, not where they started.
    pub fn with_agents(
        mut lines: Vec<Line>,
        now: Option<String>,
        agents: &[Agent],
        last: bool,
    ) -> Self {
        let runs = |call: &str| {
            let agent = agents.iter().find(|a| a.call == call);
            agent.is_some_and(|a| a.state == State::Running)
        };
        lines.retain(|l| !matches!(l, Line::Agent { call, .. } if last && runs(call)));
        let mut things = Vec::new();
        let mut messages: Vec<Message> = lines
            .iter()
            .map(|l| message(l, &mut things, agents))
            .collect();
        let running = agents.iter().filter(|a| a.state == State::Running);
        let running: Vec<&Agent> = running.filter(|_| last).collect();
        if !running.is_empty() {
            let shown = running.iter().take(RUNNING);
            let mut blocks: Vec<Block> = shown.map(|a| card(a, &mut things)).collect();
            if running.len() > RUNNING {
                blocks.push(Block::More(running.len() - RUNNING));
            }
            messages.push(Message {
                who: Who::Work,
                blocks,
            });
        }
        Page {
            lines,
            messages,
            things,
            now,
            sent: Vec::new(),
            status: Status::default(),
        }
    }

    /// A text file, in pieces so that only what is seen is drawn.
    pub fn of_file(file: &Path, text: &str) -> Self {
        let kind = file.extension().unwrap_or_default().to_string_lossy();
        let mut things = Vec::new();
        let blocks = if ["md", "markdown"].contains(&&*kind.to_lowercase()) {
            markdown(text, &mut things)
        } else {
            let lines: Vec<&str> = text.lines().collect();
            let pieces = lines.chunks(40).map(|c| Block::Lines(c.join("\n")));
            pieces.collect()
        };
        let message = |block| Message {
            who: Who::Claude,
            blocks: vec![block],
        };
        Page {
            lines: vec![Line::Claude(text.to_string())],
            messages: blocks.into_iter().map(message).collect(),
            things,
            now: None,
            sent: Vec::new(),
            status: Status::default(),
        }
    }

    /// Each step whole: the command and what it answered, or the file and what changed in it.
    pub fn of_steps(steps: &[Step]) -> Self {
        let mut things = Vec::new();
        let mut messages = Vec::new();
        let mut words = Vec::new();
        for step in steps {
            let mut blocks = Vec::new();
            match step.did {
                Did::Edited => {
                    let (added, removed) = crate::changes::count(&step.rows);
                    messages.push(message_of(Block::File {
                        path: step.what.clone(),
                        added,
                        removed,
                        note: how(step).into(),
                    }));
                    messages.extend(diff(&step.rows, &mut things).into_iter().map(message_of));
                }
                Did::Ran => {
                    let mark = Span {
                        text: how(step).into(),
                        bold: true,
                        ..Span::default()
                    };
                    let note = Span {
                        text: format!("  {}", step.note),
                        ..Span::default()
                    };
                    blocks.push(Block::Text(vec![mark, note]));
                    blocks.push(code(t!("page.command"), &step.what, &mut things));
                }
                Did::Read | Did::Used => {
                    let key = match step.did {
                        Did::Read => t!("page.read", file = step.title()),
                        _ => t!("page.used", tool = step.title()),
                    };
                    blocks.push(Block::Text(vec![Span {
                        text: key,
                        ..Span::default()
                    }]));
                }
            }
            if !step.out.is_empty() {
                blocks.push(code(t!("page.answer"), &step.out, &mut things));
            }
            words.push(match step.did {
                Did::Edited => written(&step.what, &step.rows),
                _ => format!("{}\n{}", step.what, step.out),
            });
            messages.extend(blocks.into_iter().map(message_of));
        }
        Page {
            lines: vec![Line::Claude(words.join("\n\n"))],
            messages,
            things,
            ..Page::default()
        }
    }

    /// What a branch changes, file by file.
    pub fn of_changes(changes: &Changes) -> Self {
        let mut things = Vec::new();
        let files = changes.files.len();
        let sum = |of: fn(&crate::changes::File) -> usize| changes.files.iter().map(of).sum();
        let (added, removed): (usize, usize) = (sum(|f| f.added), sum(|f| f.removed));
        let about = match &changes.from {
            Some(from) => t!("page.changes_from", branch = changes.branch, from = from),
            None => t!("page.changes_unsaved", branch = changes.branch),
        };
        let mut messages = vec![message_of(Block::File {
            path: about,
            added,
            removed,
            note: crate::i18n::plural("page.files", files),
        })];
        let mut words = Vec::new();
        for file in &changes.files {
            messages.push(message_of(Block::File {
                path: file.path.clone(),
                added: file.added,
                removed: file.removed,
                note: file.note.unwrap_or_default().into(),
            }));
            messages.extend(diff(&file.rows, &mut things).into_iter().map(message_of));
            words.push(written(&file.path, &file.rows));
        }
        if changes.cut {
            messages.push(message_of(Block::Text(vec![Span {
                text: t!("page.changes_cut").into(),
                ..Span::default()
            }])));
        }
        Page {
            lines: vec![Line::Claude(words.join("\n\n"))],
            messages,
            things,
            ..Page::default()
        }
    }

    /// A command and what it has answered so far.
    pub fn of_run(command: &str, text: &str) -> Self {
        let mut things = Vec::new();
        let mut messages = vec![message_of(code(t!("page.command"), command, &mut things))];
        let lines: Vec<&str> = text.lines().collect();
        let pieces = lines.chunks(40);
        messages.extend(pieces.map(|p| message_of(Block::Lines(p.join("\n")))));
        Page {
            lines: vec![Line::Claude(text.to_string())],
            messages,
            things,
            ..Page::default()
        }
    }

    /// The commands Claude ran, the last one first.
    pub fn commands(&self) -> Vec<String> {
        let steps = self.lines.iter().rev().filter_map(|l| match l {
            Line::Steps(steps) => Some(steps.iter().rev()),
            _ => None,
        });
        let ran = steps.flatten().filter(|s| s.did == Did::Ran);
        ran.map(|s| s.what.clone()).collect()
    }

    /// The last thing Claude said.
    pub fn answer(&self) -> Option<&str> {
        self.lines.iter().rev().find_map(|line| match line {
            Line::Claude(text) => Some(&**text),
            _ => None,
        })
    }
}

fn message_of(block: Block) -> Message {
    Message {
        who: Who::Claude,
        blocks: vec![block],
    }
}

fn how(step: &Step) -> &'static str {
    match (step.did, step.went) {
        (_, Went::Running) => t!("page.running"),
        (_, Went::Failed) => t!("page.failed"),
        (Did::Edited, Went::Done) => t!("page.edited"),
        (_, Went::Done) => t!("page.ran"),
    }
}

fn code(name: &str, text: &str, things: &mut Vec<Thing>) -> Block {
    things.push(Thing::Code(text.to_string()));
    Block::Code {
        language: name.into(),
        text: text.into(),
        thing: things.len() - 1,
    }
}

/// A file and its rows, as text.
fn written(path: &str, rows: &[Row]) -> String {
    let rows: Vec<String> = rows.iter().map(Row::line).collect();
    format!("{path}\n{}", rows.join("\n"))
}

/// Rows in pieces, so that only what is seen is drawn.
fn diff(rows: &[Row], things: &mut Vec<Thing>) -> Vec<Block> {
    if rows.is_empty() {
        return Vec::new();
    }
    let lines: Vec<String> = rows.iter().map(Row::line).collect();
    things.push(Thing::Code(lines.join("\n")));
    let thing = things.len() - 1;
    let piece = |(i, rows): (usize, &[Row])| Block::Diff(rows.into(), (i == 0).then_some(thing));
    rows.chunks(40).enumerate().map(piece).collect()
}

fn card(agent: &Agent, things: &mut Vec<Thing>) -> Block {
    things.push(Thing::Agent(agent.file.clone()));
    Block::Agent(agent.clone(), Some(things.len() - 1))
}

fn message(line: &Line, things: &mut Vec<Thing>, agents: &[Agent]) -> Message {
    let words = |text: &str, things: &mut Vec<Thing>| {
        let span = Span {
            text: text.to_string(),
            ..Span::default()
        };
        vec![Block::Text(with_links(vec![span], things))]
    };
    let (who, blocks) = match line {
        Line::You(text) => (Who::You, words(text, things)),
        Line::Claude(text) => (Who::Claude, markdown(text, things)),
        Line::Work(text) => (Who::Work, words(text, things)),
        Line::Steps(steps) => {
            things.push(Thing::Steps(steps.clone()));
            let block = Block::Steps(steps.clone(), things.len() - 1);
            (Who::Work, vec![block])
        }
        Line::Agent { call, name } => {
            let block = match agents.iter().find(|a| a.call == *call) {
                Some(agent) => card(agent, things),
                // It is just starting, or it was deleted.
                None => Block::Text(vec![Span {
                    text: name.clone(),
                    ..Span::default()
                }]),
            };
            (Who::Work, vec![block])
        }
        Line::Pictures { yours, files } => {
            let first = things.len();
            things.extend(files.iter().cloned().map(Thing::Picture));
            let who = if *yours { Who::You } else { Who::Claude };
            (who, vec![Block::Pictures((first..things.len()).collect())])
        }
    };
    Message { who, blocks }
}

fn markdown(text: &str, things: &mut Vec<Thing>) -> Vec<Block> {
    let mut reader = Reader::new(things);
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for event in Parser::new_ext(text, options) {
        reader.take(event);
    }
    reader.end_text();
    reader.blocks
}

/// The start of a text, in blocks: what a summary has room for. And whether that is all.
pub fn start(text: &str) -> (Page, bool) {
    let mut page = Page::new(vec![Line::Claude(text.to_string())], None);
    let mut whole = true;
    for block in page.messages.iter_mut().flat_map(|m| &mut m.blocks) {
        match block {
            Block::Table(rows) if rows.len() > 5 => {
                rows.truncate(5);
                whole = false;
            }
            Block::Code { text, .. } if text.lines().count() > 5 => {
                *text = text.lines().take(5).collect::<Vec<_>>().join("\n");
                whole = false;
            }
            _ => {}
        }
    }
    (page, whole)
}

/// The words alone, without Markdown's marks: a line for each block.
pub fn plain(text: &str) -> String {
    let words = |t: &Text| t.iter().map(|s| &*s.text).collect::<String>();
    let line = |block: &Block| match block {
        Block::Text(t) | Block::Heading(_, t) | Block::Quote(t) => Some(words(t)),
        Block::Item { mark, text, .. } => Some(format!("{mark} {}", words(text)).trim().into()),
        Block::Code { text, .. } | Block::Lines(text) => Some(text.clone()),
        Block::Table(rows) => {
            let row = |r: &Vec<Text>| r.iter().map(words).collect::<Vec<_>>().join(" · ");
            Some(rows.iter().map(row).collect::<Vec<_>>().join("\n"))
        }
        _ => None,
    };
    let blocks = markdown(text, &mut Vec::new());
    let lines: Vec<String> = blocks.iter().filter_map(line).collect();
    lines.join("\n")
}

/// How much of a file is read.
const FILE: u64 = 256 << 10;

/// The text of a file, if it is one: its start when it is long, and whether that is all.
pub fn text_of(file: &Path) -> std::io::Result<Option<(String, bool)>> {
    use std::io::Read;
    if !file.metadata()?.is_file() {
        return Ok(None);
    }
    let mut data = Vec::new();
    let mut open = std::fs::File::open(file)?.take(FILE + 1);
    open.read_to_end(&mut data)?;
    let whole = data.len() as u64 <= FILE;
    data.truncate(FILE as usize);
    let text = match std::str::from_utf8(&data) {
        Ok(text) => text,
        // The cut may fall inside a letter.
        Err(e) if !whole && data.len() - e.valid_up_to() < 4 => {
            std::str::from_utf8(&data[..e.valid_up_to()]).unwrap_or_default()
        }
        Err(_) => return Ok(None),
    };
    if text.contains('\0') {
        return Ok(None);
    }
    Ok(Some((crate::history::clean(text), whole)))
}

struct Reader<'a> {
    things: &'a mut Vec<Thing>,
    blocks: Vec<Block>,
    text: Text,
    style: Span,
    heading: Option<u8>,
    quotes: usize,
    /// The open lists, each with its next number if it has them.
    lists: Vec<Option<u64>>,
    mark: String,
    /// The language and text of the code being read.
    code: Option<(String, String)>,
    table: Option<Vec<Vec<Text>>>,
    /// The picture being read: what is said about it is not drawn.
    picture: bool,
}

impl<'a> Reader<'a> {
    fn new(things: &'a mut Vec<Thing>) -> Self {
        Reader {
            things,
            blocks: Vec::new(),
            text: Vec::new(),
            style: Span::default(),
            heading: None,
            quotes: 0,
            lists: Vec::new(),
            mark: String::new(),
            code: None,
            table: None,
            picture: false,
        }
    }

    fn take(&mut self, event: Event) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => self.write(&text),
            Event::Code(text) => {
                let thing = self.style.thing.or_else(|| {
                    let found = target(&text)?;
                    self.things.push(found);
                    Some(self.things.len() - 1)
                });
                self.text.push(Span {
                    text: text.into_string(),
                    code: true,
                    thing,
                    ..self.style.clone()
                });
            }
            Event::SoftBreak | Event::HardBreak => self.write("\n"),
            Event::Rule => {
                self.end_text();
                self.blocks.push(Block::Rule);
            }
            Event::TaskListMarker(done) => self.mark = if done { "☑" } else { "☐" }.into(),
            _ => {}
        }
    }

    fn write(&mut self, text: &str) {
        if self.picture {
            return;
        }
        if let Some((_, code)) = &mut self.code {
            code.push_str(text);
            return;
        }
        // In one piece again: an address may come in several.
        let same = |s: &Span| {
            let style = Span {
                text: String::new(),
                ..s.clone()
            };
            style == self.style
        };
        match self.text.last_mut().filter(|s| same(s)) {
            Some(last) => last.text.push_str(text),
            None => self.text.push(Span {
                text: text.to_string(),
                ..self.style.clone()
            }),
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Heading { level, .. } => {
                self.end_text();
                self.heading = Some(level as u8);
            }
            Tag::BlockQuote(_) => {
                self.end_text();
                self.quotes += 1;
            }
            Tag::List(first) => {
                self.end_text();
                self.lists.push(first);
            }
            Tag::Item => {
                self.end_text();
                self.mark = match self.lists.last_mut() {
                    Some(Some(number)) => {
                        *number += 1;
                        format!("{}.", *number - 1)
                    }
                    _ => "•".into(),
                };
            }
            Tag::CodeBlock(kind) => {
                self.end_text();
                let language = match kind {
                    CodeBlockKind::Fenced(name) => name.into_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((language, String::new()));
            }
            Tag::Table(_) => {
                self.end_text();
                self.table = Some(Vec::new());
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(rows) = &mut self.table {
                    rows.push(Vec::new());
                }
            }
            Tag::Emphasis => self.style.italic = true,
            Tag::Strong => self.style.bold = true,
            Tag::Strikethrough => self.style.strike = true,
            Tag::Link { dest_url, .. } => {
                if let Some(thing) = target(&dest_url) {
                    self.things.push(thing);
                    self.style.thing = Some(self.things.len() - 1);
                }
            }
            Tag::Image { dest_url, .. } => match target(&dest_url) {
                Some(Thing::File(file)) if is_picture(&file) => {
                    self.end_text();
                    self.things.push(Thing::Picture(file));
                    let at = self.things.len() - 1;
                    self.blocks.push(Block::Pictures(vec![at]));
                    self.picture = true;
                }
                // One on the web is not downloaded by itself: it opens in the browser.
                Some(thing) => {
                    self.things.push(thing);
                    self.style.thing = Some(self.things.len() - 1);
                }
                None => {}
            },
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::Item => self.end_text(),
            TagEnd::Heading(_) => {
                self.end_text();
                self.heading = None;
            }
            TagEnd::BlockQuote(_) => {
                self.end_text();
                self.quotes = self.quotes.saturating_sub(1);
            }
            TagEnd::List(_) => {
                self.end_text();
                self.lists.pop();
            }
            TagEnd::CodeBlock => {
                if let Some((language, text)) = self.code.take() {
                    let text = text.trim_end_matches('\n').to_string();
                    self.things.push(Thing::Code(text.clone()));
                    self.blocks.push(Block::Code {
                        language,
                        text,
                        thing: self.things.len() - 1,
                    });
                }
            }
            TagEnd::TableCell => {
                let cell = with_links(std::mem::take(&mut self.text), self.things);
                if let Some(row) = self.table.as_mut().and_then(|t| t.last_mut()) {
                    row.push(cell);
                }
            }
            TagEnd::Table => self.blocks.extend(self.table.take().map(Block::Table)),
            TagEnd::Emphasis => self.style.italic = false,
            TagEnd::Strong => self.style.bold = false,
            TagEnd::Strikethrough => self.style.strike = false,
            TagEnd::Link => self.style.thing = None,
            TagEnd::Image => {
                self.style.thing = None;
                self.picture = false;
            }
            _ => {}
        }
    }

    fn end_text(&mut self) {
        let text = std::mem::take(&mut self.text);
        if text.iter().all(|s| s.text.trim().is_empty()) {
            return;
        }
        let text = with_links(text, self.things);
        self.blocks.push(if let Some(level) = self.heading {
            Block::Heading(level, text)
        } else if !self.lists.is_empty() {
            Block::Item {
                depth: self.lists.len(),
                mark: std::mem::take(&mut self.mark),
                text,
            }
        } else if self.quotes > 0 {
            Block::Quote(text)
        } else {
            Block::Text(text)
        });
    }
}

/// What a link leads to. Only web and mail addresses and files that exist: anything else could
/// start an app.
fn target(to: &str) -> Option<Thing> {
    let to = to.trim();
    if to.chars().any(char::is_control) {
        return None;
    }
    let lower = to.to_lowercase();
    if ["https://", "http://", "mailto:"]
        .iter()
        .any(|s| lower.starts_with(s) && lower.len() > s.len())
    {
        return (!to.contains(char::is_whitespace)).then(|| Thing::Link(to.to_string()));
    }
    let path = to.strip_prefix("file://").unwrap_or(to);
    let path = match path.strip_prefix("~/") {
        Some(rest) => crate::folders::home().join(rest),
        None => PathBuf::from(path),
    };
    if !path.is_absolute() {
        return None;
    }
    if path.exists() {
        return Some(Thing::File(path));
    }
    // With its line: /a/b.rs:12
    let text = path.to_string_lossy();
    let bare = text.trim_end_matches(|c: char| c.is_ascii_digit() || c == ':');
    (bare.len() < text.len() && Path::new(bare).exists()).then(|| Thing::File(bare.into()))
}

/// Whether it is a picture PadLab can show.
pub fn is_picture(file: &Path) -> bool {
    let kind = file.extension().unwrap_or_default().to_string_lossy();
    ["png", "jpg", "jpeg", "gif", "webp"].contains(&&*kind.to_lowercase())
}

/// Addresses written as they are become links too.
fn with_links(text: Text, things: &mut Vec<Thing>) -> Text {
    let mut out = Vec::new();
    for span in text {
        if span.thing.is_some() || span.code {
            out.push(span);
            continue;
        }
        let mut rest = &*span.text;
        let mut push = |text: &str, thing: Option<usize>| {
            if !text.is_empty() {
                out.push(Span {
                    text: text.to_string(),
                    thing,
                    ..span.clone()
                });
            }
        };
        while let Some((start, end)) = address(rest) {
            push(&rest[..start], None);
            things.push(Thing::Link(rest[start..end].to_string()));
            push(&rest[start..end], Some(things.len() - 1));
            rest = &rest[end..];
        }
        push(rest, None);
    }
    out
}

/// Where the first web address of a text starts and ends.
fn address(text: &str) -> Option<(usize, usize)> {
    let mut from = 0;
    loop {
        let start = ["https://", "http://"]
            .iter()
            .filter_map(|s| text[from..].find(s))
            .min()?
            + from;
        let all = &text[start..];
        let end = all.find(|c: char| c.is_whitespace() || "<>\"`|«»“”".contains(c));
        let mut url = &all[..end.unwrap_or(all.len())];
        // What closes the sentence is not part of it.
        loop {
            let open = url.matches('(').count() >= url.matches(')').count();
            let cut = url.strip_suffix(|c: char| ".,;:!?'*]}…".contains(c) || (c == ')' && !open));
            match cut {
                Some(shorter) => url = shorter,
                None => break,
            }
        }
        if !url.ends_with("//") {
            return Some((start, start + url.len()));
        }
        from = start + url.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(text: &str) -> Page {
        Page::new(vec![Line::Claude(text.into())], None)
    }

    fn words(text: &[Span]) -> String {
        text.iter().map(|s| &*s.text).collect()
    }

    #[test]
    fn reads_markdown_in_blocks() {
        let page = page(
            "## Done\n**Two** `a` things:\n\n- one\n  1. inner\n- [x] two\n\n> said\n\n---\n\
             ```rust\nlet a = 1;\n\tb\n```\n| A | B |\n|---|---|\n| 1 | **2** |\n",
        );
        let blocks = &page.messages[0].blocks;
        assert!(matches!(&blocks[0], Block::Heading(2, t) if words(t) == "Done"));
        let Block::Text(text) = &blocks[1] else {
            panic!("{blocks:?}")
        };
        assert_eq!(words(text), "Two a things:");
        assert!(text[0].bold && text[2].code && !text[3].bold);
        let items: Vec<(usize, &str, String)> = blocks
            .iter()
            .filter_map(|b| match b {
                Block::Item { depth, mark, text } => Some((*depth, &**mark, words(text))),
                _ => None,
            })
            .collect();
        let expected = [(1, "•", "one"), (2, "1.", "inner"), (1, "☑", "two")];
        assert_eq!(items, expected.map(|(d, m, t)| (d, m, t.to_string())));
        assert!(matches!(&blocks[5], Block::Quote(t) if words(t) == "said"));
        assert_eq!(blocks[6], Block::Rule);
        assert!(matches!(&blocks[7], Block::Code { language, .. } if language == "rust"));
        assert_eq!(page.things, [Thing::Code("let a = 1;\n\tb".into())]);
        let Block::Table(rows) = &blocks[8] else {
            panic!("{blocks:?}")
        };
        assert_eq!((rows.len(), &*words(&rows[1][1])), (2, "2"));
    }

    #[test]
    fn finds_links_wherever_they_are() {
        let page = page(
            "See [the docs](https://a.dev/x), https://b.dev/a_b_(c) (or https://c.dev/?q=1). \
             `https://d.dev` [no](javascript:alert) [app](/Nowhere/Evil.app) https://",
        );
        let links = ["a.dev/x", "b.dev/a_b_(c)", "c.dev/?q=1", "d.dev"];
        let links = links.map(|l| Thing::Link(format!("https://{l}")));
        let mut found = page.things.clone();
        found.sort_by_key(|t| format!("{t:?}"));
        assert_eq!(found, links);
        // Each piece of text leads to its own.
        let Block::Text(text) = &page.messages[0].blocks[0] else {
            panic!()
        };
        let docs = text.iter().find(|s| s.text == "the docs");
        let thing = docs.and_then(|s| s.thing).map(|at| &page.things[at]);
        assert_eq!(thing, Some(&links[0]));
    }

    #[test]
    fn files_and_pictures_are_found_only_if_they_exist() {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/screenshots/rumble.png");
        let page = page(&format!("![a]({file})\n\n`{file}:12` and `/not/there.png`"));
        assert_eq!(
            page.things,
            [Thing::Picture(file.into()), Thing::File(file.into())]
        );
        assert_eq!(page.messages[0].blocks[0], Block::Pictures(vec![0]));
    }

    #[test]
    fn summaries_lose_the_marks() {
        let text = "Next: **!694**.\n\n| Task | Who |\n|---|---|\n| `A` | **Sam** |\n\n- one";
        assert_eq!(plain(text), "Next: !694.\nTask · Who\nA · Sam\n• one");
        assert!(start(text).1);
        let long = format!("| a |\n|---|\n{}", "| b |\n".repeat(9));
        let (page, whole) = start(&long);
        assert!(matches!(&page.messages[0].blocks[0], Block::Table(r) if r.len() == 5));
        assert!(!whole);
    }

    #[test]
    fn only_text_files_are_read() {
        let here = concat!(env!("CARGO_MANIFEST_DIR"), "/src/page.rs");
        let read = |f: &str| text_of(Path::new(f)).ok().flatten();
        assert!(read(here).is_some_and(|(t, whole)| whole && t.starts_with("//! A conv")));
        assert_eq!(read(env!("CARGO_MANIFEST_DIR")), None, "a folder");
        let picture = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/screenshots/rumble.png");
        assert_eq!(read(picture), None);
        assert!(text_of(Path::new("/not/there")).is_err());
        let lines = "x\n".repeat(100);
        let page = Page::of_file(Path::new("/a.rs"), &lines);
        assert_eq!((page.messages.len(), page.answer()), (3, Some(&*lines)));
    }

    #[test]
    fn what_you_wrote_stays_as_you_wrote_it() {
        let page = Page::new(vec![Line::You("a *b*\n# https://a.dev".into())], None);
        let Block::Text(text) = &page.messages[0].blocks[0] else {
            panic!()
        };
        assert_eq!(words(text), "a *b*\n# https://a.dev");
        assert_eq!(page.things.len(), 1);
    }
}
