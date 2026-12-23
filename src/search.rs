//! Finding a conversation by what was said in it, in every account. The words may be in any order,
//! with or without accents, all in the same message.

use std::path::PathBuf;

use serde_json::Value;

use crate::history::{Line, Past};

/// What was looked for, and where it was said: the latest first. In each one, `claude` is the
/// message that says it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub words: String,
    /// `None` while it is looked for.
    pub list: Option<Vec<Past>>,
}

/// How many conversations are shown.
const MOST: usize = 60;

pub fn find(configs: &[PathBuf], words: &str) -> Vec<Past> {
    let wanted = split(words);
    if wanted.is_empty() {
        return Vec::new();
    }
    let files: Vec<(PathBuf, &PathBuf)> = configs
        .iter()
        .flat_map(|c| {
            crate::history::transcripts(c)
                .into_iter()
                .map(move |f| (f, c))
        })
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let look = || {
        let mut found = Vec::new();
        loop {
            let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some((file, config)) = files.get(at) else {
                return found;
            };
            let Some(said) = said_in(file, &wanted) else {
                continue;
            };
            if let Some(past) = crate::history::past(file, config) {
                found.push(Past {
                    you: String::new(),
                    claude: said,
                    ..past
                });
            }
        }
    };
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 8));
    let mut list: Vec<Past> = std::thread::scope(|scope| {
        let all: Vec<_> = (0..workers).map(|_| scope.spawn(look)).collect();
        all.into_iter()
            .flat_map(|w| w.join().unwrap_or_default())
            .collect()
    });
    list.sort_by_key(|p| std::cmp::Reverse(p.at));
    list.truncate(MOST);
    list
}

fn split(words: &str) -> Vec<String> {
    let folded = fold(words);
    // A dictated phrase ends in a period.
    let trim = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric()).to_string();
    folded
        .split_whitespace()
        .map(trim)
        .filter(|w| !w.is_empty())
        .collect()
}

/// In lower case and without accents.
fn fold(text: &str) -> String {
    let plain = |c: char| match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        c => c,
    };
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    text.chars()
        .flat_map(char::to_lowercase)
        .map(plain)
        .collect()
}

/// The last message of a conversation with all these words, from a little before the first one.
fn said_in(file: &std::path::Path, wanted: &[String]) -> Option<String> {
    use std::io::BufRead;

    let file = std::fs::File::open(file).ok()?;
    let mut lines = std::io::BufReader::with_capacity(1 << 20, file);
    let mut line = Vec::new();
    let mut last = None;
    loop {
        line.clear();
        if lines.read_until(b'\n', &mut line).ok()? == 0 {
            return last;
        }
        // Pictures and what the tools answered are most of the file.
        let text = String::from_utf8_lossy(&line);
        let message = text.contains(r#""type":"text""#) || text.contains(r#""content":""#);
        let ours = message
            && !text.starts_with(r#"{"type":"api-request"#)
            && !text.contains(r#""type":"tool_result""#);
        if !ours || line.len() > 4 << 20 {
            continue;
        }
        let folded = fold(&text);
        if !wanted.iter().all(|w| folded.contains(&**w)) {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        for said in crate::history::lines(std::slice::from_ref(&entry)) {
            if let Line::You(text) | Line::Claude(text) = said
                && let Some(part) = around(&crate::page::plain(&text), wanted)
            {
                last = Some(part);
            }
        }
    }
}

/// The part of a text where the words are, if all are.
fn around(text: &str, wanted: &[String]) -> Option<String> {
    let folded = fold(text);
    let first = wanted
        .iter()
        .map(|w| folded.find(&**w))
        .collect::<Option<Vec<_>>>()?;
    let first = first.into_iter().min()?;
    // Folding keeps the number of letters, not always their size.
    let letters = folded[..first].chars().count().saturating_sub(60);
    let mut part: String = text.chars().skip(letters).take(400).collect();
    if letters > 0 {
        // From the start of a word.
        let rest = part
            .split_once(char::is_whitespace)
            .map(|(_, r)| r.to_string());
        part = format!("…{}", rest.unwrap_or(part));
    }
    Some(part.replace('\n', " "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn finds_by_what_was_said() {
        let root = std::env::temp_dir().join(format!("padlab-search-{}", std::process::id()));
        let folder = root.join("projects/one");
        std::fs::create_dir_all(&folder).unwrap_or_default();
        let entry = |kind: &str, content: Value| {
            json!({"type": kind, "cwd": "/work", "timestamp": "2026-12-22T10:00:00.000Z",
                "message": {"content": content}})
        };
        let write = |id: &str, entries: &[Value]| {
            let text: Vec<String> = entries.iter().map(Value::to_string).collect();
            let _ = std::fs::write(folder.join(format!("{id}.jsonl")), text.join("\n"));
        };
        let long = format!(
            "{} El **pago** con tarjeta falló en Bogotá",
            "antes ".repeat(40)
        );
        let answer = json!([{"type": "text", "text": long}]);
        write(
            "a",
            &[entry("user", json!("Hola")), entry("assistant", answer)],
        );
        write("b", &[entry("user", json!("El pago está bien"))]);
        let output = json!([{"type": "tool_result", "content": "pago tarjeta"}]);
        write(
            "c",
            &[entry("user", json!("Otra cosa")), entry("user", output)],
        );
        let find = |words| find(std::slice::from_ref(&root), words);
        let (both, one, none) = (find("Tarjeta, PAGO bogota."), find("pago"), find(" . "));
        std::fs::remove_dir_all(&root).unwrap_or_default();
        let ids: Vec<&str> = both.iter().map(|p| &*p.id).collect();
        assert_eq!(ids, ["a"]);
        assert!(both[0].claude.starts_with("…antes"), "{}", both[0].claude);
        assert!(
            both[0]
                .claude
                .ends_with("El pago con tarjeta falló en Bogotá")
        );
        assert_eq!((one.len(), none.len()), (2, 0));
    }
}
