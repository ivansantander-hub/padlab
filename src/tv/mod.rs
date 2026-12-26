//! Controlling a TV on the same network: its volume, its apps, YouTube, and showing on it what is
//! in this computer. Off until it is turned on in its tab, and then it only talks to the TV when
//! something asks for it: nothing looks for it or follows it meanwhile.
//!
//! What TVs do not let through the network without tampering with them (turning on or off, the
//! arrows of the remote, the HDMI input and mute) is not offered.

mod airplay;
mod apps;
mod files;
mod net;
pub mod remote;
pub mod screens;
mod upnp;
pub mod youtube;

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

pub use files::Entry;
use upnp::Player;
pub use youtube::{Key, Video};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// macOS does not let PadLab see the local network.
    Blocked,
    /// The TV does not answer.
    Silent,
    /// It answered that it will not.
    Refused,
    /// No way to YouTube.
    Offline,
    Code,
    Unpaired,
    YouTubeClosed,
    Nothing,
    File,
    /// It took the file and did not play it.
    Unplayed,
    /// This computer's screen did not get there.
    Unmirrored,
    /// The screens did not change.
    Unshared,
}

impl From<io::Error> for Error {
    fn from(_: io::Error) -> Self {
        Self::Silent
    }
}

impl Error {
    pub fn text(self) -> &'static str {
        match self {
            Self::Blocked => t!("tv.error_blocked"),
            Self::Silent => t!("tv.error_silent"),
            Self::Refused => t!("tv.error_refused"),
            Self::Offline => t!("tv.error_offline"),
            Self::Code => t!("tv.error_code"),
            Self::Unpaired => t!("tv.error_unpaired"),
            Self::YouTubeClosed => t!("tv.error_youtube_closed"),
            Self::Nothing => t!("tv.error_nothing"),
            Self::File => t!("tv.error_file"),
            Self::Unplayed => t!("tv.error_unplayed"),
            Self::Unmirrored => t!("tv.error_unmirrored"),
            Self::Unshared => t!("tv.error_unshared"),
        }
    }
}

/// A TV, and where it takes orders. Its address may change from one day to the next: what stays
/// is its ids.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tv {
    pub name: String,
    pub model: String,
    ids: Vec<String>,
    /// Where it describes itself.
    pages: Vec<String>,
    volume: Option<String>,
    play: Option<String>,
    apps: Option<String>,
}

impl Tv {
    fn is(&self, ids: &[String]) -> bool {
        self.ids.iter().any(|id| ids.contains(id))
    }

    /// Whether it can be given something to play.
    pub fn plays(&self) -> bool {
        self.play.is_some()
    }
}

/// A TV's YouTube, by the TV's ids.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Pairing {
    tv: Vec<String>,
    screen: String,
}

/// What is remembered (`tv.json`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    tv: Option<Tv>,
    youtube: Vec<Pairing>,
    /// How the screen was last shared: the system forgets it.
    shared: Option<screens::Shared>,
}

impl Saved {
    fn file() -> Option<PathBuf> {
        crate::controller::settings_dir().map(|d| d.join("tv.json"))
    }

    fn load() -> Saved {
        let text = Self::file().and_then(|f| std::fs::read_to_string(f).ok());
        text.and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// Only for this user: with a screen's id anyone can play videos on it.
    fn save(&self) {
        let Some(file) = Self::file() else { return };
        if let Some(folder) = file.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let Ok(text) = serde_json::to_string_pretty(self) else {
            return;
        };
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        if let Ok(mut file) = options.open(file) {
            let _ = io::Write::write_all(&mut file, text.as_bytes());
        }
    }

    fn screen(&self, tv: &Tv) -> Option<&str> {
        let of = self.youtube.iter().find(|p| tv.is(&p.tv));
        of.map(|p| p.screen.as_str())
    }

    fn pair(&mut self, tv: &Tv, screen: String) {
        self.youtube.retain(|p| !tv.is(&p.tv));
        self.youtube.push(Pairing {
            tv: tv.ids.clone(),
            screen,
        });
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    id: &'static str,
    pub name: &'static str,
    pub open: bool,
}

/// What this computer is showing on the TV.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    pub name: String,
    pub picture: bool,
    pub paused: bool,
    /// Not on the TV yet.
    pub starting: bool,
    pub at: Duration,
    /// Zero when it is not known.
    pub length: Duration,
}

/// A folder of this computer, open to choose from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    /// `None` for the places to start from.
    pub path: Option<PathBuf>,
    /// `None` until it is read.
    pub entries: Option<Vec<Entry>>,
}

/// What PadLab is waiting for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    Looking,
    Asking,
    Searching,
    Pairing,
    Moving,
}

/// What is known of the TV, to draw it and to choose.
#[derive(Clone, Debug, Default)]
pub struct State {
    pub on: bool,
    pub tv: Option<Tv>,
    /// The others that answered.
    pub others: Vec<Tv>,
    pub volume: Option<u8>,
    pub apps: Vec<App>,
    pub paired: bool,
    /// The last video put on YouTube, and whether it was paused from here.
    pub video: Option<Video>,
    pub paused: bool,
    pub found: Vec<Video>,
    pub sent: Option<Sent>,
    /// This computer's screen is on it, and how.
    pub shared: Option<screens::Shared>,
    pub folder: Option<Folder>,
    pub doing: Option<Doing>,
    pub error: Option<Error>,
    /// What the windows did, or why they did not.
    pub arranged: Option<Result<String, String>>,
}

/// What can be asked.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// See how the TV is; look for it when it is not where it was, or if `anew`.
    Look {
        anew: bool,
    },
    /// Use the next one that answered.
    Other,
    Volume(i8),
    /// Open it, or close it if it is open.
    App(usize),
    Search(String),
    Play(Video),
    Press(Key),
    Pair(String),
    List(Option<PathBuf>),
    Send(PathBuf),
    /// Pause what was sent, or go on.
    Hold,
    /// Seconds ahead, or back.
    Skip(i64),
    Stop,
    /// This computer's own screen, with the system's AirPlay: on it, or off.
    Mirror,
    /// The next way to share it, or the one before.
    Share {
        ahead: bool,
    },
    /// Move windows between the screens, as this phrase says.
    Arrange(String),
}

/// What stays alive while the TV plays a file from here.
struct Showing {
    _server: files::Server,
    awake: Option<std::process::Child>,
}

impl Drop for Showing {
    fn drop(&mut self) {
        if let Some(awake) = &mut self.awake {
            let _ = awake.kill();
            let _ = awake.wait();
        }
    }
}

/// How long after the last press the screens change.
const CHOOSING: Duration = Duration::from_millis(800);

static STATE: Mutex<Option<State>> = Mutex::new(None);
static SHOWING: Mutex<Option<Showing>> = Mutex::new(None);
/// One order after another: the TV forgets the ones that come together.
static TURN: Mutex<()> = Mutex::new(());
/// Volume steps not asked for yet, and whether someone is on it.
static STEPS: Mutex<(i32, bool)> = Mutex::new((0, false));
/// Nothing is real (`--demo`, previews).
static SAMPLE: AtomicBool = AtomicBool::new(false);

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

fn change<T>(with: impl FnOnce(&mut State) -> T) -> T {
    let result = with(lock(&STATE).get_or_insert_default());
    crate::pace::wake();
    result
}

pub fn state() -> State {
    lock(&STATE).clone().unwrap_or_default()
}

pub fn is_on() -> bool {
    lock(&STATE).as_ref().is_some_and(|s| s.on)
}

/// Turns the module on or off. Off, it lets go of the TV.
pub fn set_on(on: bool) {
    if on == is_on() || SAMPLE.load(Ordering::Relaxed) {
        return;
    }
    if on {
        let saved = Saved::load();
        change(|s| {
            s.on = true;
            s.paired = saved.tv.as_ref().is_some_and(|t| saved.screen(t).is_some());
            s.tv = saved.tv;
        });
    } else {
        let play = state().tv.and_then(|tv| tv.play);
        change(|s| *s = State::default());
        if let (Some(_), Some(play)) = (lock(&SHOWING).take(), play) {
            thread::spawn(move || upnp::stop(&play));
        }
    }
}

/// Does it in another thread; [`state`] tells how it went.
pub fn run(command: Command) {
    if SAMPLE.load(Ordering::Relaxed) || !is_on() {
        return;
    }
    if let Command::Volume(step) = command {
        turn_volume(step);
        return;
    }
    if let Command::Share { ahead } = command {
        share(ahead);
        return;
    }
    thread::spawn(move || {
        // Reading a folder does not wait for the TV.
        if let Command::List(path) = command {
            list(path);
            return;
        }
        let _turn = lock(&TURN);
        let doing = match &command {
            Command::Look { .. } | Command::Other => Doing::Looking,
            Command::Search(_) => Doing::Searching,
            Command::Pair(_) => Doing::Pairing,
            Command::Arrange(_) => Doing::Moving,
            _ => Doing::Asking,
        };
        change(|s| (s.doing, s.error, s.arranged) = (Some(doing), None, None));
        let result = obey(command);
        change(|s| (s.doing, s.error) = (None, result.err()));
    });
}

fn obey(command: Command) -> Result<(), Error> {
    match command {
        Command::Look { anew } => look(anew),
        Command::Other => {
            let next = change(|s| {
                let next = (!s.others.is_empty()).then(|| s.others.remove(0))?;
                s.others.extend(s.tv.replace(next.clone()));
                Some(next)
            });
            next.map_or(Ok(()), use_tv)
        }
        Command::App(at) => app(at),
        Command::Search(words) => {
            let found = youtube::search(&words);
            change(|s| s.found = found.clone().unwrap_or_default());
            found.map(drop)
        }
        Command::Play(video) => {
            youtube::play(&screen()?, &video)?;
            change(|s| (s.video, s.paused) = (Some(video), false));
            Ok(())
        }
        Command::Press(key) => {
            youtube::press(&screen()?, key)?;
            change(|s| {
                s.paused = key == Key::Pause;
                if matches!(key, Key::Next | Key::Previous) {
                    // It is another one now, and the TV does not say which.
                    s.video = None;
                }
            });
            Ok(())
        }
        Command::Pair(code) => {
            let tv = state().tv.ok_or(Error::Silent)?;
            let screen = youtube::pair(&code)?;
            let mut saved = Saved::load();
            saved.pair(&tv, screen);
            saved.save();
            change(|s| s.paired = true);
            Ok(())
        }
        Command::Send(path) => send(&path),
        Command::Hold => {
            let play = player()?;
            let paused = state().sent.is_some_and(|s| s.paused);
            if paused {
                upnp::play(&play)?;
            } else {
                upnp::pause(&play)?;
            }
            sent(|s| s.paused = !paused);
            Ok(())
        }
        Command::Skip(seconds) => {
            let play = player()?;
            let (at, length) = upnp::position(&play)?;
            let mut to = at.as_secs().saturating_add_signed(seconds);
            if !length.is_zero() {
                to = to.min(length.as_secs().saturating_sub(2));
            }
            let to = Duration::from_secs(to);
            upnp::seek(&play, to)?;
            sent(|s| s.at = to);
            Ok(())
        }
        Command::Stop => {
            let stopped = player().and_then(|play| upnp::stop(&play));
            lock(&SHOWING).take();
            change(|s| s.sent = None);
            stopped
        }
        Command::Mirror => mirror(),
        Command::Arrange(words) => {
            let done = crate::arrange::run(&words);
            change(|s| {
                // It may have stopped being a mirror.
                s.shared = s.shared.and_then(|_| screens::now());
                s.arranged = Some(done);
            });
            Ok(())
        }
        Command::Volume(_) | Command::List(_) | Command::Share { .. } => Ok(()),
    }
}

fn player() -> Result<String, Error> {
    state().tv.and_then(|tv| tv.play).ok_or(Error::Silent)
}

fn screen() -> Result<String, Error> {
    let tv = state().tv.ok_or(Error::Silent)?;
    let saved = Saved::load();
    saved.screen(&tv).map(str::to_string).ok_or(Error::Unpaired)
}

fn sent(with: impl FnOnce(&mut Sent)) {
    change(|s| s.sent.as_mut().map(with));
}

/// The TV used last where it was, or else the ones that answer.
fn look(anew: bool) -> Result<(), Error> {
    let known = state().tv;
    if let Some(known) = known.as_ref().filter(|_| !anew) {
        let pages: Vec<_> = known
            .pages
            .iter()
            .filter_map(|p| net::Url::parse(p))
            .collect();
        // Another one may have its address now.
        if let Some(tv) = tvs(&pages).into_iter().find(|t| t.is(&known.ids)) {
            return use_tv(tv);
        }
    }
    let mut found = find()?;
    let at = known.and_then(|k| found.iter().position(|t| t.is(&k.ids)));
    if found.is_empty() {
        return Err(Error::Silent);
    }
    let tv = found.remove(at.unwrap_or_default());
    change(|s| s.others = found);
    use_tv(tv)
}

/// The TVs of this network. One that dozes misses the first call.
fn find() -> Result<Vec<Tv>, Error> {
    for _ in 0..3 {
        let found = tvs(&net::search(&[upnp::RENDERER, apps::DIAL])?);
        if !found.is_empty() {
            return Ok(found);
        }
    }
    Ok(Vec::new())
}

/// The TVs that describe themselves in these pages: each one has one for playing and another one
/// for its apps.
fn tvs(pages: &[net::Url]) -> Vec<Tv> {
    let mut list: Vec<(std::net::Ipv4Addr, Tv, bool)> = Vec::new();
    for page in pages {
        let Ok(answer) = net::http(page, "GET", &[], "") else {
            continue;
        };
        let about = upnp::describe(&answer.body, page);
        let apps = apps::base(&answer.head, page);
        let ip = *page.at.ip();
        let at = list.iter().position(|(a, ..)| *a == ip).unwrap_or_else(|| {
            list.push((ip, Tv::default(), false));
            list.len() - 1
        });
        let (_, tv, is_tv) = &mut list[at];
        // The page with its apps knows its model; the other one says «Renderer».
        if apps.is_some() || tv.model.is_empty() {
            tv.model = format!("{} {}", about.maker, about.model).trim().into();
        }
        // Speakers play too. What has apps, or says it, is a TV.
        *is_tv |= apps.is_some() || about.maker.contains("TV") || about.model.contains("TV");
        if !about.name.is_empty() {
            tv.name = about.name;
        }
        tv.ids.extend((!about.id.is_empty()).then_some(about.id));
        tv.pages.push(page.to_string());
        tv.volume = tv.volume.take().or(about.volume);
        tv.play = tv.play.take().or(about.play);
        tv.apps = tv.apps.take().or(apps);
    }
    let mut tvs: Vec<Tv> = list
        .into_iter()
        .filter(|(_, tv, is_tv)| *is_tv && !tv.ids.is_empty())
        .map(|(_, tv, _)| tv)
        .collect();
    tvs.sort_by(|a, b| a.name.cmp(&b.name));
    tvs
}

/// Makes it the one that is controlled, and reads how it is.
fn use_tv(mut tv: Tv) -> Result<(), Error> {
    if tv.apps.is_none() {
        let page = tv.pages.first().and_then(|p| net::Url::parse(p));
        tv.apps = page.and_then(|p| apps::usual_base(&p));
    }
    let mut saved = Saved::load();
    // One of its two pages may not have answered this time: what was known of it is kept.
    if let Some(before) = saved.tv.as_ref().filter(|b| b.is(&tv.ids)) {
        let more = before.ids.iter().filter(|id| !tv.ids.contains(id));
        let more: Vec<_> = more.cloned().collect();
        tv.ids.extend(more);
    }
    if saved.tv.as_ref() != Some(&tv) {
        saved.tv = Some(tv.clone());
        saved.save();
    }
    let paired = saved.screen(&tv).is_some();
    let volume = tv.volume.as_deref().map(upnp::volume).transpose();
    let base = tv.apps.clone();
    change(|s| {
        s.volume = volume.unwrap_or_default();
        s.paired = paired;
        s.tv = Some(tv);
    });
    let open = |(id, name)| {
        let open = apps::is_open(base.as_deref()?, id).ok()?;
        Some(App { id, name, open })
    };
    let list: Vec<App> = apps::APPS.into_iter().filter_map(open).collect();
    let name = state().tv.map(|tv| tv.name).unwrap_or_default();
    let shared = airplay::on(&name).then(screens::now).flatten();
    change(|s| (s.apps, s.shared) = (list, shared));
    volume.map(drop)
}

fn app(at: usize) -> Result<(), Error> {
    let state = state();
    let base = state.tv.and_then(|tv| tv.apps).ok_or(Error::Silent)?;
    let app = state.apps.get(at).ok_or(Error::Silent)?;
    // It may have been closed with the TV's own remote.
    let open = !apps::is_open(&base, app.id)?;
    if open {
        apps::open(&base, app.id)?;
    } else {
        apps::close(&base, app.id)?;
    }
    change(|s| {
        for (i, app) in s.apps.iter_mut().enumerate() {
            // One at a time.
            app.open = open && i == at;
        }
    });
    Ok(())
}

/// Shows the new volume at once, and one thread takes the TV there.
fn turn_volume(step: i8) {
    let Some(url) = state().tv.and_then(|tv| tv.volume) else {
        return;
    };
    change(|s| s.volume = s.volume.map(|v| moved(v, i32::from(step))));
    let mut steps = lock(&STEPS);
    steps.0 += i32::from(step);
    if std::mem::replace(&mut steps.1, true) {
        return;
    }
    drop(steps);
    thread::spawn(move || {
        let take = || std::mem::take(&mut lock(&STEPS).0);
        let result = follow_volume(&url, take, |v| change(|s| s.volume = Some(v)));
        let mut steps = lock(&STEPS);
        *steps = (0, false);
        drop(steps);
        change(|s| s.error = result.err());
    });
}

fn moved(volume: u8, steps: i32) -> u8 {
    u8::try_from((i32::from(volume) + steps).clamp(0, 100)).unwrap_or(volume)
}

/// How long the TV may take to do as it was told.
const PATIENCE: Duration = Duration::from_secs(4);
const PAUSE: Duration = Duration::from_millis(300);

/// Takes the volume where the steps say. The TV answers before it changes it, and does not listen
/// to an order that comes right after another: so it is asked until it is there.
fn follow_volume(url: &str, steps: impl Fn() -> i32, show: impl Fn(u8)) -> Result<(), Error> {
    // From where it really is: the TV's own remote moves it too.
    let mut real = upnp::volume(url)?;
    let mut wanted = real;
    let mut end = Instant::now() + PATIENCE;
    loop {
        let more = steps();
        if more != 0 {
            wanted = moved(wanted, more);
            end = Instant::now() + PATIENCE;
        }
        if wanted == real || Instant::now() > end {
            show(real);
            return Ok(());
        }
        show(wanted);
        upnp::set_volume(url, wanted)?;
        thread::sleep(PAUSE);
        real = upnp::volume(url)?;
    }
}

fn list(path: Option<PathBuf>) {
    let folder = |entries| {
        Some(Folder {
            path: path.clone(),
            entries,
        })
    };
    change(|s| s.folder = folder(None));
    let entries = match &path {
        Some(path) => files::list(path),
        None => Ok(files::places()),
    };
    change(|s| {
        // Another one may have been opened meanwhile.
        if s.folder.as_ref().is_some_and(|f| f.path == path) {
            s.error = entries.is_err().then_some(Error::File);
            s.folder = folder(Some(entries.unwrap_or_default()));
        }
    });
}

/// Shows a file of this computer on the TV, and follows it until it ends.
fn send(path: &std::path::Path) -> Result<(), Error> {
    let play = player()?;
    let at = net::Url::parse(&play).ok_or(Error::Silent)?;
    let mime = files::mime(path).ok_or(Error::File)?;
    let me = net::address_towards(*at.at.ip()).ok_or(Error::Silent)?;
    let file = files::readable(path).map_err(|_| Error::File)?;
    let server = files::serve(&file, mime, me, *at.at.ip()).map_err(|_| Error::File)?;
    let name = path.file_stem().unwrap_or_default();
    let name = name.to_string_lossy().into_owned();
    // What was there before makes way.
    let _ = upnp::stop(&play);
    let started = upnp::load(&play, &server.url, mime, &name).and_then(|()| upnp::play(&play));
    if let Err(error) = started {
        lock(&SHOWING).take();
        change(|s| s.sent = None);
        return Err(error);
    }
    let url = server.url.clone();
    *lock(&SHOWING) = Some(Showing {
        _server: server,
        awake: awake(),
    });
    change(|s| {
        s.sent = Some(Sent {
            name,
            picture: mime.starts_with("image/"),
            paused: false,
            starting: true,
            at: Duration::ZERO,
            length: Duration::ZERO,
        });
    });
    thread::spawn(move || follow(&play, &url));
    Ok(())
}

/// Keeps the Mac from sleeping halfway through.
fn awake() -> Option<std::process::Child> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let me = std::process::id().to_string();
    let mut awake = std::process::Command::new("caffeinate");
    awake.args(["-i", "-w", &me]).spawn().ok()
}

/// How often it is asked how it goes, and how long it has to begin.
const EACH: Duration = Duration::from_secs(2);
const BEGIN: Duration = Duration::from_secs(25);

/// Tells how what was sent is going, and stops offering it when it ends.
fn follow(play: &str, url: &str) {
    let since = Instant::now();
    let mut began = false;
    let mut silent = 0;
    loop {
        thread::sleep(EACH);
        let ours = |s: &Option<Showing>| s.as_ref().is_some_and(|s| s._server.url == url);
        if !ours(&lock(&SHOWING)) {
            return;
        }
        let Ok(player) = upnp::player(play) else {
            silent += 1;
            // Turned off, or out of the network.
            if silent < 15 {
                continue;
            }
            return over(url, Some(Error::Silent));
        };
        silent = 0;
        match player {
            Player::Stopped if began => return over(url, None),
            Player::Stopped if since.elapsed() > BEGIN => {
                return over(url, Some(Error::Unplayed));
            }
            Player::Stopped | Player::Moving => {}
            Player::Playing | Player::Paused => {
                began = true;
                let place = upnp::position(play);
                sent(|s| {
                    (s.starting, s.paused) = (false, player == Player::Paused);
                    if let Ok((at, length)) = place {
                        (s.at, s.length) = (at, length);
                    }
                });
            }
        }
    }
}

fn over(url: &str, error: Option<Error>) {
    let mut showing = lock(&SHOWING);
    if showing.as_ref().is_some_and(|s| s._server.url == url) {
        *showing = None;
        drop(showing);
        change(|s| (s.sent, s.error) = (None, error));
    }
}

/// This computer's screen on the TV, or off it.
fn mirror() -> Result<(), Error> {
    let name = state().tv.ok_or(Error::Silent)?.name;
    let on = airplay::turn(&name)?;
    if let Some(how) = Saved::load().shared.filter(|_| on) {
        // The system still arranges the screens for a while after joining them.
        let mut stays = 0;
        for _ in 0..10 {
            thread::sleep(Duration::from_millis(500));
            if screens::now() == Some(how) {
                stays += 1;
            } else {
                stays = 0;
                screens::share(how);
            }
            if stays == 3 {
                break;
            }
        }
    }
    let shared = on.then(screens::now).flatten();
    change(|s| s.shared = shared);
    Ok(())
}

/// Chooses another way to share the screen. Each change takes the screens a moment, so they only
/// change once you stop at one.
fn share(ahead: bool) {
    static LAST: AtomicU32 = AtomicU32::new(0);
    let how = change(|s| {
        s.shared = s.shared.map(|how| how.turned(ahead));
        s.shared
    });
    let Some(how) = how else { return };
    let mine = LAST.fetch_add(1, Ordering::Relaxed) + 1;
    thread::spawn(move || {
        thread::sleep(CHOOSING);
        let _turn = lock(&TURN);
        if LAST.load(Ordering::Relaxed) != mine {
            return;
        }
        let done = screens::share(how);
        if done {
            let mut saved = Saved::load();
            saved.shared = Some(how);
            saved.save();
        }
        change(|s| {
            if LAST.load(Ordering::Relaxed) == mine {
                s.shared = screens::now();
            }
            s.error = (!done).then_some(Error::Unshared);
        });
    });
}

/// Shows a TV that is not there, for `--demo`, the previews and the tests.
pub fn sample() {
    SAMPLE.store(true, Ordering::Relaxed);
    change(|s| *s = sample_state());
}

fn sample_state() -> State {
    let video = |title: &str, channel: &str, length: &str| Video {
        id: String::new(),
        title: title.into(),
        channel: channel.into(),
        length: length.into(),
    };
    State {
        on: true,
        tv: Some(Tv {
            name: t!("tv.sample_name").into(),
            model: "Smart TV".into(),
            ids: vec!["sample".into()],
            volume: Some(String::new()),
            play: Some(String::new()),
            apps: Some(String::new()),
            ..Tv::default()
        }),
        volume: Some(24),
        apps: apps::APPS
            .into_iter()
            .map(|(id, name)| App {
                id,
                name,
                open: id == "Netflix",
            })
            .collect(),
        paired: true,
        shared: Some(screens::Shared::default()),
        video: Some(video(t!("tv.sample_video"), "Lofi", "3:12:40")),
        found: vec![
            video(t!("tv.sample_video"), "Lofi", "3:12:40"),
            video(t!("tv.sample_video_2"), "Ocean", "58:03"),
            video(t!("tv.sample_video_3"), "Piano", "4:15"),
        ],
        sent: Some(Sent {
            name: t!("tv.sample_file").into(),
            picture: false,
            paused: false,
            starting: false,
            at: Duration::from_secs(754),
            length: Duration::from_secs(2705),
        }),
        folder: Some(Folder {
            path: Some(crate::folders::home().join("Movies")),
            entries: Some(vec![
                Entry {
                    path: "trip".into(),
                    name: t!("tv.sample_folder").into(),
                    folder: true,
                },
                Entry {
                    path: "a.mp4".into(),
                    name: format!("{}.mp4", t!("tv.sample_file")),
                    folder: false,
                },
            ]),
        }),
        ..State::default()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::sync::Arc;

    use super::net::fake;
    use super::*;

    #[test]
    fn the_volume_gets_there_although_the_tv_ignores_an_order() {
        let real = Arc::new(Mutex::new((20_u8, 0)));
        let (url, asked) = fake::tv({
            let real = Arc::clone(&real);
            move |request| {
                let mut real = real.lock().unwrap();
                if let Some(volume) = upnp::tag(request, "DesiredVolume") {
                    real.1 += 1;
                    // The first one is lost.
                    if real.1 > 1 {
                        real.0 = volume.parse().unwrap();
                    }
                }
                fake::ok(&format!("<CurrentVolume>{}</CurrentVolume>", real.0))
            }
        });
        let steps = Cell::new(6);
        let shown = RefCell::new(Vec::new());
        follow_volume(
            &url.to_string(),
            || steps.take(),
            |v| shown.borrow_mut().push(v),
        )
        .unwrap();
        assert_eq!(real.lock().unwrap().0, 26);
        assert_eq!(shown.borrow().last(), Some(&26));
        assert!(asked.lock().unwrap().len() >= 5);
    }

    #[test]
    #[ignore = "looks for the TVs of this network, and only reads them"]
    fn finds_a_real_tv() {
        let found = find().unwrap();
        assert!(!found.is_empty());
        for tv in found {
            let volume = tv.volume.as_deref().map(upnp::volume);
            let player = tv.play.as_deref().map(upnp::player);
            let open = |(id, _)| tv.apps.as_deref().map(|base| apps::is_open(base, id));
            println!(
                "{} · {} · volume {volume:?} · {player:?}",
                tv.name, tv.model
            );
            println!("{:?}", apps::APPS.map(open));
        }
    }

    #[test]
    #[ignore = "searches the real YouTube"]
    fn finds_real_videos() {
        let found = youtube::search("lofi").unwrap();
        println!("{} · {:?}", found.len(), found[0]);
        assert!(
            found
                .iter()
                .all(|v| !v.id.is_empty() && !v.title.is_empty())
        );
    }

    #[test]
    fn the_volume_stays_between_0_and_100() {
        assert_eq!([moved(9, 2), moved(1, -2), moved(99, 2)], [11, 0, 100]);
    }

    #[test]
    fn a_tv_is_one_although_it_describes_itself_twice() {
        let (url, _) = fake::tv(|request| {
            let base = request.lines().find_map(|l| l.strip_prefix("Host: "));
            let base = base.unwrap_or_default();
            if request.starts_with("GET /play") {
                fake::ok(
                    "<friendlyName>Den</friendlyName><manufacturer>SmartTV</manufacturer>\
                     <modelName>Renderer</modelName><UDN>uuid:play</UDN><service><serviceType>\
                     urn:schemas-upnp-org:service:RenderingControl:1</serviceType>\
                     <controlURL>/sound</controlURL></service>",
                )
            } else {
                let body = "<friendlyName>Den</friendlyName><manufacturer>Maker</manufacturer>\
                            <modelName>X1</modelName><UDN>uuid:apps</UDN>";
                format!(
                    "HTTP/1.1 200 OK\r\nApplication-URL: http://{base}/apps/\r\n\
                     Content-Length: {}\r\n\r\n{body}",
                    body.len()
                )
            }
        });
        let pages = ["/play.xml", "/dd.xml"].map(|p| url.join(p).unwrap());
        let found = tvs(&pages);
        assert_eq!(found.len(), 1);
        let tv = &found[0];
        assert_eq!((tv.name.as_str(), tv.model.as_str()), ("Den", "Maker X1"));
        assert_eq!(tv.ids, ["uuid:play", "uuid:apps"]);
        assert!(tv.volume.is_some() && tv.apps.is_some() && !tv.plays());
    }

    #[test]
    fn a_speaker_is_not_a_tv() {
        let (url, _) = fake::tv(|_| {
            fake::ok(
                "<friendlyName>Kitchen</friendlyName><manufacturer>Sound</manufacturer><modelName>One</modelName><UDN>uuid:s</UDN>",
            )
        });
        assert_eq!(tvs(&[url]), []);
    }

    #[test]
    fn its_youtube_follows_it_to_another_address() {
        let tv = |ids: &[&str], page: &str| Tv {
            ids: ids.iter().map(ToString::to_string).collect(),
            pages: vec![page.into()],
            ..Tv::default()
        };
        let mut saved = Saved::default();
        saved.pair(&tv(&["a", "b"], "http://192.0.2.7/"), "one".into());
        saved.pair(&tv(&["c"], "http://192.0.2.8/"), "two".into());
        let text = serde_json::to_string(&saved).unwrap();
        let mut saved: Saved = serde_json::from_str(&text).unwrap();
        assert_eq!(saved.screen(&tv(&["b"], "http://192.0.2.30/")), Some("one"));
        saved.pair(&tv(&["b"], ""), "three".into());
        assert_eq!(saved.screen(&tv(&["b"], "")), Some("three"));
        assert_eq!(saved.youtube.len(), 2);
    }
}
