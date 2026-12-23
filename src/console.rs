//! Running a command in a conversation's folder: the ones its project offers, the ones Claude ran
//! there, and Git's. It runs apart from the panel, which shows what it answers.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};

use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Claude ran it in this conversation.
    Before,
    Project,
    Git,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub command: String,
    pub note: String,
    pub part: Part,
    /// It changes something outside this folder or for good: A is held.
    pub firm: bool,
}

/// How many of the ones Claude ran are offered.
const BEFORE: usize = 5;

/// The commands for this folder. `before` are the ones Claude ran, the last one first.
pub fn choices(folder: &Path, before: &[String]) -> Vec<Choice> {
    let mut list: Vec<Choice> = Vec::new();
    let mut add = |command: String, note: &str, part: Part| {
        if list.iter().all(|c| c.command != command) {
            list.push(Choice {
                firm: is_firm(&command) || is_firm(note),
                command,
                note: note.chars().take(200).collect(),
                part,
            });
        }
    };
    // A long one was written for that moment.
    let short = |c: &&String| c.lines().count() == 1 && c.chars().count() <= 90;
    for command in before.iter().filter(short).take(BEFORE) {
        add(command.clone(), "", Part::Before);
    }
    for (command, note) in of_project(folder) {
        add(command, &note, Part::Project);
    }
    for (command, note) in [
        ("git status", t!("console.git_status")),
        ("git log --oneline -20", t!("console.git_log")),
        ("git fetch", t!("console.git_fetch")),
        ("git pull --ff-only", t!("console.git_pull")),
        ("git push", t!("console.git_push")),
    ] {
        add(command.into(), note, Part::Git);
    }
    list
}

/// Whether to ask for a firmer press: a guide, as [`crate::sessions::is_risky`].
fn is_firm(command: &str) -> bool {
    const WORDS: [&str; 16] = [
        "push",
        "publish",
        "deploy",
        "release",
        "prod",
        "production",
        "migrate",
        "migration",
        "reset",
        "drop",
        "delete",
        "destroy",
        "clean",
        "seed",
        "restore",
        "rollback",
    ];
    let lower = command.to_lowercase();
    let mut words = lower.split(|c: char| !c.is_ascii_alphanumeric());
    crate::sessions::is_risky(command) || words.any(|w| WORDS.contains(&w))
}

/// What the project in this folder, or in one above it up to the repository's, says it can run.
fn of_project(folder: &Path) -> Vec<(String, String)> {
    let mut list = Vec::new();
    let read = |file: PathBuf| std::fs::read_to_string(file).ok();
    for (up, dir) in folder.ancestors().enumerate() {
        let found = list.len();
        // Run where the project is.
        let into = |command: String| match up {
            0 => command,
            _ => format!("cd {} && {command}", "../".repeat(up).trim_end_matches('/')),
        };
        if let Some(text) = read(dir.join("package.json")) {
            let package: Value = serde_json::from_str(&text).unwrap_or_default();
            let with = [
                ("pnpm-lock.yaml", "pnpm"),
                ("yarn.lock", "yarn"),
                ("bun.lock", "bun"),
            ];
            let lock = |name: &str| folder.ancestors().any(|d| d.join(name).exists());
            let runner = with.iter().find(|(l, _)| lock(l)).map_or("npm", |(_, r)| r);
            for (name, script) in package["scripts"].as_object().into_iter().flatten() {
                let simple = |c: char| c.is_ascii_alphanumeric() || "-_:.".contains(c);
                let word = if name.chars().all(simple) {
                    name.clone()
                } else {
                    crate::agents::quote(name)
                };
                let note = script.as_str().unwrap_or_default();
                list.push((into(format!("{runner} run {word}")), note.to_string()));
            }
        }
        if dir.join("Cargo.toml").exists() {
            let own = [
                ("cargo test", t!("console.tests")),
                ("cargo clippy --all-targets", t!("console.lint")),
                ("cargo build", t!("console.build")),
            ];
            list.extend(own.map(|(c, n)| (into(c.into()), n.into())));
        }
        if dir.join("go.mod").exists() {
            list.push((into("go test ./...".into()), t!("console.tests").into()));
        }
        if ["pyproject.toml", "pytest.ini"]
            .iter()
            .any(|f| dir.join(f).exists())
        {
            list.push((into("python3 -m pytest".into()), t!("console.tests").into()));
        }
        for line in read(dir.join("Makefile")).unwrap_or_default().lines() {
            let name = line
                .split_once(':')
                .filter(|(_, rest)| !rest.starts_with('='));
            let word = |c: char| c.is_ascii_alphanumeric() || "-_".contains(c);
            if let Some((name, _)) = name
                && !name.is_empty()
                && name.chars().all(word)
            {
                list.push((into(format!("make {name}")), "Makefile".into()));
            }
        }
        if list.len() > found || dir.join(".git").exists() {
            break;
        }
    }
    list
}

#[derive(Debug, Default)]
struct Output {
    data: Vec<u8>,
    child: Option<Child>,
    /// How it ended, once it does; `None` inside when it was stopped.
    code: Option<Option<i32>>,
    stopped: bool,
}

/// A command that runs, or ran.
#[derive(Clone, Debug)]
pub struct Run {
    pub command: String,
    pub folder: PathBuf,
    output: Arc<Mutex<Output>>,
}

impl PartialEq for Run {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.output, &other.output)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Running,
    Passed,
    Failed(i32),
    Stopped,
}

/// How much of what it answers is kept, from its end.
const KEPT: usize = 256 << 10;
const SHOWN: usize = 40 << 10;
/// How many of its lines Claude is told.
const TOLD: usize = 12;

impl Run {
    pub fn start(command: &str, folder: &Path) -> std::io::Result<Run> {
        let mut shell = crate::agents::shell(&format!("exec 2>&1; {command}"));
        if let Some(path) = search_path() {
            shell.env("PATH", path);
        }
        shell
            .current_dir(folder)
            // Nobody can answer it here, and its colors are not drawn.
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .env("NO_COLOR", "1")
            .env("TERM", "dumb")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("PAGER", "cat")
            .env("GIT_PAGER", "cat");
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut shell, 0);
        let mut child = shell.spawn()?;
        let answer = child.stdout.take();
        let run = Run {
            command: command.into(),
            folder: folder.into(),
            output: Arc::new(Mutex::new(Output {
                child: Some(child),
                ..Output::default()
            })),
        };
        let output = Arc::clone(&run.output);
        std::thread::spawn(move || {
            let mut buffer = [0_u8; 8192];
            let mut answer = answer;
            while let Some(pipe) = &mut answer
                && let Ok(n @ 1..) = pipe.read(&mut buffer)
            {
                if let Ok(mut o) = output.lock() {
                    o.data.extend_from_slice(&buffer[..n]);
                    if o.data.len() > KEPT * 2 {
                        let extra = o.data.len() - KEPT;
                        o.data.drain(..extra);
                    }
                }
            }
            loop {
                if let Ok(mut o) = output.lock() {
                    let ended = o.child.as_mut().map(Child::try_wait);
                    if !matches!(ended, Some(Ok(None))) {
                        let code = ended.and_then(Result::ok).flatten().and_then(|s| s.code());
                        o.code = Some(code.filter(|_| !o.stopped));
                        o.child = None;
                        return;
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        });
        Ok(run)
    }

    /// Stops it, with everything it started.
    pub fn stop(&self) {
        let Ok(mut o) = self.output.lock() else {
            return;
        };
        o.stopped = true;
        let Some(child) = &mut o.child else { return };
        #[cfg(unix)]
        if let Ok(pid) = i32::try_from(child.id()) {
            // SAFETY: only sends a signal, to the group this command leads.
            unsafe { libc::kill(-pid, libc::SIGTERM) };
        }
        #[cfg(not(unix))]
        let _ = child.kill();
    }

    pub fn end(&self) -> End {
        match self.output.lock().map(|o| o.code) {
            Ok(None) => End::Running,
            Ok(Some(Some(0))) => End::Passed,
            Ok(Some(Some(code))) => End::Failed(code),
            _ => End::Stopped,
        }
    }

    /// What it has answered so far.
    pub fn text(&self) -> String {
        let data = self.output.lock().map(|o| o.data.clone());
        let text = String::from_utf8_lossy(&data.unwrap_or_default()).into_owned();
        crate::steps::ending(&plain(&text), SHOWN)
    }

    /// What to tell Claude about it.
    pub fn told(&self) -> String {
        let how = match self.end() {
            End::Failed(code) => t!("console.told_failed", command = self.command, code = code),
            End::Stopped => t!("console.told_stopped", command = self.command),
            _ => t!("console.told_passed", command = self.command),
        };
        // Its end, as much as Claude's prompt shows at once: why it failed is there.
        let text = self.text();
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        let last = &lines[lines.len().saturating_sub(TOLD)..];
        let out = crate::steps::ending(&last.join("\n"), 900);
        format!("{how}\n{out}").trim().to_string()
    }

    /// One that ended, for the samples and the tests.
    pub fn sample(command: &str, text: &str, code: i32) -> Run {
        Run {
            command: command.into(),
            folder: PathBuf::new(),
            output: Arc::new(Mutex::new(Output {
                data: text.as_bytes().into(),
                code: Some(Some(code)),
                ..Output::default()
            })),
        }
    }
}

/// The last command run from the panel, which goes on when it closes.
static LAST: Mutex<Option<Run>> = Mutex::new(None);

pub fn last() -> Option<Run> {
    LAST.lock().ok()?.clone()
}

pub fn remember(run: &Run) {
    if let Ok(mut last) = LAST.lock() {
        *last = Some(run.clone());
    }
}

/// Where your own terminal looks for programs: an app does not know it. Asked once.
fn search_path() -> Option<&'static str> {
    static PATH: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    let ask = || {
        let shell = std::env::var("SHELL").ok().filter(|_| cfg!(unix))?;
        let mark = "padlab-path:";
        let mut child = std::process::Command::new(shell)
            .args(["-ilc", &format!("printf '\\n{mark}%s\\n' \"$PATH\"")])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut answer = child.stdout.take()?;
        let (found, text) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = answer.read_to_string(&mut text);
            let _ = found.send(text);
        });
        let text = text.recv_timeout(std::time::Duration::from_secs(5));
        let _ = child.kill();
        let _ = child.wait();
        let text = text.ok()?;
        let path = text.lines().find_map(|l| l.strip_prefix(mark))?;
        (!path.is_empty()).then(|| path.to_string())
    };
    PATH.get_or_init(ask).as_deref()
}

/// A terminal's text without what only a terminal understands: its colors, and the lines written
/// over, as those of a progress bar.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut letters = text.chars().peekable();
    while let Some(c) = letters.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match letters.next() {
            Some('[') => {
                for c in letters.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            Some(']') => {
                while let Some(c) = letters.next() {
                    if c == '\u{7}' || (c == '\u{1b}' && letters.next_if_eq(&'\\').is_some()) {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    let lines = out.lines().map(|line| {
        let line = line.trim_end_matches('\r');
        let last = line.rsplit('\r').next().unwrap_or(line);
        crate::sessions::visible(&last.replace('\t', "    "))
    });
    lines.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_what_the_project_runs() {
        let root = std::env::temp_dir().join(format!("padlab-console-{}", std::process::id()));
        let inner = root.join("apps/web");
        std::fs::create_dir_all(&inner).unwrap_or_default();
        std::fs::create_dir_all(root.join(".git")).unwrap_or_default();
        let write = |name: &str, text: &str| std::fs::write(root.join(name), text);
        let _ = write("pnpm-lock.yaml", "");
        let _ = write(
            "package.json",
            r#"{"scripts": {"test": "vitest", "ship": "wrangler deploy", "a b": "x"}}"#,
        );
        let _ = write("Makefile", "NAME := x\nlint: a\n\tdo\n.PHONY: lint\n");
        let before = ["ls".to_string(), "cat <<E\nE".into(), "git status".into()];
        let list = choices(&root, &before);
        let inside = choices(&inner, &[]);
        std::fs::remove_dir_all(&root).unwrap_or_default();
        let got: Vec<_> = list.iter().map(|c| (&*c.command, c.firm)).collect();
        assert_eq!(
            got,
            [
                ("ls", false),
                ("git status", false),
                ("pnpm run test", false),
                ("pnpm run ship", true),
                ("pnpm run 'a b'", false),
                ("make lint", false),
                ("git log --oneline -20", false),
                ("git fetch", false),
                ("git pull --ff-only", false),
                ("git push", true),
            ]
        );
        assert_eq!(inside[0].command, "cd ../.. && pnpm run test");
    }

    #[test]
    fn leaves_only_the_words() {
        assert_eq!(plain("\u{1b}[31mred\u{1b}[0m \u{1b}]0;t\u{7}x"), "red x");
        assert_eq!(plain("10%\r50%\r100%\r\nok\tx"), "100%\nok    x");
    }

    #[cfg(unix)]
    #[test]
    fn runs_and_says_how_it_ended() {
        let folder = std::env::temp_dir();
        let wait = |run: &Run| {
            for _ in 0..200 {
                if run.end() != End::Running {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            run.end()
        };
        let Ok(run) = Run::start("echo out; echo err >&2; exit 3", &folder) else {
            panic!("did not start")
        };
        assert_eq!(wait(&run), End::Failed(3));
        assert_eq!(run.text(), "out\nerr");
        assert!(run.told().ends_with("\nout\nerr"));
        let Ok(run) = Run::start("sleep 60 & sleep 60", &folder) else {
            panic!("did not start")
        };
        assert_eq!(run.end(), End::Running);
        run.stop();
        assert_eq!(wait(&run), End::Stopped);
    }
}
