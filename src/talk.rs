//! Talking to Claude without leaving the panel: PadLab opens a background session (`claude
//! attach`), or an empty prompt for a new agent, in a terminal nobody sees, holds Space there so
//! Claude's own voice listens, and reads from its screen what Claude understood.

// Pseudo-terminals are Unix only; elsewhere this only builds.
#![cfg_attr(not(unix), allow(dead_code, unused_imports))]
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Phase {
    /// The session is opening.
    #[default]
    Opening,
    Listening,
    /// No longer listening; Claude is finishing the text.
    Transcribing,
    /// The text is there to be sent.
    Ready,
    /// It heard nothing.
    Silent,
    Sent,
    /// Claude asks whether you trust this folder before working in it.
    Trust,
    /// The session did not open, or its voice did not start.
    Failed,
}

#[derive(Clone, Debug, Default)]
pub struct View {
    pub phase: Phase,
    /// What Claude understood so far.
    pub text: String,
}

/// Where Claude listens.
#[derive(Clone, Debug)]
pub struct Place {
    /// The shell command that shows its prompt.
    pub command: String,
    /// Rows and columns of the terminal. Claude draws a session for the last one that joined, so
    /// it takes the size of the one already showing it: neither redraws for the other.
    pub size: (u16, u16),
    /// Only write it down: what was said is in the view, and nothing is sent there.
    pub write_only: bool,
}

/// A terminal for a prompt nobody else shows: wide and tall enough for a long message.
pub const SIZE: (u16, u16) = (60, 160);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Order {
    Listen,
    Stop,
    Send,
}

/// A conversation by voice. Dropping it cancels: what was not sent is erased.
#[derive(Clone, Debug)]
pub struct Talk {
    view: Arc<Mutex<View>>,
    orders: Sender<Order>,
}

impl Talk {
    /// Opens the prompt and starts to listen.
    pub fn start(place: Place) -> Talk {
        let view = Arc::new(Mutex::new(View::default()));
        let (orders, inbox) = channel();
        let shared = Arc::clone(&view);
        std::thread::spawn(move || {
            let set = |phase, text: &str| {
                if let Ok(mut v) = shared.lock() {
                    *v = View {
                        phase,
                        text: text.to_string(),
                    };
                }
            };
            if converse(&place, &inbox, &set).is_err() {
                set(Phase::Failed, "");
            }
        });
        Talk { view, orders }
    }

    /// One that only shows this, for the samples.
    pub fn sample(phase: Phase, text: &str) -> Talk {
        let view = View {
            phase,
            text: text.to_string(),
        };
        Talk {
            view: Arc::new(Mutex::new(view)),
            orders: channel().0,
        }
    }

    pub fn view(&self) -> View {
        self.view.lock().map(|v| v.clone()).unwrap_or_default()
    }

    /// Y: stop listening, or go on talking.
    pub fn toggle(&self) {
        let order = match self.view().phase {
            Phase::Listening => Order::Stop,
            Phase::Ready | Phase::Silent => Order::Listen,
            _ => return,
        };
        let _ = self.orders.send(order);
    }

    /// A: send it, once Claude finishes the text; or trust the folder.
    pub fn send(&self) {
        let _ = self.orders.send(Order::Send);
    }
}

/// How often Space repeats, like a key held down.
const REPEAT: Duration = Duration::from_millis(30);
const OPENING: Duration = Duration::from_secs(12);
/// Claude listens after a moment of holding Space.
const STARTING: Duration = Duration::from_secs(4);
/// The text must stay the same this long to be final.
const SETTLED: Duration = Duration::from_millis(700);
const TRANSCRIBING: Duration = Duration::from_secs(12);
/// The screen we read is larger than any window: if Claude draws for another terminal, nothing
/// is cut or written over.
const CANVAS: (u16, u16) = (200, 500);

#[cfg(not(unix))]
fn converse(_: &Place, _: &Receiver<Order>, _: &dyn Fn(Phase, &str)) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(unix)]
fn converse(
    place: &Place,
    inbox: &Receiver<Order>,
    set: &dyn Fn(Phase, &str),
) -> std::io::Result<()> {
    use std::io::{Read, Write};

    let mut terminal = terminal::Terminal::open(&place.command, place.size)?;
    let screen = Arc::new(Mutex::new(vt100::Parser::new(CANVAS.0, CANVAS.1, 0)));
    let mut output = terminal.file.try_clone()?;
    let painted = Arc::clone(&screen);
    std::thread::spawn(move || {
        let mut buffer = [0_u8; 8192];
        while let Ok(n @ 1..) = output.read(&mut buffer) {
            if let Ok(mut p) = painted.lock() {
                p.process(&buffer[..n]);
            }
        }
    });
    let look = || {
        screen
            .lock()
            .ok()
            .and_then(|p| Prompt::read(p.screen()))
            .unwrap_or_default()
    };
    let mut phase = Phase::Opening;
    let mut since = Instant::now();
    let mut send = false;
    // What the prompt already had: a draft that is not ours to erase.
    let mut draft = String::new();
    let mut text = String::new();
    // What the prompt suggests while nobody talks.
    let mut suggestion = String::new();
    let mut heard = false;
    let mut changed = Instant::now();
    loop {
        let order = inbox.recv_timeout(REPEAT);
        let now = Instant::now();
        let spent = now.duration_since(since);
        let prompt = look();
        if prompt.text != text {
            text.clone_from(&prompt.text);
            changed = now;
        }
        if !prompt.busy {
            suggestion.clone_from(&prompt.hearing);
        }
        let steady = now.duration_since(changed) >= SETTLED;
        let next = match order {
            Err(RecvTimeoutError::Disconnected) => {
                if phase != Phase::Opening && !place.write_only {
                    erase(&mut terminal.file, &look, &draft)?;
                }
                return Ok(());
            }
            Ok(Order::Send) if phase == Phase::Trust => {
                accept_trust(&mut terminal.file, &screen)?;
                Some(Phase::Opening)
            }
            Ok(Order::Send) if phase != Phase::Silent => {
                send = true;
                (phase == Phase::Listening).then_some(Phase::Transcribing)
            }
            Ok(Order::Stop) if phase == Phase::Listening => Some(Phase::Transcribing),
            Ok(Order::Listen) if matches!(phase, Phase::Ready | Phase::Silent) => {
                heard = false;
                Some(Phase::Listening)
            }
            _ => None,
        }
        .or_else(|| match phase {
            Phase::Opening if prompt.open && spent > Duration::from_millis(400) && steady => {
                draft.clone_from(&text);
                Some(Phase::Listening)
            }
            Phase::Opening if trust_question(&screen).is_some() && spent > SETTLED => {
                Some(Phase::Trust)
            }
            Phase::Opening if spent > OPENING || terminal.ended() => Some(Phase::Failed),
            Phase::Listening if !heard && spent > STARTING => Some(Phase::Failed),
            Phase::Transcribing
                if (steady && !prompt.busy && spent > SETTLED) || spent > TRANSCRIBING =>
            {
                Some(if text.is_empty() {
                    Phase::Silent
                } else {
                    Phase::Ready
                })
            }
            _ => None,
        });
        if let Some(next) = next {
            phase = next;
            since = now;
        }
        match phase {
            Phase::Listening => {
                heard |= prompt.busy;
                terminal.file.write_all(b" ")?;
            }
            Phase::Ready if send && place.write_only => {
                set(Phase::Sent, &text);
                return Ok(());
            }
            Phase::Ready if send => {
                terminal.file.write_all(b"\r")?;
                std::thread::sleep(Duration::from_millis(600));
                set(Phase::Sent, &text);
                return Ok(());
            }
            Phase::Silent => send = false,
            Phase::Failed => {
                set(Phase::Failed, "");
                return erase(&mut terminal.file, &look, &draft);
            }
            _ => {}
        }
        // Until Claude says it listens, talking would lose the first words.
        let shown = if phase == Phase::Listening && !heard {
            Phase::Opening
        } else {
            phase
        };
        // The words appear as they are heard, before they are final.
        let live = prompt.busy && prompt.hearing != suggestion;
        set(shown, if live { &prompt.hearing } else { &text });
    }
}

/// Whether Claude asks to trust the folder, and if the answer in focus is yes.
#[cfg(unix)]
fn trust_question(screen: &Mutex<vt100::Parser>) -> Option<bool> {
    let screen = screen.lock().ok()?;
    let rows: Vec<String> = screen.screen().rows(0, CANVAS.1).collect();
    let asks = rows.iter().any(|r| r.to_lowercase().contains("trust"));
    let focused = rows.iter().find(|r| r.trim_start().starts_with('❯'))?;
    let other = rows.iter().any(|r| r.trim_start().starts_with("No, exit"));
    let yes = focused.contains("Yes, I trust");
    (asks && (focused.contains("No, exit") || (yes && other))).then_some(yes)
}

#[cfg(unix)]
fn accept_trust(
    terminal: &mut std::fs::File,
    screen: &Mutex<vt100::Parser>,
) -> std::io::Result<()> {
    use std::io::Write;

    for _ in 0..4 {
        match trust_question(screen) {
            Some(true) => return terminal.write_all(b"\r"),
            Some(false) => terminal.write_all(b"\x1b[B")?,
            None => {}
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Ok(())
}

/// Opens a session, presses a key in it and leaves.
pub fn press(place: &Place, key: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::{Read, Write};

        let mut terminal = terminal::Terminal::open(&place.command, place.size)?;
        let mut output = terminal.file.try_clone()?;
        let (drawn, screen) = channel();
        std::thread::spawn(move || {
            let mut parser = vt100::Parser::new(CANVAS.0, CANVAS.1, 0);
            let mut buffer = [0_u8; 8192];
            while let Ok(n @ 1..) = output.read(&mut buffer) {
                parser.process(&buffer[..n]);
                let _ = drawn.send(Prompt::read(parser.screen()).is_some());
            }
        });
        let end = Instant::now() + OPENING;
        while !screen.recv_timeout(OPENING).unwrap_or(false) {
            if Instant::now() > end || terminal.ended() {
                return Err(std::io::ErrorKind::TimedOut.into());
            }
        }
        std::thread::sleep(Duration::from_millis(400));
        terminal.file.write_all(key)?;
        std::thread::sleep(Duration::from_millis(600));
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = (place, key);
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

/// Takes what was said out of the prompt, leaving the draft it had.
#[cfg(unix)]
fn erase(
    terminal: &mut std::fs::File,
    look: &dyn Fn() -> Prompt,
    draft: &str,
) -> std::io::Result<()> {
    use std::io::Write;

    // The last words come a moment after it stops listening.
    let start = Instant::now();
    let mut last = look();
    let mut since = start;
    while since.elapsed() < SETTLED && start.elapsed() < TRANSCRIBING {
        std::thread::sleep(REPEAT);
        let now = look();
        if now != last || now.busy {
            since = Instant::now();
            last = now;
        }
    }
    if last.text != draft {
        let said = last.text.strip_prefix(draft);
        match said.filter(|_| !draft.is_empty()) {
            Some(said) => terminal.write_all(&b"\x7f".repeat(said.chars().count()))?,
            None => terminal.write_all(b"\x15")?, // Ctrl+U: the whole line
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    Ok(())
}

/// Claude's prompt box, read from its screen.
#[derive(Debug, Default, PartialEq, Eq)]
struct Prompt {
    /// The box is there, ready for text.
    open: bool,
    text: String,
    /// The same with the dim text: a suggestion, or the words Claude is still hearing.
    hearing: String,
    /// The line above, at the right, says it listens or transcribes.
    busy: bool,
}

#[cfg(unix)]
impl Prompt {
    fn read(screen: &vt100::Screen) -> Option<Prompt> {
        let (_, cols) = screen.size();
        let line = |row: u16, dim: bool| -> String {
            (0..cols)
                .filter_map(|col| screen.cell(row, col))
                .filter(|cell| !cell.is_wide_continuation())
                .map(|cell| match cell.contents() {
                    "" => " ",
                    _ if cell.dim() && !dim => " ",
                    text => text,
                })
                .collect()
        };
        let plain: Vec<String> = screen.rows(0, cols).collect();
        let rule = |i: usize| plain[i].trim_start().starts_with("────");
        let top = (1..plain.len())
            .rev()
            .find(|i| plain[*i].trim_start().starts_with('❯') && rule(i - 1))?;
        let bottom = (top + 1..plain.len()).find(|i| rule(*i))?;
        let words = |dim: bool| {
            let lines = (top..bottom).filter_map(|i| Some(line(u16::try_from(i).ok()?, dim)));
            let all = lines.collect::<Vec<_>>().join(" ").replace('❯', " ");
            all.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        // As wide as the box, which may be narrower than the screen.
        let box_width = plain[top - 1].trim().chars().count();
        let status = top.checked_sub(2).map_or("", |i| plain[i].as_str());
        let aside = status.len() - status.trim_start().len() > box_width / 3;
        Some(Prompt {
            open: true,
            text: words(false),
            hearing: words(true),
            busy: aside
                && ["istening…", "ranscribing…"]
                    .iter()
                    .any(|w| status.contains(w)),
        })
    }
}

/// The size of a process's terminal.
#[cfg(unix)]
pub fn size_of(pid: i32) -> Option<(u16, u16)> {
    let out = std::process::Command::new("/bin/ps")
        .args(["-o", "tty=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let tty = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if tty.is_empty() || tty.contains('?') {
        return None;
    }
    let file = std::fs::File::open(format!("/dev/{tty}")).ok()?;
    // SAFETY: a zeroed winsize is valid, and the pointer lives through the call.
    let (done, size) = unsafe {
        use std::os::fd::AsRawFd;
        let mut size: libc::winsize = std::mem::zeroed();
        let done = libc::ioctl(file.as_raw_fd(), libc::TIOCGWINSZ as _, &raw mut size);
        (done, size)
    };
    (done == 0 && size.ws_row >= 10 && size.ws_col >= 40).then_some((size.ws_row, size.ws_col))
}

#[cfg(not(unix))]
pub fn size_of(_: i32) -> Option<(u16, u16)> {
    None
}

#[cfg(unix)]
mod terminal {
    use std::fs::File;
    use std::io::{Error, Result};
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Stdio};

    /// A command running in a terminal nobody sees; closed on drop.
    pub struct Terminal {
        pub file: File,
        child: Child,
    }

    impl Terminal {
        pub fn open(command: &str, (rows, cols): (u16, u16)) -> Result<Terminal> {
            let mut size = libc::winsize {
                ws_row: rows,
                ws_col: cols,
                ws_xpixel: 0,
                ws_ypixel: 0,
            };
            let (mut ours, mut theirs) = (0, 0);
            // SAFETY: the pointers are valid for the call; name and settings may be null.
            let opened = unsafe {
                libc::openpty(
                    &raw mut ours,
                    &raw mut theirs,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    &raw mut size,
                )
            };
            if opened != 0 {
                return Err(Error::last_os_error());
            }
            // SAFETY: openpty just gave us these two descriptors, and nothing else owns them.
            let (ours, theirs) =
                unsafe { (OwnedFd::from_raw_fd(ours), OwnedFd::from_raw_fd(theirs)) };
            // SAFETY: only marks the descriptor so the child does not inherit it.
            unsafe {
                use std::os::fd::AsRawFd;
                libc::fcntl(ours.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
            }
            let mut shell = crate::agents::shell(command);
            shell
                .env("TERM", "xterm-256color")
                .stdin(Stdio::from(theirs.try_clone()?))
                .stdout(Stdio::from(theirs.try_clone()?))
                .stderr(Stdio::from(theirs));
            // SAFETY: both calls are async-signal-safe; they make the terminal the child's own.
            unsafe {
                shell.pre_exec(|| {
                    if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                        return Err(Error::last_os_error());
                    }
                    Ok(())
                });
            }
            Ok(Terminal {
                file: File::from(ours),
                child: shell.spawn()?,
            })
        }
    }

    impl Terminal {
        pub fn ended(&mut self) -> bool {
            !matches!(self.child.try_wait(), Ok(None))
        }
    }

    impl Drop for Terminal {
        fn drop(&mut self) {
            if !self.ended()
                && let Ok(pid) = i32::try_from(self.child.id())
            {
                // SAFETY: signals the group the child leads; the session itself runs apart.
                unsafe { libc::kill(-pid, libc::SIGTERM) };
            }
            let _ = self.child.wait();
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn read(screen: &str) -> Option<Prompt> {
        let mut parser = vt100::Parser::new(12, 40, 0);
        parser.process(screen.replace('\n', "\r\n").as_bytes());
        Prompt::read(parser.screen())
    }

    #[test]
    fn reads_what_claude_understood() {
        let rule = "────────────────────";
        let screen = format!("{rule} title ─\n❯ Hola, agrega\n  las pruebas\n{rule}\n  ? for help");
        let status = " ".repeat(20) + "listening…";
        let listening = read(&format!("❯ old\n{status}\n{screen}")).unwrap_or_default();
        assert_eq!(listening.text, "Hola, agrega las pruebas");
        assert!(listening.busy);
        let hearing = format!("{status}\n{rule}\n❯ Hola, \x1b[2magrega las\x1b[0m\n{rule}\n");
        let hearing = read(&hearing).unwrap_or_default();
        assert_eq!(
            (&*hearing.text, &*hearing.hearing),
            ("Hola,", "Hola, agrega las")
        );
        let said = read(&format!("⏺ It is listening…\n{screen}")).unwrap_or_default();
        assert!(!said.busy, "words of the conversation do not count");
        let suggested = read(&format!("{rule}\n❯ \x1b[2mrun the tests\x1b[0m\n{rule}\n"));
        assert_eq!(suggested.map(|p| p.text).as_deref(), Some(""));
        assert_eq!(read("Do you want to proceed?\n❯ 1. Yes\n  2. No"), None);
    }

    /// A stand-in for Claude: a prompt that listens while Space is held, then writes the text.
    const FAKE: &str = r#"stty raw -echo; r=────────
    p() { printf '\033[2J\033[H%90s\r\n%s\r\n❯ %s\r\n%s\r\n' "$2" $r "$1" $r; }
    p '' ''; dd bs=1 count=3 2>/dev/null >/dev/null; p '' 'listening…'
    while k=$(dd bs=1 count=1 2>/dev/null; echo .); do
      case "$k" in ' .') p "$(printf 'run \033[2mthe\033[0m')" 'listening…';; *) break;; esac
    done"#;

    fn place(command: &str) -> Place {
        Place {
            command: command.into(),
            size: SIZE,
            write_only: false,
        }
    }

    fn wait(talk: &Talk, phase: Phase) -> View {
        let end = Instant::now() + Duration::from_secs(8);
        while talk.view().phase != phase {
            assert!(Instant::now() < end, "{phase:?}: {:?}", talk.view());
            std::thread::sleep(Duration::from_millis(10));
        }
        talk.view()
    }

    #[test]
    fn listens_in_a_hidden_terminal() {
        let talk = Talk::start(place(FAKE));
        wait(&talk, Phase::Listening);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(talk.view().text, "run the");
    }

    #[test]
    fn says_when_the_session_does_not_open() {
        let talk = Talk::start(place("exit 1"));
        assert_eq!(wait(&talk, Phase::Failed).text, "");
    }

    #[test]
    fn trusts_a_folder_only_when_you_say_so() {
        // Asks like Claude does, with «No» in focus; then says which answer it got.
        let ask = r#"stty raw -echo
        printf 'Trust this folder?\r\n ❯ No, exit\r\n   Yes, I trust this folder\r\n'
        dd bs=1 count=3 2>/dev/null >/dev/null
        printf '\033[HTrust this folder?\r\n   No, exit\r\n ❯ Yes, I trust this folder\r\n'
        r=────────; [ "$(dd bs=1 count=1 2>/dev/null | od -An -tu1 | tr -d ' ')" = 13 ] &&
        printf '\033[2J\033[H\r\n%s\r\n❯ trusted\r\n%s\r\n' $r $r; sleep 9"#;
        let talk = Talk::start(place(ask));
        wait(&talk, Phase::Trust);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(talk.view().phase, Phase::Trust, "it waits for you");
        talk.send();
        assert_eq!(wait(&talk, Phase::Opening).phase, Phase::Opening);
        let end = Instant::now() + Duration::from_secs(5);
        while talk.view().text != "trusted" {
            assert!(Instant::now() < end, "{:?}", talk.view());
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
