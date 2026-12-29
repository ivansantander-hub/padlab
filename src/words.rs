//! Words that dictation writes wrong, and how you want them: Claude's voice has no vocabulary of
//! its own to teach. One line of yours, «LearUp = lead up, leadup; Kinema = quinema».

use std::ops::Range;

/// What to write, and the words it was heard as.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Words(Vec<(String, Vec<String>)>);

impl Words {
    /// Reads the line. What has no «=», or nothing on a side, is left out.
    pub fn read(line: &str) -> Self {
        let mut list = Vec::new();
        for group in line.split([';', '\n']) {
            let Some((right, heard)) = group.split_once('=') else {
                continue;
            };
            let right = right.trim();
            for heard in heard.split(',') {
                let heard: Vec<String> = pieces(heard).map(|(_, word)| word).collect();
                if !right.is_empty() && !heard.is_empty() {
                    list.push((right.to_string(), heard));
                }
            }
        }
        // The longest first: «abre lead up» before «lead up».
        list.sort_by_key(|(_, heard)| std::cmp::Reverse(heard.len()));
        Self(list)
    }

    /// The text with those words as you want them. Only whole words, however they are capitalized;
    /// the rest stays as it is.
    pub fn fix(&self, text: &str) -> String {
        if self.0.is_empty() {
            return text.to_string();
        }
        let words: Vec<(Range<usize>, String)> = pieces(text).collect();
        let mut out = String::with_capacity(text.len());
        let (mut at, mut copied) = (0, 0);
        while at < words.len() {
            let found = self
                .0
                .iter()
                .find(|(_, heard)| is_there(text, &words[at..], heard));
            let Some((right, heard)) = found else {
                at += 1;
                continue;
            };
            out.push_str(&text[copied..words[at].0.start]);
            out.push_str(right);
            at += heard.len();
            copied = words[at - 1].0.end;
        }
        out.push_str(&text[copied..]);
        out
    }
}

/// Each word of a text: where it is, and in lowercase.
fn pieces(text: &str) -> impl Iterator<Item = (Range<usize>, String)> + '_ {
    let mut from = 0;
    std::iter::from_fn(move || {
        let start = from + text[from..].find(char::is_alphanumeric)?;
        let rest = &text[start..];
        let len = rest.find(|c: char| !c.is_alphanumeric());
        let end = start + len.unwrap_or(rest.len());
        from = end;
        Some((start..end, text[start..end].to_lowercase()))
    })
}

/// Whether the words begin with these, with only spaces or hyphens between them.
fn is_there(text: &str, words: &[(Range<usize>, String)], heard: &[String]) -> bool {
    words.len() >= heard.len()
        && words.iter().zip(heard).all(|((_, word), h)| word == h)
        && words[..heard.len()].windows(2).all(|pair| {
            let between = &text[pair[0].0.end..pair[1].0.start];
            between.chars().all(|c| c.is_whitespace() || c == '-')
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINE: &str = "LearUp = lead up, leadup, IRAP; abre LearUp = abre liar; Kínema=quínema";

    fn fixed(text: &str) -> String {
        Words::read(MINE).fix(text)
    }

    #[test]
    fn writes_the_words_you_want() {
        assert_eq!(fixed("Lead up."), "LearUp.");
        assert_eq!(
            fixed("¿Abres lead-up, LeadUp o el irap?"),
            "¿Abres LearUp, LearUp o el LearUp?"
        );
        assert_eq!(fixed("lead\nup y QUÍNEMA"), "LearUp y Kínema");
    }

    #[test]
    fn leaves_the_rest_alone() {
        for text in [
            "",
            "misleadup leadups",
            "lead. Up",
            "lead",
            "no vas a liar nada",
            "  a  b\n",
        ] {
            assert_eq!(fixed(text), text);
        }
    }

    #[test]
    fn a_word_that_exists_changes_only_with_its_company() {
        assert_eq!(fixed("Abre liar en QA"), "abre LearUp en QA");
    }

    #[test]
    fn an_unfinished_line_changes_nothing() {
        for line in ["", "LearUp", "LearUp =", "= lead up", ";;, =,"] {
            assert_eq!(Words::read(line).fix("lead up"), "lead up");
        }
    }
}
