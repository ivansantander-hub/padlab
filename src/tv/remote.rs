//! The TV's part of the panel: what is chosen, and what each button does. It only decides; the
//! module does it and `panel_view` draws it.

use super::{Command, Key, State, Video};
use crate::input::Control;
use crate::panel::Keys;

/// How much a press moves the volume, and what was sent.
const STEP: i8 = 2;
const SKIP: i64 = 30;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Rows,
    /// The videos a search found.
    Found,
    Files,
    /// The code that the TV shows.
    Code,
}

/// What can be done, one thing per row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Row {
    #[default]
    Volume,
    Say,
    YouTube,
    App(usize),
    Sent,
    Send,
    Mirror,
    /// Say where each window goes.
    Windows,
    Pair,
    Other,
}

#[derive(Clone, Debug, Default)]
pub struct Remote {
    pub page: Page,
    pub row: Row,
    /// The chosen one in the list on screen.
    pub at: usize,
    pub code: [u8; super::youtube::DIGITS],
    pub digit: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Stay,
    /// Out of the TV.
    Leave,
    /// Listen for what to look for on YouTube.
    Listen,
    /// Listen for where each window goes.
    Arrange,
    Do(Command),
}

/// What there is for this TV, in order.
pub fn rows(state: &State) -> Vec<Row> {
    let Some(tv) = &state.tv else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    rows.extend(tv.volume.as_ref().map(|_| Row::Volume));
    rows.extend(state.sent.as_ref().map(|_| Row::Sent));
    if state.paired {
        rows.extend([Row::Say, Row::YouTube]);
    } else {
        rows.push(Row::Pair);
    }
    rows.extend((0..state.apps.len()).map(Row::App));
    if tv.plays() {
        rows.push(Row::Send);
    }
    if cfg!(target_os = "macos") {
        rows.extend([Row::Mirror, Row::Windows]);
    }
    if state.paired {
        rows.push(Row::Pair);
    }
    rows.extend((!state.others.is_empty()).then_some(Row::Other));
    rows
}

impl Remote {
    /// The chosen row, which may have gone.
    pub fn chosen(&self, rows: &[Row]) -> usize {
        rows.iter().position(|r| *r == self.row).unwrap_or_default()
    }

    /// What was asked for is being looked up.
    pub fn searching(&mut self) {
        (self.page, self.at) = (Page::Found, 0);
    }

    pub fn code(&self) -> String {
        self.code.map(|d| char::from(b'0' + d)).iter().collect()
    }

    pub fn input(&mut self, state: &State, keys: &Keys, side: i32) -> Outcome {
        match self.page {
            Page::Rows => self.rows_input(state, keys, side),
            Page::Found => self.found_input(state, keys),
            Page::Files => self.files_input(state, keys, side),
            Page::Code => self.code_input(keys, side),
        }
    }

    fn go(&mut self, page: Page) {
        (self.page, self.at) = (page, 0);
    }

    fn rows_input(&mut self, state: &State, keys: &Keys, side: i32) -> Outcome {
        let on = |control: Control| keys.pressed.contains(&control);
        if on(Control::B) {
            return Outcome::Leave;
        }
        let rows = rows(state);
        let last = rows.len().saturating_sub(1);
        let at = self.chosen(&rows);
        if keys.moved != 0 {
            let at = at.saturating_add_signed(keys.moved as isize).min(last);
            self.row = rows.get(at).copied().unwrap_or_default();
        }
        let Some(row) = rows.get(self.chosen(&rows)).copied() else {
            return if on(Control::A) {
                Outcome::Do(Command::Look { anew: true })
            } else {
                Outcome::Stay
            };
        };
        if on(Control::Y) && matches!(row, Row::Mirror | Row::Windows) {
            return Outcome::Arrange;
        }
        if on(Control::Y) {
            return if state.paired {
                Outcome::Listen
            } else {
                self.go(Page::Code);
                Outcome::Stay
            };
        }
        if side != 0 {
            let ahead = side > 0;
            return Outcome::Do(match row {
                Row::YouTube => Command::Press(if ahead { Key::Next } else { Key::Previous }),
                Row::Sent if state.sent.as_ref().is_some_and(|s| !s.picture) => {
                    Command::Skip(if ahead { SKIP } else { -SKIP })
                }
                Row::Mirror if state.shared.is_some() => Command::Share { ahead },
                _ => Command::Volume(if ahead { STEP } else { -STEP }),
            });
        }
        if on(Control::X) && state.sent.is_some() {
            return Outcome::Do(Command::Stop);
        }
        if !on(Control::A) {
            return Outcome::Stay;
        }
        match row {
            Row::Say => Outcome::Listen,
            Row::YouTube => Outcome::Do(Command::Press(if state.paused {
                Key::Play
            } else {
                Key::Pause
            })),
            Row::App(at) => Outcome::Do(Command::App(at)),
            Row::Sent if state.sent.as_ref().is_some_and(|s| !s.picture) => {
                Outcome::Do(Command::Hold)
            }
            Row::Send => {
                self.go(Page::Files);
                Outcome::Do(Command::List(None))
            }
            Row::Mirror => Outcome::Do(Command::Mirror),
            Row::Windows => Outcome::Arrange,
            Row::Pair => {
                self.go(Page::Code);
                self.digit = 0;
                Outcome::Stay
            }
            Row::Other => Outcome::Do(Command::Other),
            Row::Volume | Row::Sent => Outcome::Stay,
        }
    }

    fn step(&mut self, keys: &Keys, count: usize) {
        let to = self.at.saturating_add_signed(keys.moved as isize);
        self.at = to.min(count.saturating_sub(1));
    }

    fn found_input(&mut self, state: &State, keys: &Keys) -> Outcome {
        let on = |control: Control| keys.pressed.contains(&control);
        self.step(keys, state.found.len());
        if on(Control::B) {
            self.go(Page::Rows);
        } else if on(Control::Y) {
            return Outcome::Listen;
        } else if on(Control::A)
            && let Some(video) = self.video(state)
        {
            self.go(Page::Rows);
            self.row = Row::YouTube;
            return Outcome::Do(Command::Play(video.clone()));
        }
        Outcome::Stay
    }

    fn video<'a>(&self, state: &'a State) -> Option<&'a Video> {
        // The ones on screen are from the search before until it ends.
        let ready = state.doing != Some(super::Doing::Searching);
        state.found.get(self.at).filter(|_| ready)
    }

    fn files_input(&mut self, state: &State, keys: &Keys, side: i32) -> Outcome {
        let on = |control: Control| keys.pressed.contains(&control);
        let Some(folder) = &state.folder else {
            self.go(Page::Rows);
            return Outcome::Stay;
        };
        let entries = folder.entries.as_deref().unwrap_or_default();
        self.step(keys, entries.len());
        if on(Control::B) || side < 0 {
            let Some(path) = &folder.path else {
                if on(Control::B) {
                    self.go(Page::Rows);
                }
                return Outcome::Stay;
            };
            self.at = 0;
            let first = super::files::places().iter().any(|p| p.path == *path);
            let up = path.parent().filter(|_| !first);
            return Outcome::Do(Command::List(up.map(Into::into)));
        }
        let Some(entry) = entries.get(self.at) else {
            return Outcome::Stay;
        };
        if entry.folder && (on(Control::A) || side > 0) {
            self.at = 0;
            return Outcome::Do(Command::List(Some(entry.path.clone())));
        }
        if !entry.folder && on(Control::A) {
            self.go(Page::Rows);
            self.row = Row::Sent;
            return Outcome::Do(Command::Send(entry.path.clone()));
        }
        Outcome::Stay
    }

    fn code_input(&mut self, keys: &Keys, side: i32) -> Outcome {
        let on = |control: Control| keys.pressed.contains(&control);
        let last = self.code.len() - 1;
        self.digit = self.digit.saturating_add_signed(side as isize).min(last);
        // Up is more.
        let turned = i32::from(self.code[self.digit]) - keys.moved;
        self.code[self.digit] = u8::try_from(turned.rem_euclid(10)).unwrap_or_default();
        if on(Control::B) {
            self.go(Page::Rows);
        } else if on(Control::X) {
            (self.code, self.digit) = Default::default();
        } else if on(Control::A) {
            self.go(Page::Rows);
            return Outcome::Do(Command::Pair(self.code()));
        }
        Outcome::Stay
    }
}

#[cfg(test)]
mod tests {
    use super::super::{App, Folder, sample_state};
    use super::*;

    struct Pad {
        remote: Remote,
        state: State,
    }

    impl Pad {
        fn new() -> Pad {
            Pad {
                remote: Remote::default(),
                state: sample_state(),
            }
        }

        fn press(&mut self, control: Control) -> Outcome {
            let side = i32::from(control == Control::Right) - i32::from(control == Control::Left);
            let keys = Keys {
                pressed: &[control],
                ..Keys::default()
            };
            self.remote.input(&self.state, &keys, side)
        }

        fn step(&mut self, moved: i32) {
            let keys = Keys {
                moved,
                ..Keys::default()
            };
            assert_eq!(self.remote.input(&self.state, &keys, 0), Outcome::Stay);
        }

        fn at(&mut self, row: Row) -> &mut Self {
            self.remote.row = row;
            self
        }
    }

    #[test]
    fn the_sides_are_the_volume_unless_something_plays_there() {
        let mut pad = Pad::new();
        let turn = |by| Outcome::Do(Command::Volume(by));
        assert_eq!(pad.press(Control::Right), turn(STEP));
        assert_eq!(pad.at(Row::App(0)).press(Control::Left), turn(-STEP));
        assert_eq!(
            pad.at(Row::YouTube).press(Control::Right),
            Outcome::Do(Command::Press(Key::Next))
        );
        assert_eq!(
            pad.at(Row::Sent).press(Control::Left),
            Outcome::Do(Command::Skip(-SKIP))
        );
    }

    /// Elsewhere there is no such row.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_sides_choose_how_the_screen_is_shared_once_it_is() {
        let mut pad = Pad::new();
        let press = |pad: &mut Pad| pad.at(Row::Mirror).press(Control::Right);
        pad.state.shared = None;
        assert_eq!(press(&mut pad), Outcome::Do(Command::Volume(STEP)));
        pad.state.shared = Some(Default::default());
        let other = Outcome::Do(Command::Share { ahead: true });
        assert_eq!(press(&mut pad), other);
        assert_eq!(pad.press(Control::A), Outcome::Do(Command::Mirror));
    }

    #[test]
    fn y_moves_windows_on_the_rows_of_the_screen() {
        let mut pad = Pad::new();
        for row in [Row::Mirror, Row::Windows] {
            if rows(&pad.state).contains(&row) {
                assert_eq!(pad.at(row).press(Control::Y), Outcome::Arrange);
            }
        }
        assert_eq!(pad.at(Row::Volume).press(Control::Y), Outcome::Listen);
    }

    #[test]
    fn y_asks_for_a_video_and_a_plays_it() {
        let mut pad = Pad::new();
        assert_eq!(pad.press(Control::Y), Outcome::Listen);
        pad.remote.searching();
        pad.step(1);
        let second = pad.state.found[1].clone();
        assert_eq!(pad.press(Control::A), Outcome::Do(Command::Play(second)));
        assert_eq!(
            (pad.remote.page, pad.remote.row),
            (Page::Rows, Row::YouTube)
        );
    }

    #[test]
    fn what_a_search_replaces_is_not_played() {
        let mut pad = Pad::new();
        pad.remote.searching();
        pad.state.doing = Some(super::super::Doing::Searching);
        assert_eq!(pad.press(Control::A), Outcome::Stay);
    }

    #[test]
    fn without_its_youtube_it_asks_for_the_code() {
        let mut pad = Pad::new();
        pad.state.paired = false;
        assert!(!rows(&pad.state).contains(&Row::Say));
        assert_eq!(pad.press(Control::Y), Outcome::Stay);
        assert_eq!(pad.remote.page, Page::Code);
        pad.step(-3);
        pad.press(Control::Right);
        pad.step(1);
        let code = "390000000000".to_string();
        assert_eq!(pad.press(Control::A), Outcome::Do(Command::Pair(code)));
    }

    #[test]
    fn finds_a_file_and_sends_it() {
        let mut pad = Pad::new();
        assert_eq!(
            pad.at(Row::Send).press(Control::A),
            Outcome::Do(Command::List(None))
        );
        assert_eq!(
            pad.press(Control::A),
            Outcome::Do(Command::List(Some("trip".into())))
        );
        pad.step(1);
        assert_eq!(
            pad.press(Control::A),
            Outcome::Do(Command::Send("a.mp4".into()))
        );
        assert_eq!(pad.remote.row, Row::Sent);
    }

    #[test]
    fn goes_up_to_the_places_and_out() {
        let mut pad = Pad::new();
        pad.remote.page = Page::Files;
        pad.state.folder = Some(Folder {
            path: Some("/work/films/trip".into()),
            entries: None,
        });
        assert_eq!(
            pad.press(Control::B),
            Outcome::Do(Command::List(Some("/work/films".into())))
        );
        pad.state.folder = Some(Folder {
            path: None,
            entries: Some(Vec::new()),
        });
        assert_eq!(pad.press(Control::Left), Outcome::Stay);
        assert_eq!(pad.remote.page, Page::Files);
        pad.press(Control::B);
        assert_eq!(pad.remote.page, Page::Rows);
        assert_eq!(pad.press(Control::B), Outcome::Leave);
    }

    #[test]
    fn a_row_that_went_leaves_the_first_one() {
        let mut pad = Pad::new();
        pad.at(Row::Sent);
        assert_eq!(pad.press(Control::X), Outcome::Do(Command::Stop));
        pad.state.sent = None;
        assert_eq!(pad.remote.chosen(&rows(&pad.state)), 0);
        assert_eq!(pad.press(Control::X), Outcome::Stay);
    }

    #[test]
    fn offers_only_what_the_tv_has() {
        let mut state = sample_state();
        state.apps = vec![App {
            id: "Netflix",
            name: "Netflix",
            open: false,
        }];
        state.tv.as_mut().unwrap().volume = None;
        let list = rows(&state);
        assert!(!list.contains(&Row::Volume) && !list.contains(&Row::App(1)));
        state.tv = None;
        assert_eq!(rows(&state), []);
        let mut remote = Remote::default();
        let keys = Keys {
            pressed: &[Control::A],
            ..Keys::default()
        };
        assert_eq!(
            remote.input(&state, &keys, 0),
            Outcome::Do(Command::Look { anew: true })
        );
    }
}
