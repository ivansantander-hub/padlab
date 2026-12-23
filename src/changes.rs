//! What changed in the files: a diff in rows, from Claude's own edits or from the Git repository a
//! conversation works in. Reading it changes nothing there.

use std::path::Path;

use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Same,
    Added,
    Removed,
    /// Where in the file the next rows are.
    Place,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub mark: Mark,
    pub text: String,
}

impl Row {
    fn new(mark: Mark, text: &str) -> Row {
        Row {
            mark,
            // Tabs as wide as in most editors, and nothing that deceives the eye.
            text: crate::sessions::visible(&text.replace('\t', "    ")),
        }
    }

    pub fn added(text: &str) -> Row {
        Row::new(Mark::Added, text)
    }

    /// A line of a unified diff.
    fn read(line: &str) -> Option<Row> {
        let rest = |n: usize| line.get(n..).unwrap_or_default();
        Some(match line.as_bytes().first() {
            Some(b'+') => Row::new(Mark::Added, rest(1)),
            Some(b'-') => Row::new(Mark::Removed, rest(1)),
            Some(b' ') => Row::new(Mark::Same, rest(1)),
            None => Row::new(Mark::Same, ""),
            _ => return None,
        })
    }

    /// As in a diff, to copy it.
    pub fn line(&self) -> String {
        let sign = match self.mark {
            Mark::Same => " ",
            Mark::Added => "+",
            Mark::Removed => "-",
            Mark::Place => "",
        };
        format!("{sign}{}", self.text)
    }
}

/// The added and removed rows.
pub fn count(rows: &[Row]) -> (usize, usize) {
    let of = |mark: Mark| rows.iter().filter(|r| r.mark == mark).count();
    (of(Mark::Added), of(Mark::Removed))
}

/// The patch Claude Code keeps of each edit.
pub fn patch(hunks: &Value) -> Vec<Row> {
    let mut rows = Vec::new();
    for hunk in hunks.as_array().into_iter().flatten() {
        let start = hunk["newStart"].as_u64().unwrap_or(1);
        rows.push(Row::new(Mark::Place, &place(start)));
        let lines = hunk["lines"].as_array().into_iter().flatten();
        rows.extend(lines.filter_map(|l| Row::read(l.as_str()?)));
    }
    rows
}

fn place(line: u64) -> String {
    t!("changes.line", n = line)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub path: String,
    pub rows: Vec<Row>,
    pub added: usize,
    pub removed: usize,
    /// New, deleted, or not text.
    pub note: Option<&'static str>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// The branch, and what it is compared with: nothing when it is the main one.
    pub branch: String,
    pub from: Option<String>,
    pub files: Vec<File>,
    /// Files left out because they are too many or too long.
    pub cut: bool,
}

/// How many rows of a file and of all of them are shown.
const FILE: usize = 400;
const ALL: usize = 2500;

/// What is different in this folder's repository: all the work of its branch, committed or not,
/// or what is not committed when it is the main one.
pub fn of(folder: &Path) -> Result<Changes, String> {
    let git = |arguments: &[&str]| git(folder, arguments);
    let line = |arguments: &[&str]| {
        let out = git(arguments).ok()?;
        let out = out.trim();
        (!out.is_empty()).then(|| out.to_string())
    };
    let top = line(&["rev-parse", "--show-toplevel"]).ok_or(t!("changes.no_repository"))?;
    let branch = line(&["branch", "--show-current"]);
    let main = line(&["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]).or_else(|| {
        let exists = |name: &&str| line(&["rev-parse", "--verify", "--quiet", name]).is_some();
        ["main", "master"].into_iter().find(exists).map(Into::into)
    });
    let short = |name: &str| name.trim_start_matches("origin/").to_string();
    let from = main.filter(|m| branch.as_deref() != Some(&*short(m)));
    let base = from.as_ref().and_then(|m| line(&["merge-base", m, "HEAD"]));
    // Without a first commit there is nothing to compare with.
    let base = base.or_else(|| line(&["rev-parse", "--verify", "--quiet", "HEAD"]));
    let mut files = match &base {
        Some(base) => read(&git(&[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--find-renames",
            base,
        ])?),
        None => Vec::new(),
    };
    let new = git(&[
        "ls-files",
        "--others",
        "--exclude-standard",
        "--full-name",
        "-z",
        ":/",
    ])?;
    for path in new.split('\0').filter(|p| !p.is_empty()).take(100) {
        let text = crate::page::text_of(&Path::new(&top).join(path));
        let rows = match text {
            Ok(Some((text, _))) => Some(text.lines().map(Row::added).collect::<Vec<_>>()),
            _ => None,
        };
        files.push(file(
            path,
            rows.clone().unwrap_or_default(),
            Some(if rows.is_some() {
                t!("changes.new")
            } else {
                t!("changes.not_text")
            }),
        ));
    }
    let mut cut = false;
    let mut left = ALL;
    for file in &mut files {
        let most = FILE.min(left);
        if file.rows.len() > most {
            file.rows.truncate(most);
            cut = true;
        }
        left -= file.rows.len();
    }
    Ok(Changes {
        branch: branch.unwrap_or_else(|| "HEAD".into()),
        from: from.map(|m| short(&m)),
        files,
        cut,
    })
}

fn git(folder: &Path, arguments: &[&str]) -> Result<String, String> {
    let mut git = std::process::Command::new("git");
    // Nothing of the repository's own runs to answer this.
    git.args(["-c", "core.fsmonitor=false", "-c", "core.quotepath=false"])
        .args(arguments)
        .current_dir(folder)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(std::process::Stdio::null());
    let out = git.output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
}

fn file(path: &str, rows: Vec<Row>, note: Option<&'static str>) -> File {
    let (added, removed) = count(&rows);
    File {
        path: crate::sessions::visible(path),
        rows,
        added,
        removed,
        note,
    }
}

/// The files of a unified diff.
fn read(diff: &str) -> Vec<File> {
    let mut files = Vec::new();
    for part in format!("\n{diff}").split("\ndiff --git ").skip(1) {
        let (mut path, mut old) = (String::new(), String::new());
        let (mut rows, mut note, mut inside) = (Vec::new(), None, false);
        for line in part.lines() {
            if let Some(at) = line.strip_prefix("@@ ") {
                inside = true;
                let new = at.split_whitespace().find_map(|p| p.strip_prefix('+'));
                let start = new.and_then(|n| n.split(',').next()?.parse().ok());
                rows.push(Row::new(Mark::Place, &place(start.unwrap_or(1))));
            } else if inside {
                rows.extend(Row::read(line));
            } else if let Some(name) = line.strip_prefix("+++ b/") {
                path = name.trim_end_matches('\t').into();
            } else if let Some(name) = line.strip_prefix("--- a/") {
                old = name.trim_end_matches('\t').into();
            } else if line.starts_with("new file") {
                note = Some(t!("changes.new"));
            } else if line.starts_with("deleted file") {
                note = Some(t!("changes.deleted"));
            } else if line.starts_with("Binary files") {
                note = Some(t!("changes.not_text"));
            } else if let Some(name) = line.strip_prefix("rename to ") {
                path = name.into();
                note = Some(t!("changes.moved"));
            }
        }
        if path.is_empty() {
            path = old;
        }
        if path.is_empty() {
            // Without content, only its first line names it: a/x b/x
            let first = part.lines().next().unwrap_or_default();
            let half = first.split_once(" b/").map_or(first, |(_, b)| b);
            path = half.into();
        }
        files.push(file(&path, rows, note));
    }
    files
}

/// A change, for the samples.
pub fn sample() -> Vec<Row> {
    let mut rows = vec![Row::new(Mark::Place, &place(24))];
    let lines = " fn total(&self) -> Money {
-    self.lines.iter().map(Line::price).sum()
+    let lines: Money = self.lines.iter().map(Line::price).sum();
+    lines + self.shipping()
 }";
    rows.extend(lines.lines().filter_map(Row::read));
    rows
}

/// The changes of a branch, for the samples.
pub fn sample_branch() -> Changes {
    let lines = [
        "#[test]",
        "fn adds_shipping() {",
        "    assert_eq!(cart().total(), 25);",
        "}",
    ];
    Changes {
        branch: "cart-total".into(),
        from: Some("main".into()),
        files: vec![
            file("src/cart.rs", sample(), None),
            file(
                "tests/shipping.rs",
                lines.map(Row::added).into(),
                Some(t!("changes.new")),
            ),
        ],
        cut: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_files_of_a_diff() {
        let diff = "diff --git a/a.txt b/a.txt\nindex 1..2 100644\n--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,2 @@ fn x\n-hola\n+adios\n same\n\\ No newline at end of file\ndiff --git a/gone b/gone\ndeleted file mode 100644\n--- a/gone\n+++ /dev/null\n@@ -1 +0,0 @@\n--- x\ndiff --git a/p.png b/p.png\nBinary files a/p.png and b/p.png differ\n";
        let files = read(diff);
        let got: Vec<_> = files
            .iter()
            .map(|f| (&*f.path, f.added, f.removed, f.note))
            .collect();
        assert_eq!(
            got,
            [
                ("a.txt", 1, 1, None),
                ("gone", 0, 1, Some(t!("changes.deleted"))),
                ("p.png", 0, 0, Some(t!("changes.not_text"))),
            ]
        );
        assert_eq!(
            files[1].rows[1].line(),
            "--- x",
            "a removed line may look like a header"
        );
    }

    #[test]
    fn compares_a_branch_with_the_main_one() {
        let root = std::env::temp_dir().join(format!("padlab-changes-{}", std::process::id()));
        std::fs::create_dir_all(root.join("in")).unwrap_or_default();
        let run = |arguments: &[&str]| {
            let who = [
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ];
            git(&root, &[&who, arguments].concat())
        };
        let write = |name: &str, text: &str| std::fs::write(root.join(name), text);
        assert!(of(&root).is_err());
        assert!(run(&["init", "-q", "-b", "main"]).is_ok());
        assert_eq!(
            of(&root).map(|c| c.files),
            Ok(Vec::new()),
            "without a commit"
        );
        let _ = (
            write("a", "one\n"),
            run(&["add", "."]),
            run(&["commit", "-qm", "1"]),
        );
        let _ = run(&["switch", "-qc", "work"]);
        let _ = (write("a", "two\n"), run(&["commit", "-qam", "2"]));
        let _ = write("in/new", "x\n");
        let _ = write("raw", "\0");
        let found = of(&root.join("in"));
        std::fs::remove_dir_all(&root).unwrap_or_default();
        let Ok(found) = found else {
            panic!("{found:?}")
        };
        assert_eq!(
            (&*found.branch, found.from.as_deref()),
            ("work", Some("main"))
        );
        let files: Vec<_> = found
            .files
            .iter()
            .map(|f| (&*f.path, f.added, f.removed))
            .collect();
        assert_eq!(files, [("a", 1, 1), ("in/new", 1, 0), ("raw", 0, 0)]);
    }
}
