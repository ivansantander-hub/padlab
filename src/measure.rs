//! How the voice orders go: how long each part takes, who does them and whether they work. One line
//! for each order in `orders.jsonl`, next to the settings. It never leaves the computer.

// It feeds the macOS backend; elsewhere it only builds.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// What is kept: this many days, and this many orders.
const DAYS: i64 = 90;
const MOST: usize = 5000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    Padlab,
    Claude,
    /// It was not heard, or nobody got to do it.
    #[default]
    Nobody,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    Done,
    #[default]
    Failed,
    /// Stopped with B, or a question that was answered with no.
    Stopped,
}

/// One look of Claude's at the window.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    /// Reading the window, its tabs and its menus.
    pub read_ms: u64,
    pub claude_ms: u64,
    /// Doing what it answered.
    pub do_ms: u64,
    /// What it was told of, and whether with a picture.
    pub things: usize,
    pub picture: bool,
    pub tokens_in: u64,
    pub tokens_out: u64,
    /// The kinds of step, without what was written.
    pub steps: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    /// Unix seconds.
    pub at: i64,
    pub words: String,
    pub by: By,
    pub end: End,
    pub result: String,
    /// The app in front when it began.
    pub front: String,
    /// The kinds of order understood here.
    pub orders: Vec<String>,
    /// From X to listening, and talking until X again.
    pub wake_ms: u64,
    pub talk_ms: u64,
    /// From X again to having the words.
    pub write_ms: u64,
    pub understand_ms: u64,
    pub do_ms: u64,
    /// Waiting for A or B.
    pub ask_ms: u64,
    pub looks: Vec<Look>,
    /// You corrected it while it was being done: it had not understood.
    pub corrected: bool,
    /// From X again to the end, without what it waited for you.
    pub total_ms: u64,
}

/// When each part of the voice happened.
#[derive(Clone, Copy, Debug)]
pub struct Voice {
    pub began: Instant,
    pub listened: Option<Instant>,
    pub ended: Option<Instant>,
}

impl Voice {
    pub fn now() -> Self {
        Self {
            began: Instant::now(),
            listened: None,
            ended: None,
        }
    }
}

fn ms(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

pub fn since(at: Instant) -> u64 {
    ms(at.elapsed())
}

/// The order that is being done, and since when it counts.
static CURRENT: Mutex<Option<(Entry, Instant)>> = Mutex::new(None);

fn current() -> std::sync::MutexGuard<'static, Option<(Entry, Instant)>> {
    CURRENT.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn begin(voice: Voice) {
    let now = Instant::now();
    let ended = voice.ended.unwrap_or(now);
    let listened = voice.listened.unwrap_or(ended);
    let entry = Entry {
        at: chrono::Utc::now().timestamp(),
        wake_ms: ms(listened.saturating_duration_since(voice.began)),
        talk_ms: ms(ended.saturating_duration_since(listened)),
        write_ms: ms(now.saturating_duration_since(ended)),
        ..Entry::default()
    };
    *current() = Some((entry, ended));
}

/// Writes something down about the order that is being done.
pub fn note(write: impl FnOnce(&mut Entry)) {
    if let Some((entry, _)) = current().as_mut() {
        write(entry);
    }
}

/// The name of a kind of order or step: what goes with it can be private.
pub fn kind(of: &impl std::fmt::Debug) -> String {
    let text = format!("{of:?}");
    let name = text.split(|c: char| !c.is_alphanumeric()).next();
    name.unwrap_or_default().to_string()
}

pub fn end(words: &str, end: End, result: &str) {
    let Some((mut entry, began)) = current().take() else {
        return;
    };
    entry.words = words.trim().to_string();
    entry.end = end;
    entry.result = result.to_string();
    entry.total_ms = since(began).saturating_sub(entry.ask_ms);
    save(&entry);
    all().push(entry);
}

/// It was left without an answer.
pub fn left(words: &str) {
    end(words, End::Stopped, "");
}

fn path() -> Option<PathBuf> {
    // The tests leave the real one alone.
    if cfg!(test) {
        return None;
    }
    crate::controller::settings_dir().map(|d| d.join("orders.jsonl"))
}

fn save(entry: &Entry) {
    let Some(path) = path() else { return };
    let Ok(line) = serde_json::to_string(entry) else {
        return;
    };
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path);
    let _ = file.and_then(|mut f| writeln!(f, "{line}"));
}

fn load() -> Vec<Entry> {
    let Some(path) = path() else {
        return Vec::new();
    };
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let read: Vec<Entry> = text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let oldest = chrono::Utc::now().timestamp() - DAYS * 24 * 3600;
    let mut kept: Vec<Entry> = read.iter().filter(|e| e.at >= oldest).cloned().collect();
    let extra = kept.len().saturating_sub(MOST);
    kept.drain(..extra);
    if kept.len() < read.len() {
        let lines = kept.iter().filter_map(|e| serde_json::to_string(e).ok());
        let lines: String = lines.map(|l| l + "\n").collect();
        let _ = std::fs::write(&path, lines);
    }
    kept
}

static ALL: LazyLock<Mutex<Vec<Entry>>> = LazyLock::new(|| Mutex::new(load()));

fn all() -> std::sync::MutexGuard<'static, Vec<Entry>> {
    ALL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The last ones, the newest first.
pub fn last(count: usize) -> Vec<Entry> {
    all().iter().rev().take(count).cloned().collect()
}

pub fn erase() -> std::io::Result<()> {
    all().clear();
    match path().map(std::fs::remove_file) {
        Some(Err(why)) if why.kind() != std::io::ErrorKind::NotFound => Err(why),
        _ => Ok(()),
    }
}

/// How the orders of someone went.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Group {
    pub count: usize,
    pub done: usize,
    /// Half of them took less than this, and nine in ten less than the other.
    pub half_ms: u64,
    pub most_ms: u64,
}

fn percentile(sorted: &[u64], part: usize) -> u64 {
    let at = (sorted.len() * part).div_ceil(100).saturating_sub(1);
    sorted.get(at).copied().unwrap_or_default()
}

fn group(entries: &[&Entry]) -> Group {
    // How long it takes to do something is told by what got done.
    let mut times: Vec<u64> = entries
        .iter()
        .filter(|e| e.end == End::Done && !e.corrected)
        .map(|e| e.total_ms)
        .collect();
    times.sort_unstable();
    Group {
        count: entries.len(),
        done: times.len(),
        half_ms: percentile(&times, 50),
        most_ms: percentile(&times, 90),
    }
}

impl Group {
    pub const fn percent(&self) -> usize {
        match (self.done * 100 + self.count / 2).checked_div(self.count) {
            Some(percent) => percent,
            None => 0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Summary {
    /// Without the ones left before they began.
    pub all: Group,
    pub padlab: Group,
    pub claude: Group,
    pub stopped: usize,
    /// On average, for what got done: writing the words down, understanding, Claude, doing.
    pub parts: [u64; 4],
}

pub fn summary(entries: &[Entry]) -> Summary {
    // What Claude was doing when it was stopped was not going well.
    let went = |e: &&Entry| e.end != End::Stopped || (e.by == By::Claude && !e.looks.is_empty());
    let counted: Vec<&Entry> = entries.iter().filter(went).collect();
    let by = |who| {
        let own: Vec<&Entry> = counted.iter().filter(|e| e.by == who).copied().collect();
        group(&own)
    };
    let done: Vec<&&Entry> = counted.iter().filter(|e| e.end == End::Done).collect();
    let mean = |of: &dyn Fn(&Entry) -> u64| {
        let sum: u64 = done.iter().map(|e| of(e)).sum();
        sum / (done.len().max(1) as u64)
    };
    Summary {
        all: group(&counted),
        padlab: by(By::Padlab),
        claude: by(By::Claude),
        stopped: entries.len() - counted.len(),
        parts: [
            mean(&|e| e.write_ms),
            mean(&|e| e.understand_ms),
            mean(&|e| e.looks.iter().map(|l| l.claude_ms).sum()),
            mean(&|e| e.do_ms + e.looks.iter().map(|l| l.read_ms + l.do_ms).sum::<u64>()),
        ],
    }
}

/// Those of the last days.
pub fn recent(days: i64) -> Vec<Entry> {
    let from = chrono::Utc::now().timestamp() - days * 24 * 3600;
    all().iter().filter(|e| e.at >= from).cloned().collect()
}

/// «1.4 s», «80 ms».
pub fn time(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{:.1} s", ms as f64 / 1000.0)
    }
}

/// The report of `padlab orders`.
pub fn report(days: i64) -> String {
    use std::fmt::Write as _;
    const LINES: usize = 8;
    let entries = recent(days);
    let sum = summary(&entries);
    let mut out = t!("measure.title", count = entries.len(), days = days) + "\n\n";
    for (name, g) in [
        (t!("measure.all"), sum.all),
        ("PadLab", sum.padlab),
        ("Claude", sum.claude),
    ] {
        let row = t!(
            "measure.row",
            count = g.count,
            percent = g.percent(),
            half = time(g.half_ms),
            most = time(g.most_ms)
        );
        let _ = writeln!(out, "{name:<8} {row}");
    }
    let [write, understand, claude, does] = sum.parts.map(time);
    let _ = writeln!(
        out,
        "\n{}",
        t!(
            "measure.parts",
            write = write,
            understand = understand,
            claude = claude,
            does = does
        )
    );
    if sum.stopped > 0 {
        let _ = writeln!(out, "{}", t!("measure.stopped", count = sum.stopped));
    }
    let line = |e: &Entry| {
        let looks = match e.looks.len() {
            0 => String::new(),
            n => format!(" ×{n}"),
        };
        let steps: Vec<&str> = if e.looks.is_empty() {
            e.orders.iter().map(String::as_str).collect()
        } else {
            let steps = e.looks.iter().flat_map(|l| l.steps.iter());
            steps.map(String::as_str).collect()
        };
        let by = match e.by {
            By::Padlab => "PadLab",
            By::Claude => "Claude",
            By::Nobody => "—",
        };
        format!(
            "  {:>7}  {by}{looks}  «{}» [{}] {}",
            time(e.total_ms),
            e.words,
            steps.join(", "),
            e.result
        )
    };
    let mut slow: Vec<&Entry> = entries.iter().filter(|e| e.end == End::Done).collect();
    slow.sort_by_key(|e| std::cmp::Reverse(e.total_ms));
    let failed: Vec<&Entry> = entries
        .iter()
        .filter(|e| e.end == End::Failed)
        .rev()
        .collect();
    for (title, list) in [(t!("measure.slow"), slow), (t!("measure.failed"), failed)] {
        if !list.is_empty() {
            let _ = writeln!(out, "\n{title}");
            for entry in list.into_iter().take(LINES) {
                let _ = writeln!(out, "{}", line(entry));
            }
        }
    }
    out
}

/// Some to show, without the real ones.
pub fn sample(last: Vec<(String, Result<String, String>)>) {
    let entry = |by, end, total_ms| Entry {
        at: chrono::Utc::now().timestamp(),
        by,
        end,
        total_ms,
        write_ms: 620,
        understand_ms: 45,
        do_ms: total_ms.saturating_sub(1200) / 4,
        ..Entry::default()
    };
    let mut list = Vec::new();
    for n in 0..38_u64 {
        let end = if n % 13 == 12 { End::Failed } else { End::Done };
        list.push(entry(By::Padlab, end, 700 + n * 13));
    }
    for n in 0..12_u64 {
        let mut one = entry(By::Claude, End::Done, 2300 + n * 190);
        one.looks = vec![Look {
            claude_ms: 1500,
            ..Look::default()
        }];
        list.push(one);
    }
    for (words, went) in last.into_iter().rev() {
        let (end, result) = match went {
            Ok(done) => (End::Done, done),
            Err(why) => (End::Failed, why),
        };
        list.push(Entry {
            words,
            result,
            ..entry(By::Padlab, end, 1130)
        });
    }
    *all() = list;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(by: By, end: End, total_ms: u64) -> Entry {
        Entry {
            by,
            end,
            total_ms,
            ..Entry::default()
        }
    }

    #[test]
    fn sums_up() {
        let mut list: Vec<Entry> = (1..=10)
            .map(|n| entry(By::Padlab, End::Done, n * 100))
            .collect();
        list.push(entry(By::Claude, End::Done, 3000));
        list.push(entry(By::Claude, End::Failed, 9000));
        list.push(entry(By::Claude, End::Stopped, 9000));
        let sum = summary(&list);
        assert_eq!((sum.all.count, sum.all.done, sum.stopped), (12, 11, 1));
        assert_eq!((sum.padlab.half_ms, sum.padlab.most_ms), (500, 900));
        assert_eq!((sum.claude.percent(), sum.claude.half_ms), (50, 3000));
        assert_eq!(summary(&[]).all, Group::default());
        // Stopped or corrected while Claude was at it: it was not going well.
        let look = vec![Look::default()];
        let stopped = Entry {
            looks: look.clone(),
            ..entry(By::Claude, End::Stopped, 900)
        };
        let corrected = Entry {
            corrected: true,
            ..entry(By::Claude, End::Done, 900)
        };
        let sum = summary(&[stopped, corrected, entry(By::Claude, End::Done, 900)]);
        assert_eq!((sum.claude.count, sum.claude.done), (3, 1));
    }

    #[test]
    fn a_line_is_read_back_and_older_ones_too() {
        let mut one = entry(By::Claude, End::Done, 1200);
        one.looks.push(Look {
            steps: vec!["Press".into()],
            ..Look::default()
        });
        let line = serde_json::to_string(&one).expect("it is written");
        assert_eq!(serde_json::from_str::<Entry>(&line).ok(), Some(one));
        // With fewer things than now.
        assert!(serde_json::from_str::<Entry>(r#"{"words":"hola"}"#).is_ok());
    }

    #[test]
    fn a_kind_does_not_tell_what_was_written() {
        let step = crate::assistant::Step::Type {
            at: 3,
            text: "secret".into(),
            enter: false,
        };
        assert_eq!(kind(&step), "Type");
        assert_eq!((time(80), time(1440)), ("80 ms".into(), "1.4 s".into()));
    }
}
