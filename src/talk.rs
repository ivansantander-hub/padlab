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
    /// Its prompt has a draft of yours, and what goes first needs it empty.
    Draft,
    /// The session did not open, or its voice did not start.
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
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
    /// Put before what you said when it is sent: a command, or a picture's path. Not earlier,
    /// because Claude does not listen while its prompt starts with «/».
    pub before: String,
    /// Start with what was copied, instead of listening.
    pub paste: bool,
}

/// A terminal for a prompt nobody else shows: wide and tall enough for a long message.
pub const SIZE: (u16, u16) = (60, 160);
/// To write down only, where the text is read from the screen: Claude scrolls a smaller prompt, and
/// the beginning of a long message would be lost.
pub const LONG: (u16, u16) = (200, 480);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Order {
    Listen,
    Stop,
    Send,
    /// Erase the last word.
    Erase,
    Paste,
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

    /// Erases the last word, once it stopped listening.
    pub fn erase(&self) {
        let _ = self.orders.send(Order::Erase);
    }

    /// Adds what is in the clipboard.
    pub fn paste(&self) {
        let _ = self.orders.send(Order::Paste);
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
/// Without its sign for this long, Claude no longer listens.
const GONE: Duration = Duration::from_secs(3);
/// The screen we read is larger than any window: if Claude draws for another terminal, nothing
/// is cut or written over.
const CANVAS: (u16, u16) = (200, 500);

#[cfg(not(unix))]
fn converse(_: &Place, _: &Receiver<Order>, _: &dyn Fn(Phase, &str)) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// Opens the prompt in a terminal nobody sees, and keeps its screen up to date.
#[cfg(unix)]
fn open(place: &Place) -> std::io::Result<(terminal::Terminal, Arc<Mutex<vt100::Parser>>)> {
    use std::io::Read;

    let terminal = terminal::Terminal::open(&place.command, place.size)?;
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
    Ok((terminal, screen))
}

/// Text as if it was pasted, so nothing in it is taken for a key.
fn pasted(text: &str) -> Vec<u8> {
    let kept = |c: &char| !c.is_control() || matches!(c, '\n' | '\t');
    let text: String = text.chars().filter(kept).collect();
    format!("\x1b[200~{text}\x1b[201~").into_bytes()
}

#[cfg(unix)]
fn converse(
    place: &Place,
    inbox: &Receiver<Order>,
    set: &dyn Fn(Phase, &str),
) -> std::io::Result<()> {
    use std::io::Write;

    let (mut terminal, screen) = open(place)?;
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
    let mut busy = Instant::now();
    let mut changed = Instant::now();
    let mut paste = place.paste;
    loop {
        let mut order = inbox.recv_timeout(REPEAT);
        if paste && phase == Phase::Silent && order == Err(RecvTimeoutError::Timeout) {
            paste = false;
            order = Ok(Order::Paste);
        }
        let now = Instant::now();
        let spent = now.duration_since(since);
        let prompt = look();
        if prompt.text != text {
            text.clone_from(&prompt.text);
            changed = now;
        }
        // It hides while Space is held, and is back before the last words are final.
        if !prompt.busy && !prompt.hearing.is_empty() {
            suggestion.clone_from(&prompt.hearing);
        }
        if prompt.busy {
            busy = now;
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
            Ok(Order::Erase) if phase == Phase::Ready && text != draft => {
                terminal.file.write_all(b"\x17")?; // Ctrl+W
                changed = now;
                None
            }
            Ok(Order::Paste) if matches!(phase, Phase::Ready | Phase::Silent) => {
                if let Some(copied) = crate::clipboard::content() {
                    // Apart from what was said.
                    let space = if text.is_empty() { "" } else { " " };
                    terminal
                        .file
                        .write_all(&pasted(&format!("{space}{copied}")))?;
                    changed = now;
                    Some(Phase::Ready)
                } else {
                    None
                }
            }
            // Everything was erased: nothing to send.
            Ok(Order::Send) if phase == Phase::Ready && text.is_empty() => None,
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
            // A prompt of our own has no draft to wait for.
            Phase::Opening if prompt.open && place.write_only && !place.paste => {
                Some(Phase::Listening)
            }
            Phase::Opening if prompt.open && spent > Duration::from_millis(400) && steady => {
                draft.clone_from(&text);
                let mixed = !place.before.is_empty() && !text.is_empty();
                Some(if mixed {
                    Phase::Draft
                } else if place.paste {
                    Phase::Silent
                } else {
                    Phase::Listening
                })
            }
            Phase::Opening if trust_question(&screen).is_some() && spent > SETTLED => {
                Some(Phase::Trust)
            }
            Phase::Opening if spent > OPENING || terminal.ended() => Some(Phase::Failed),
            Phase::Listening if !heard && spent > STARTING => Some(Phase::Failed),
            Phase::Listening | Phase::Transcribing if place.write_only && voice_failed(&screen) => {
                Some(Phase::Failed)
            }
            Phase::Listening if heard && now.duration_since(busy) > GONE => {
                Some(Phase::Transcribing)
            }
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
            Phase::Ready if send && steady && place.write_only => {
                set(Phase::Sent, &text);
                return Ok(());
            }
            // What was just erased or pasted has to show first.
            Phase::Ready if send && !steady => {}
            Phase::Ready if send => {
                if !place.before.is_empty() && !put_first(&mut terminal.file, &look, place)? {
                    set(Phase::Failed, "");
                    return erase(&mut terminal.file, &look, &draft);
                }
                terminal.file.write_all(b"\r")?;
                std::thread::sleep(Duration::from_millis(600));
                set(Phase::Sent, &shown_with(&place.before, &text));
                return Ok(());
            }
            Phase::Silent => send = false,
            Phase::Draft => {
                set(Phase::Draft, "");
                return Ok(());
            }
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
        let said = if live { &prompt.hearing } else { &text };
        set(shown, &shown_with(&place.before, said));
    }
}

/// Claude says its voice does not work: no network, for one. Only for a prompt of our own, as the
/// words of a conversation could say the same.
#[cfg(unix)]
fn voice_failed(screen: &Mutex<vt100::Parser>) -> bool {
    const SIGNS: [&str; 4] = [
        "Voice stream error",
        "Voice connection failed",
        "Voice input is failing",
        "dictation stopped",
    ];
    screen.lock().is_ok_and(|s| {
        let text = s.screen().contents();
        SIGNS.iter().any(|sign| text.contains(sign))
    })
}

/// What you said, after its command. A picture is drawn apart, so its path is not shown.
fn shown_with(before: &str, said: &str) -> String {
    let path = before.matches('/').count() > 1;
    format!("{}{said}", if path { "" } else { before })
}

/// Writes what goes before the text, at its start, and waits for it to show.
#[cfg(unix)]
fn put_first(
    terminal: &mut std::fs::File,
    look: &dyn Fn() -> Prompt,
    place: &Place,
) -> std::io::Result<bool> {
    use std::io::Write;

    let said = look().text;
    // Ctrl+A: the start of the line.
    terminal.write_all(b"\x01")?;
    std::thread::sleep(Duration::from_millis(100));
    terminal.write_all(&pasted(&place.before))?;
    let end = Instant::now() + STARTING;
    while Instant::now() < end {
        std::thread::sleep(REPEAT);
        let text = look().text;
        if text != said && text.ends_with(&said) {
            // A picture takes a moment more to become one.
            std::thread::sleep(SETTLED);
            return Ok(true);
        }
    }
    Ok(false)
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

/// How sending something without the voice ended.
#[derive(Clone, Debug)]
pub enum Typed {
    Sent,
    /// It opened a menu of its own, to go on from here.
    Menu(crate::menu::Menu),
    /// Nothing was sent: the prompt had a draft of yours.
    Draft,
    /// Nothing was sent: the prompt did not show up.
    Busy,
}

/// Writes something in a session's prompt and sends it. `shown` is the size of the window that
/// also shows the session, to leave it as it was.
pub fn type_in(place: &Place, text: &str, shown: Option<(u16, u16)>) -> std::io::Result<Typed> {
    #[cfg(unix)]
    {
        use std::io::Write;

        let (mut terminal, screen) = open(place)?;
        let look = || {
            let screen = screen.lock().ok()?;
            Prompt::read(screen.screen())
        };
        // Waits until the prompt is like this for a moment.
        let settles = |ready: &dyn Fn(&Prompt) -> bool, patience: Duration| {
            let end = Instant::now() + patience;
            let mut since: Option<Instant> = None;
            loop {
                let prompt = look().filter(|p| ready(p));
                match (prompt, since) {
                    (Some(p), Some(at)) if at.elapsed() >= SETTLED => return Some(p),
                    (Some(_), None) => since = Some(Instant::now()),
                    (None, _) => since = None,
                    _ => {}
                }
                if Instant::now() > end {
                    return None;
                }
                std::thread::sleep(REPEAT);
            }
        };
        let Some(before) = settles(&|_| true, OPENING) else {
            return Ok(Typed::Busy);
        };
        if !before.text.is_empty() {
            return Ok(Typed::Draft);
        }
        terminal.file.write_all(&pasted(text))?;
        if settles(&|p| !p.text.is_empty(), OPENING).is_none() {
            return Ok(Typed::Busy);
        }
        terminal.file.write_all(b"\r")?;
        std::thread::sleep(SETTLED);
        // Changing the model asks again; you already chose.
        let asks = screen.lock().is_ok_and(|s| confirms_model(s.screen()));
        if asks && text.starts_with("/model ") {
            terminal.file.write_all(b"\r")?;
        }
        let end = Instant::now() + Duration::from_secs(3);
        let menu = || {
            let screen = screen.lock();
            screen.is_ok_and(|s| {
                Prompt::read(s.screen()).is_none() && crate::menu::is_open(s.screen())
            })
        };
        while Instant::now() < end && !menu() {
            if settles(&|p| p.text.is_empty(), Duration::from_millis(800)).is_some() {
                if let Some(size) = shown.filter(|s| *s != place.size) {
                    terminal.resize(size);
                    std::thread::sleep(SETTLED);
                }
                return Ok(Typed::Sent);
            }
        }
        let shown = shown.filter(|s| *s != place.size);
        Ok(Typed::Menu(crate::menu::Menu::follow(
            terminal, screen, shown, false,
        )))
    }
    #[cfg(not(unix))]
    {
        let _ = (place, text, shown);
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

/// What a session is asking, to answer it here; `None` if its prompt is free. `shown` is as in
/// [`type_in`].
pub fn question(
    place: &Place,
    shown: Option<(u16, u16)>,
) -> std::io::Result<Option<crate::menu::Menu>> {
    #[cfg(unix)]
    {
        let (mut terminal, screen) = open(place)?;
        let end = Instant::now() + OPENING;
        let mut last = (String::new(), Instant::now());
        loop {
            std::thread::sleep(REPEAT * 3);
            let (text, free) = screen.lock().map_or_else(
                |_| (String::new(), false),
                |s| (s.screen().contents(), Prompt::read(s.screen()).is_some()),
            );
            if text != last.0 {
                last = (text, Instant::now());
            } else if !text.trim().is_empty() && last.1.elapsed() > SETTLED {
                let shown = shown.filter(|s| *s != place.size);
                let menu = crate::menu::Menu::follow(terminal, screen, shown, true);
                return Ok((!free).then_some(menu));
            }
            if Instant::now() > end || terminal.ended() {
                return Err(std::io::ErrorKind::TimedOut.into());
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (place, shown);
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

/// Claude asks whether to change the model, with «yes» in focus.
#[cfg(unix)]
fn confirms_model(screen: &vt100::Screen) -> bool {
    let (_, cols) = screen.size();
    let mut rows = screen.rows(0, cols);
    rows.any(|r| r.trim_start().starts_with("❯ 1. Yes, switch"))
}

/// Opens a session, presses a key in it and leaves.
pub fn press(place: &Place, key: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;

        let (mut terminal, screen) = open(place)?;
        let shown = || {
            screen
                .lock()
                .is_ok_and(|s| Prompt::read(s.screen()).is_some())
        };
        let end = Instant::now() + OPENING;
        while !shown() {
            if Instant::now() > end || terminal.ended() {
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            std::thread::sleep(REPEAT);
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
pub struct Prompt {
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
    pub fn read(screen: &vt100::Screen) -> Option<Prompt> {
        let (_, cols) = screen.size();
        let line = |row: u16, dim: bool| -> String {
            (0..cols)
                .filter_map(|col| screen.cell(row, col))
                .filter(|cell| !cell.is_wide_continuation())
                .map(|cell| match cell.contents() {
                    "" => " ",
                    // How loud you talk, drawn at the cursor.
                    "▁" | "▂" | "▃" | "▄" | "▅" | "▆" | "▇" | "█" => " ",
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
pub mod terminal {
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
        /// Tells who runs in it that its window changed.
        pub fn resize(&self, (rows, cols): (u16, u16)) {
            use std::os::fd::AsRawFd;
            let size = libc::winsize {
                ws_row: rows,
                ws_col: cols,
                ws_xpixel: 0,
                ws_ypixel: 0,
            };
            // SAFETY: the descriptor is ours and the size is valid for the call.
            unsafe {
                libc::ioctl(
                    self.file.as_raw_fd(),
                    libc::TIOCSWINSZ as _,
                    &raw const size,
                )
            };
        }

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
        let loud = read(&format!("{status}\n{rule}\n❯ Hola ▄\n{rule}\n")).unwrap_or_default();
        assert_eq!((&*loud.text, &*loud.hearing), ("Hola", "Hola"));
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
            before: String::new(),
            paste: false,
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

    /// What Claude suggests in an empty prompt is gone while it listens, and comes back while it
    /// still transcribes: nobody said it.
    #[test]
    fn a_suggestion_is_not_what_you_said() {
        let talk = Talk::start(place(
            r#"stty raw -echo; r=────────
            p() { printf '\033[2J\033[H%90s\r\n%s\r\n❯ \033[2m%s\033[0m\r\n%s\r\n' "$2" $r "$1" $r; }
            p 'Try it' ''; dd bs=1 count=3 2>/dev/null >/dev/null; p '' ''; sleep .1
            p '' 'listening…'; sleep .3; p 'Try it' 'transcribing…'; sleep .3; p 'Try it' ''; sleep 9"#,
        ));
        let end = Instant::now() + Duration::from_secs(8);
        while talk.view().phase != Phase::Silent {
            assert!(Instant::now() < end, "{:?}", talk.view());
            assert_eq!(talk.view().text, "");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// A prompt that shows what is pasted until Enter, and then `after`.
    fn typing(first: &str, after: &str) -> Place {
        place(&format!(
            r#"stty raw -echo; r=────────
            p() {{ printf '\033[2J\033[H\r\n%s\r\n❯ %s\r\n%s\r\n' $r "$1" $r; }}
            p '{first}'; t=''
            while k=$(dd bs=1 count=1 2>/dev/null; echo .); do
              [ "$k" = "$(printf '\r.')" ] && break; t="$t${{k%.}}"
              case "$t" in *201~) t=${{t#*200~}}; t=${{t%??????}}; p "$t";; esac
            done
            {after}; sleep 9"#
        ))
    }

    #[test]
    fn types_and_says_how_it_ended() {
        let type_it = |first, after| type_in(&typing(first, after), "/compact now", None).ok();
        assert!(matches!(type_it("", "p ''"), Some(Typed::Sent)));
        // It says which key it got, and then the prompt is back.
        let menu = r"printf '\033[2J\033[H▔▔▔▔▔\r\nChoose\r\n'
            printf 'got %s\r\n' $(dd bs=3 count=1 2>/dev/null | od -An -tx1 | tr -d ' ')
            dd bs=1 count=1 2>/dev/null >/dev/null; p ''";
        let Some(Typed::Menu(menu)) = type_it("", menu) else {
            panic!("no menu");
        };
        let until = |ready: &dyn Fn(&crate::menu::View) -> bool| {
            let end = Instant::now() + Duration::from_secs(5);
            while !ready(&menu.view()) {
                assert!(Instant::now() < end, "{:?}", menu.view());
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        until(&|v| v.rows.len() == 1);
        menu.press(b"\x1b[B");
        until(&|v| v.rows.len() == 2 && v.rows[1][1].text == "1b5b42");
        menu.press(b"\x1b");
        until(&|v| v.closed);
        assert!(matches!(type_it("a draft", "p ''"), Some(Typed::Draft)));
    }

    #[test]
    fn a_draft_is_never_mixed_with_a_command() {
        let mut place = typing("a draft", "p ''");
        place.before = "/compact ".into();
        wait(&Talk::start(place), Phase::Draft);
        assert_eq!(pasted("a\x1b[201~\rb"), b"\x1b[200~a[201~b\x1b[201~");
    }

    #[test]
    fn puts_the_command_before_what_you_said() {
        // After listening, it writes the text and waits for the paste that goes first.
        let fake = FAKE.replace("while", "stty min 0 time 5; while");
        let mut place = place(&format!(
            r#"{fake}; p 'run the tests' ''; t=''
            while :; do t="$t$(dd bs=1 count=1 2>/dev/null)"; case "$t" in *201~) break;; esac; done
            case "$t" in *'[200~/compact '*) p '/compact run the tests' '';; esac; sleep 9"#
        ));
        place.before = "/compact ".into();
        let talk = Talk::start(place);
        wait(&talk, Phase::Listening);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(talk.view().text, "/compact run the");
        talk.send();
        assert_eq!(wait(&talk, Phase::Sent).text, "/compact run the tests");
    }

    /// It uses the real clipboard, and puts its text back.
    #[test]
    #[ignore = "replaces what you copied"]
    fn starts_with_what_was_copied() {
        let before = crate::clipboard::text();
        crate::clipboard::copy("from another app");
        let mut place = typing("", "p ''");
        place.paste = true;
        let talk = Talk::start(place);
        assert_eq!(wait(&talk, Phase::Ready).text, "");
        std::thread::sleep(SETTLED);
        assert_eq!(talk.view().text, "from another app");
        talk.send();
        assert_eq!(wait(&talk, Phase::Sent).text, "from another app");
        crate::clipboard::copy(&before);
    }

    #[test]
    fn says_when_there_is_no_network() {
        let (loop_starts, error) = ("while k=", "printf 'Voice stream error: no connection'");
        let fake = FAKE.replace(
            loop_starts,
            &format!("sleep .3; {error}; sleep 9; while k="),
        );
        let mut place = place(&fake);
        place.write_only = true;
        let talk = Talk::start(place);
        wait(&talk, Phase::Failed);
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
