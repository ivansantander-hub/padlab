//! Claude Code's own menus (`/usage`, `/mcp`, `/config`…), shown in the panel: the terminal where
//! the command was written stays open, its screen is read and the pad's buttons are its keys.
//! Letting go of it closes the menu, so it is never left open in the session.

use std::borrow::Cow;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

#[cfg(unix)]
use crate::talk::{Prompt, terminal::Terminal};

/// Rows and columns of a menu: what fits in the panel.
pub const SIZE: (u16, u16) = (31, 84);

/// Letters that look the same, in the column where they start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub column: u16,
    pub text: String,
    pub color: vt100::Color,
    pub back: vt100::Color,
    pub bold: bool,
    pub dim: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    pub rows: Vec<Vec<Piece>>,
    /// It ended, by itself or by a key.
    pub closed: bool,
}

impl View {
    /// Whether it waits for you to authorize something in the browser, which it just opened.
    pub fn asks_browser(&self) -> bool {
        let row = |r: &Vec<Piece>| r.iter().map(|p| format!("{} ", p.text)).collect::<String>();
        let text = self.rows.iter().map(row).collect::<String>().to_lowercase();
        !self.closed && text.contains("browser") && text.contains("https://")
    }
}

type Key = Cow<'static, [u8]>;

/// An open menu. Dropping it closes it.
#[derive(Clone, Debug)]
pub struct Menu {
    view: Arc<Mutex<View>>,
    keys: Sender<Key>,
    /// Something Claude asks: letting go of it leaves it there, unanswered.
    pub question: bool,
}

impl Menu {
    pub fn view(&self) -> View {
        self.view.lock().map(|v| v.clone()).unwrap_or_default()
    }

    pub fn press(&self, key: &'static [u8]) {
        let _ = self.keys.send(key.into());
    }

    /// Pastes a text where it asks for one, without what could act as a key.
    pub fn paste(&self, text: &str) {
        let text: String = text.trim().chars().filter(|c| !c.is_control()).collect();
        let keys = format!("\x1b[200~{text}\x1b[201~").into_bytes();
        let _ = self.keys.send(keys.into());
    }

    /// One that only shows this screen, for the samples and the tests, and the keys it gets.
    pub fn sample(screen: &str) -> (Menu, std::sync::mpsc::Receiver<Key>) {
        let mut parser = vt100::Parser::new(SIZE.0, SIZE.1, 0);
        parser.process(screen.replace('\n', "\r\n").as_bytes());
        let view = View {
            rows: read(parser.screen(), false),
            closed: false,
        };
        let (keys, pressed) = channel();
        let view = Arc::new(Mutex::new(view));
        let menu = Menu {
            view,
            keys,
            question: false,
        };
        (menu, pressed)
    }

    /// Follows the menu open in this terminal. `size` is the one to leave it with: that of the
    /// window that also shows the session.
    #[cfg(unix)]
    pub fn follow(
        mut terminal: Terminal,
        screen: Arc<Mutex<vt100::Parser>>,
        size: Option<(u16, u16)>,
        question: bool,
    ) -> Menu {
        use std::io::Write;
        use std::sync::mpsc::RecvTimeoutError;
        use std::time::{Duration, Instant};

        let (keys, pressed) = channel::<Key>();
        let view = Arc::new(Mutex::new(View::default()));
        let shared = Arc::clone(&view);
        std::thread::spawn(move || {
            let prompt = || {
                let screen = screen.lock();
                screen.is_ok_and(|s| Prompt::read(s.screen()).is_some())
            };
            let mut closing: Option<Instant> = None;
            loop {
                match pressed.recv_timeout(Duration::from_millis(40)) {
                    Ok(key) => {
                        if terminal.file.write_all(&key).is_err() {
                            break;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => {
                        // A menu inside another takes one Esc each.
                        for _ in 0..5 {
                            // Esc would say no to what it asks.
                            if question || prompt() {
                                break;
                            }
                            let _ = terminal.file.write_all(b"\x1b");
                            std::thread::sleep(Duration::from_millis(500));
                        }
                        break;
                    }
                }
                // The prompt is back, for a moment: it may be only passing by.
                closing = prompt().then(|| closing.unwrap_or_else(Instant::now));
                let closed = closing.is_some_and(|at| at.elapsed() > Duration::from_millis(250));
                let rows = screen
                    .lock()
                    .map(|s| read(s.screen(), question))
                    .unwrap_or_default();
                if let Ok(mut v) = shared.lock() {
                    if closing.is_none() {
                        v.rows = rows;
                    }
                    v.closed = closed || terminal.ended();
                    if v.closed {
                        break;
                    }
                }
            }
            if let Ok(mut v) = shared.lock() {
                v.closed = true;
            }
            if let Some(size) = size {
                terminal.resize(size);
                std::thread::sleep(Duration::from_millis(400));
            }
        });
        Menu {
            view,
            keys,
            question,
        }
    }
}

fn is_top(row: &str) -> bool {
    row.trim_start().starts_with("▔▔▔▔")
}

/// Whether a menu is on the screen, under its line.
#[cfg(unix)]
pub fn is_open(screen: &vt100::Screen) -> bool {
    screen.rows(0, screen.size().1).any(|r| is_top(&r))
}

/// The menu: what is under its line, or without one, the last rows.
fn read(screen: &vt100::Screen, question: bool) -> Vec<Vec<Piece>> {
    let (_, columns) = screen.size();
    let plain: Vec<String> = screen.rows(0, columns).collect();
    let full = |row: &String| !row.trim().is_empty();
    let Some(last) = plain.iter().rposition(full) else {
        return Vec::new();
    };
    // What it asks goes from a thinner line to its options.
    let option = plain.iter().rposition(|r| r.trim_start().starts_with('❯'));
    let line = |r: &String| r.trim_start().starts_with("────");
    let asks = option.and_then(|o| plain[..o].iter().rposition(line));
    let top = plain.iter().rposition(|r| is_top(r));
    let start = top.or(asks.filter(|_| question)).map_or_else(
        || (last + 1).saturating_sub(usize::from(SIZE.0)),
        |top| top + 1,
    );
    (start..=last)
        .filter_map(|row| u16::try_from(row).ok())
        .map(|row| pieces(screen, row, columns))
        .collect()
}

fn pieces(screen: &vt100::Screen, row: u16, columns: u16) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    let mut blank = true;
    for column in 0..columns {
        let Some(cell) = screen.cell(row, column) else {
            break;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let (mut color, mut back) = (cell.fgcolor(), cell.bgcolor());
        if cell.inverse() {
            // What has no color of its own needs one to be seen.
            let own = |c, other| if c == vt100::Color::Default { other } else { c };
            (color, back) = (
                own(back, vt100::Color::Idx(0)),
                own(color, vt100::Color::Idx(7)),
            );
        }
        let text = match cell.contents() {
            "" => " ",
            text => text,
        };
        if text == " " && back == vt100::Color::Default {
            blank = true;
            continue;
        }
        let piece = Piece {
            column,
            text: text.to_string(),
            color,
            back,
            bold: cell.bold(),
            dim: cell.dim(),
        };
        match out.last_mut() {
            Some(last)
                if !blank
                    && (last.color, last.back, last.bold, last.dim)
                        == (piece.color, piece.back, piece.bold, piece.dim) =>
            {
                last.text.push_str(text);
            }
            _ => out.push(piece),
        }
        blank = false;
    }
    out
}

/// A permission, for the sample.
pub fn sample_question() -> Menu {
    let line = "─".repeat(usize::from(SIZE.1));
    let command = "rm -r \"$CACHE\"/old \"$CACHE\"/tmp";
    let text = format!(
        "⏺ Cleaning up\n{line}\n\x1b[1mBash command\x1b[0m\n\n  {command}\n  \x1b[2mRemove the old cache\x1b[0m\n\n\
         Do you want to proceed?\n\x1b[38;5;153m❯ 1. Yes\x1b[0m\n  2. No\n\n\x1b[2mesc to cancel\x1b[0m"
    );
    let mut parser = vt100::Parser::new(SIZE.0, SIZE.1, 0);
    parser.process(text.replace('\n', "\r\n").as_bytes());
    let mut menu = Menu::sample("").0;
    menu.question = true;
    if let Ok(mut view) = menu.view.lock() {
        view.rows = read(parser.screen(), true);
    }
    menu
}

/// What Claude asks the first time in a folder, for the sample.
pub const TRUST: &str = "▔▔▔▔▔▔▔▔
 \x1b[1mTrust this folder?\x1b[0m

 /work/web-shop

 \x1b[2mFiles here can run code without asking.\x1b[0m

 \x1b[38;5;153m❯ No, exit\x1b[0m
   Yes, I trust this folder

 \x1b[2menter to confirm · esc to cancel\x1b[0m";

/// A screen of `/usage`, for the sample.
pub const SAMPLE: &str = "▔▔▔▔▔▔▔▔
  Settings  Status   Config   \x1b[7m Usage \x1b[0m   Stats

  \x1b[1mCurrent session\x1b[0m
  \x1b[38;2;177;185;249m█████████████▌\x1b[38;2;80;83;112m████████████████████████████████████\x1b[0m  29% used
  \x1b[2mResets 5am\x1b[0m

  \x1b[1mCurrent week (all models)\x1b[0m
  \x1b[38;2;177;185;249m████\x1b[38;2;80;83;112m██████████████████████████████████████████████\x1b[0m  8% used
  \x1b[2mResets Dec 28 at 6pm\x1b[0m

  \x1b[1mWhat's contributing to your usage?\x1b[0m
  \x1b[2mApproximate · sessions on this computer only\x1b[0m

  \x1b[2m←/→ to switch · esc to close\x1b[0m";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_when_it_waits_for_the_browser() {
        let login = "Login\nBrowser didn't open? Use the URL below to sign in\n\n\
                     https://claude.ai/oauth/authorize?code=true\nPaste code here if prompted";
        assert!(Menu::sample(login).0.view().asks_browser());
        assert!(!Menu::sample(SAMPLE).0.view().asks_browser());
        let help = "Learn more: https://code.claude.com/docs";
        assert!(!Menu::sample(help).0.view().asks_browser());
    }

    #[test]
    fn pastes_only_the_text() {
        let (menu, keys) = Menu::sample(SAMPLE);
        menu.paste(" ab#\x1b[A1\n");
        let sent = keys.try_recv().unwrap_or_default();
        assert_eq!(&*sent, b"\x1b[200~ab#[A1\x1b[201~");
    }

    #[test]
    fn reads_what_is_under_its_line() {
        let (menu, _) = Menu::sample("old\n▔▔▔▔▔▔\n  \x1b[1mUsage\x1b[0m  29% used\n\n  esc");
        let rows = menu.view().rows;
        assert_eq!(rows.len(), 3);
        let words: Vec<_> = rows[0]
            .iter()
            .map(|p| (p.column, &*p.text, p.bold))
            .collect();
        assert_eq!(
            words,
            [(2, "Usage", true), (9, "29%", false), (13, "used", false)]
        );
        let (menu, _) = Menu::sample("Continue?\n\x1b[7m yes \x1b[0m");
        let rows = menu.view().rows;
        assert_eq!(rows.len(), 2, "without its line, all of it");
        assert_eq!(rows[1][0].text, " yes ");
        assert_eq!(rows[1][0].back, vt100::Color::Idx(7));
    }

    #[test]
    fn a_question_is_shown_without_what_is_above() {
        let rows = sample_question().view().rows;
        let first = rows.first().map(|r| r[0].text.clone());
        assert_eq!(first.as_deref(), Some("Bash"));
        assert_eq!(rows.len(), 10);
    }
}
