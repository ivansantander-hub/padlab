//! What Claude did between two messages: each command with what it answered, each file with what
//! changed in it.

use serde_json::Value;

use crate::changes::{Row, patch};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Did {
    Ran,
    Edited,
    Read,
    /// Any other tool.
    Used,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Went {
    Running,
    Done,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// The call's id, which its answer names.
    pub call: String,
    pub did: Did,
    /// The command, the file or the tool.
    pub what: String,
    /// What Claude said it was for.
    pub note: String,
    pub went: Went,
    /// What it answered: its end, when it is long.
    pub out: String,
    pub rows: Vec<Row>,
}

/// How much of an answer is kept.
const KEPT: usize = 6000;

impl Step {
    pub fn new(block: &Value) -> Step {
        let text = |v: &Value| crate::history::clean(v.as_str().unwrap_or_default());
        let name = block["name"].as_str().unwrap_or_default();
        let input = &block["input"];
        let did = match name {
            "Bash" | "PowerShell" => Did::Ran,
            "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => Did::Edited,
            "Read" | "Grep" | "Glob" => Did::Read,
            _ => Did::Used,
        };
        let what = match did {
            Did::Ran => text(&input["command"]),
            Did::Edited | Did::Read => ["file_path", "notebook_path", "path", "pattern"]
                .iter()
                .map(|f| text(&input[*f]))
                .find(|t| !t.is_empty())
                .unwrap_or_default(),
            Did::Used => crate::history::clean(name),
        };
        Step {
            call: block["id"].as_str().unwrap_or_default().into(),
            did,
            what,
            note: text(&input["description"]),
            went: Went::Running,
            out: String::new(),
            rows: Vec::new(),
        }
    }

    /// Takes the answer: the block that names this call, and the entry it came in.
    pub fn answer(&mut self, block: &Value, entry: &Value) {
        let failed = block["is_error"].as_bool() == Some(true);
        self.went = if failed { Went::Failed } else { Went::Done };
        if self.did == Did::Edited && !failed {
            let result = &entry["toolUseResult"];
            self.rows = patch(&result["structuredPatch"]);
            // A new file has no patch: all of it is new.
            if self.rows.is_empty() && result["type"] == "create" {
                let whole = result["content"].as_str().unwrap_or_default();
                self.rows = whole.lines().map(Row::added).collect();
            }
            return;
        }
        if self.did == Did::Ran || failed {
            let text = match &block["content"] {
                Value::String(text) => text.clone(),
                Value::Array(blocks) => {
                    let texts = blocks.iter().filter_map(|b| b["text"].as_str());
                    texts.collect::<Vec<_>>().join("\n")
                }
                _ => String::new(),
            };
            self.out = ending(&crate::console::plain(&text), KEPT);
        }
    }

    /// The file's name, or the command's first line.
    pub fn title(&self) -> String {
        match self.did {
            Did::Edited | Did::Read => crate::agents::file_name(std::path::Path::new(&self.what)),
            _ => self.what.lines().next().unwrap_or_default().to_string(),
        }
    }
}

/// The last `most` bytes of a text, from the start of a line.
pub fn ending(text: &str, most: usize) -> String {
    let text = text.trim_end();
    let Some(cut) = text.len().checked_sub(most).filter(|c| *c > 0) else {
        return text.to_string();
    };
    let from = (cut..text.len()).find(|i| text.is_char_boundary(*i));
    let end = &text[from.unwrap_or(text.len())..];
    let end = end.split_once('\n').map_or(end, |(_, rest)| rest);
    format!("…\n{end}")
}

/// In a few words: «Edited 2 files · ran 3 commands».
pub fn summary(steps: &[Step]) -> String {
    let count = |did: Did| {
        let mut what: Vec<&str> = Vec::new();
        for step in steps.iter().filter(|s| s.did == did) {
            // The same file twice is one file.
            if did != Did::Edited || !what.contains(&&*step.what) {
                what.push(&step.what);
            }
        }
        what.len()
    };
    let parts: Vec<String> = [
        ("history.edited", count(Did::Edited)),
        ("history.ran", count(Did::Ran)),
        ("history.read", count(Did::Read)),
        ("history.used", count(Did::Used)),
    ]
    .into_iter()
    .filter(|(_, n)| *n > 0)
    .map(|(key, n)| crate::i18n::plural(key, n))
    .collect();
    let text = parts.join(" · ");
    let mut letters = text.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters.clone()).collect()
}

/// Some of each kind, for the samples.
pub fn samples() -> Vec<Step> {
    let step = |did, what: &str, went, out: &str, rows: Vec<Row>| Step {
        call: what.into(),
        did,
        what: what.into(),
        note: String::new(),
        went,
        out: out.into(),
        rows,
    };
    let total = crate::changes::sample();
    vec![
        step(
            Did::Read,
            "/work/shop/src/cart.rs",
            Went::Done,
            "",
            Vec::new(),
        ),
        step(
            Did::Ran,
            "cargo test cart",
            Went::Failed,
            "Exit code 101\nrunning 12 tests\ntest cart::adds_shipping ... FAILED\n\ntest result: FAILED. 11 passed; 1 failed",
            Vec::new(),
        ),
        step(Did::Edited, "/work/shop/src/cart.rs", Went::Done, "", total),
        step(
            Did::Ran,
            "cargo test cart",
            Went::Done,
            "running 12 tests\ntest result: ok. 12 passed; 0 failed; finished in 0.41s",
            Vec::new(),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::Mark;
    use serde_json::json;

    #[test]
    fn keeps_what_each_step_answered() {
        let call = json!({"id": "a", "name": "Bash",
            "input": {"command": "cat x\necho", "description": "Look"}});
        let mut ran = Step::new(&call);
        assert_eq!(
            (ran.did, ran.went, &*ran.title()),
            (Did::Ran, Went::Running, "cat x")
        );
        ran.answer(
            &json!({"content": "Exit code 1\n\u{1b}[31mno x\u{1b}[0m", "is_error": true}),
            &json!({}),
        );
        assert_eq!((ran.went, &*ran.out), (Went::Failed, "Exit code 1\nno x"));

        let call = json!({"id": "b", "name": "Edit", "input": {"file_path": "/w/a.rs"}});
        let mut edited = Step::new(&call);
        let entry = json!({"toolUseResult": {"structuredPatch": [
            {"oldStart": 1, "newStart": 1, "lines": ["-hola", "+adios"]}]}});
        edited.answer(&json!({"content": "updated"}), &entry);
        let marks: Vec<Mark> = edited.rows.iter().map(|r| r.mark).collect();
        assert_eq!(marks, [Mark::Place, Mark::Removed, Mark::Added]);
        assert_eq!((&*edited.title(), &*edited.out), ("a.rs", ""));

        let mut new = Step::new(&json!({"name": "Write", "input": {"file_path": "/w/b"}}));
        let entry = json!({"toolUseResult": {"type": "create", "content": "1\n2",
            "structuredPatch": []}});
        new.answer(&json!({}), &entry);
        assert_eq!(new.rows.len(), 2);
    }

    #[test]
    fn a_long_answer_keeps_its_end() {
        assert_eq!(ending("short\n", 100), "short");
        assert_eq!(ending("one\ntwo\nthree", 8), "…\nthree");
        assert_eq!(ending("ñññññ\nfin", 7), "…\nfin");
    }
}
