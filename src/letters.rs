//! The column of letters beside a list that goes from A to Z: up and down go through the letters
//! that have something, and the list follows. The switcher's apps and Claude's commands share it.

use crate::switcher::initial;

/// The column, while it has the focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Letters {
    /// The letter in focus.
    pub at: usize,
    /// What was selected before, to go back to.
    from: usize,
}

/// The letters of a sorted list, each with where it starts; `start` is the place of the first
/// name.
pub fn of<'a>(names: impl Iterator<Item = &'a str>, start: usize) -> Vec<(char, usize)> {
    let mut out: Vec<(char, usize)> = Vec::new();
    for (i, name) in names.enumerate() {
        let letter = initial(name);
        if out.last().is_none_or(|(l, _)| *l != letter) {
            out.push((letter, start + i));
        }
    }
    out
}

impl Letters {
    /// Opens on the letter of what is selected (the first one when it is above them all).
    pub fn open(letters: &[(char, usize)], selected: usize) -> Option<Letters> {
        let above = letters.iter().filter(|(_, at)| *at <= selected).count();
        (!letters.is_empty()).then(|| Letters {
            at: above.saturating_sub(1),
            from: selected,
        })
    }

    /// Up (-1) or down (+1). Returns what to select: the first one with that letter.
    pub fn step(&mut self, delta: i32, letters: &[(char, usize)]) -> usize {
        self.at = self
            .at
            .saturating_add_signed(delta as isize)
            .min(letters.len().saturating_sub(1));
        letters.get(self.at).map_or(self.from, |(_, at)| *at)
    }

    /// What was selected when it opened.
    pub const fn cancel(self) -> usize {
        self.from
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_through_the_letters_that_have_something() {
        let list = of(
            ["agents", "Álbum", "clear", "context", "model"].into_iter(),
            2,
        );
        assert_eq!(list, [('A', 2), ('C', 4), ('M', 6)]);
        let mut column = Letters::open(&list, 5).unwrap_or(Letters { at: 9, from: 9 });
        assert_eq!(column.at, 1, "on the letter of the selection");
        assert_eq!(column.step(1, &list), 6);
        assert_eq!(column.step(1, &list), 6, "and it ends there");
        assert_eq!(column.step(-5, &list), 2);
        assert_eq!(column.cancel(), 5);
        assert_eq!(Letters::open(&list, 0).map(|l| l.at), Some(0));
        assert_eq!(Letters::open(&[], 0), None);
    }
}
