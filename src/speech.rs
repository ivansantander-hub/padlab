//! The assistant's voice: what an order answers, said out loud with the voices of the Mac.
//!
//! `say` does it, on this computer and without the network. It gets the text through its input, so
//! it is not in the list of processes.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use crate::i18n::Lang;

/// When it answers out loud.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum When {
    /// What you send holding the button.
    #[default]
    Held,
    /// All that you say.
    Spoken,
    Never,
}

impl When {
    pub const ALL: [Self; 3] = [Self::Held, Self::Spoken, Self::Never];

    pub fn id(self) -> &'static str {
        match self {
            Self::Held => "held",
            // «spoken» was what the first version saved without anybody choosing it.
            Self::Spoken => "all",
            Self::Never => "never",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|w| w.id() == id)
    }
}

/// Words a minute: slow, normal and fast.
pub const SPEEDS: [u32; 3] = [150, 185, 225];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub when: When,
    /// As `say` calls it; empty is the best one there is. What is in another language than hers
    /// is said by the best one for it.
    pub voice: String,
    pub speed: u32,
}

impl Default for Choice {
    fn default() -> Self {
        Self {
            when: When::default(),
            voice: String::new(),
            speed: SPEEDS[1],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Voice {
    pub name: String,
    /// As «es_MX».
    pub place: String,
}

static CHOICE: Mutex<Option<Choice>> = Mutex::new(None);
/// Goes up with each thing said, and to stop: whoever has an old one is quiet.
static TURN: AtomicU64 = AtomicU64::new(0);
static TALKING: AtomicBool = AtomicBool::new(false);

/// What is in the settings.
pub fn prefer(choice: &Choice) {
    let mut kept = CHOICE.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.as_ref() != Some(choice) {
        *kept = Some(choice.clone());
    }
}

fn choice() -> Choice {
    let kept = CHOICE.lock().unwrap_or_else(PoisonError::into_inner);
    kept.clone().unwrap_or_default()
}

/// Whether the answer to something is said: sent holding the button, and said or written.
pub fn wants(held: bool, by_voice: bool) -> bool {
    cfg!(target_os = "macos")
        && match choice().when {
            When::Held => held,
            When::Spoken => held || by_voice,
            When::Never => false,
        }
}

/// Whether holding the button that sends makes a difference.
pub fn by_holding() -> bool {
    cfg!(target_os = "macos") && choice().when == When::Held
}

/// It changes when something else is said, or when it is silenced.
pub fn turn() -> u64 {
    TURN.load(Ordering::Relaxed)
}

pub fn talking() -> bool {
    TALKING.load(Ordering::Relaxed)
}

/// You are talking, and nobody interrupts.
static EAR: AtomicBool = AtomicBool::new(false);

pub fn ear(open: bool) {
    EAR.store(open, Ordering::Relaxed);
}

/// Waits until nobody talks. False when it took so long that it is no longer worth saying.
pub fn waits_its_turn() -> bool {
    const LONGEST: Duration = Duration::from_secs(90);
    let since = std::time::Instant::now();
    while talking() || EAR.load(Ordering::Relaxed) {
        if since.elapsed() > LONGEST {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

/// Says it, instead of what it was saying. What plays waits while it is long.
pub fn say(text: &str) {
    /// A short answer goes over the music.
    const LONG: usize = 90;
    let text = spoken(text);
    if text.is_empty() {
        crate::media::voice(false);
        return;
    }
    let long = text.chars().count() > LONG;
    speak(text, choice(), long);
}

/// How the chosen voice sounds.
pub fn try_out(choice: Choice) {
    let chosen = voices().iter().find(|v| v.name == choice.voice);
    let lang = chosen.map_or_else(
        || crate::dictation::spoken(""),
        |v| Lang::from_code(v.place.split('_').next().unwrap_or_default()),
    );
    let lang = lang.unwrap_or_else(crate::i18n::lang);
    let text = crate::i18n::text_in(lang, "speech.sample");
    speak(text.into(), choice, true);
}

/// Quiet. Whether it was talking.
pub fn hush() -> bool {
    TURN.fetch_add(1, Ordering::Relaxed);
    let was = TALKING.swap(false, Ordering::Relaxed);
    if was {
        crate::pace::wake();
    }
    was
}

/// How long it takes to say it, more or less.
pub fn length(text: &str) -> Duration {
    const LETTERS: u64 = 6;
    let letters = spoken(text).chars().count() as u64;
    let speed = u64::from(choice().speed.max(1));
    Duration::from_millis(letters * 60_000 / (LETTERS * speed)) + Duration::from_secs(2)
}

#[cfg(test)]
pub static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());

#[cfg(test)]
fn speak(text: String, _: Choice, _: bool) {
    SAID.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(text);
}

#[cfg(not(test))]
fn speak(text: String, choice: Choice, pause: bool) {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let turn = TURN.fetch_add(1, Ordering::Relaxed) + 1;
    TALKING.store(true, Ordering::Relaxed);
    crate::pace::wake();
    let lang = crate::i18n::of(&text).unwrap_or_else(crate::i18n::lang);
    std::thread::spawn(move || {
        let mine = || TURN.load(Ordering::Relaxed) == turn;
        if pause {
            crate::media::apply(true);
        }
        let voice = voice_for(voices(), &choice.voice, lang);
        let mut command = Command::new("/usr/bin/say");
        if let Some(voice) = voice {
            command.args(["-v", &voice]);
        }
        command.args(["-r", &choice.speed.to_string(), "-f", "-"]);
        command.stdin(Stdio::piped());
        command.stdout(Stdio::null()).stderr(Stdio::null());
        if mine()
            && let Ok(mut child) = command.spawn()
        {
            if let Some(mut input) = child.stdin.take() {
                let _ = input.write_all(text.as_bytes());
            }
            while matches!(child.try_wait(), Ok(None)) {
                if !mine() {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }
        // Whoever came after sees to the music.
        if mine() {
            TALKING.store(false, Ordering::Relaxed);
            crate::media::voice(false);
            crate::pace::wake();
        }
    });
}

/// The voices of this Mac. The first time it asks for them, which takes a moment.
pub fn voices() -> &'static [Voice] {
    static VOICES: OnceLock<Vec<Voice>> = OnceLock::new();
    VOICES.get_or_init(|| {
        let listed = std::process::Command::new("/usr/bin/say")
            .args(["-v", "?"])
            .output();
        listed.map_or_else(
            |_| Vec::new(),
            |out| read(&String::from_utf8_lossy(&out.stdout)),
        )
    })
}

/// The chosen one, if it is of that language.
#[cfg_attr(test, allow(dead_code))]
fn voice_for(voices: &[Voice], chosen: &str, lang: Lang) -> Option<String> {
    let own = |v: &&Voice| v.name == chosen && v.place.starts_with(lang.code());
    let own = voices.iter().find(own).map(|v| v.name.clone());
    own.or_else(|| best(voices, lang))
}

/// The ones of PadLab's languages, once they are known: it never waits.
pub fn known() -> Vec<Voice> {
    static ASKED: AtomicBool = AtomicBool::new(false);
    static READY: AtomicBool = AtomicBool::new(false);
    if !ASKED.swap(true, Ordering::Relaxed) {
        std::thread::spawn(|| {
            voices();
            READY.store(true, Ordering::Relaxed);
            crate::pace::wake();
        });
    }
    if !READY.load(Ordering::Relaxed) {
        return Vec::new();
    }
    let ours = |v: &Voice| Lang::ALL.iter().any(|l| v.place.starts_with(l.code()));
    let own = |v: &&Voice| ours(v) && !JOKES.contains(&v.name.as_str());
    voices().iter().filter(own).cloned().collect()
}

/// The ones that are not for listening to a sentence.
const JOKES: [&str; 14] = [
    "Albert",
    "Bad News",
    "Bahh",
    "Bells",
    "Boing",
    "Bubbles",
    "Cellos",
    "Good News",
    "Jester",
    "Organ",
    "Superstar",
    "Trinoids",
    "Whisper",
    "Zarvox",
];

/// «Paulina (Español (México)) es_MX    # ¡Hola! Me llamo Paulina.»
fn read(listed: &str) -> Vec<Voice> {
    let mut found: Vec<Voice> = Vec::new();
    for line in listed.lines() {
        let line = line.split(" #").next().unwrap_or_default().trim_end();
        let Some((name, place)) = line.rsplit_once(' ') else {
            continue;
        };
        let voice = Voice {
            name: name.trim().to_string(),
            place: place.to_string(),
        };
        if !voice.name.is_empty() && !found.contains(&voice) {
            found.push(voice);
        }
    }
    found
}

/// The downloaded ones sound better than those that came with the Mac.
fn best(voices: &[Voice], lang: Lang) -> Option<String> {
    let usual: &[&str] = match lang {
        Lang::Es => &["Paulina", "Mónica"],
        Lang::En => &["Samantha"],
    };
    let good = |v: &Voice| {
        let better = ["Premium", "Enhanced", "mejorada", "Mejorada", "premium"];
        let usual = usual.iter().position(|u| v.name.starts_with(u));
        (
            better.iter().any(|b| v.name.contains(b)),
            usual.map(|at| usize::MAX - at),
        )
    };
    let own = voices.iter().filter(|v| v.place.starts_with(lang.code()));
    let own = own.filter(|v| !JOKES.contains(&v.name.as_str()));
    // The first of the ones that are as good.
    own.rev().max_by_key(|v| good(v)).map(|v| v.name.clone())
}

/// What the bar says, as it is said: without marks nor addresses, and not more than what one
/// listens to.
fn spoken(text: &str) -> String {
    const MOST: usize = 480;
    let mut lines = Vec::new();
    for line in text.lines() {
        let line = line.trim().trim_start_matches('#').trim_start();
        let bullet = ["- ", "* ", "• ", "> "]
            .iter()
            .find_map(|b| line.strip_prefix(b));
        let line = bullet.unwrap_or(line);
        let mut said = String::new();
        for word in links(line).split_whitespace() {
            let word = match word.split_once("://") {
                Some((_, rest)) => rest.split('/').next().unwrap_or_default(),
                None => word,
            };
            if word == "·" || word == "|" || word == "—" {
                said.push(',');
                continue;
            }
            if !said.is_empty() {
                said.push(' ');
            }
            said.extend(word.chars().filter(|c| !"*`_«»[]{}<>|\\".contains(*c)));
        }
        if !said.is_empty() {
            if !said.ends_with(['.', ',', ':', ';', '?', '!', '…']) {
                said.push('.');
            }
            lines.push(said);
        }
    }
    let whole = lines.join(" ");
    if whole.chars().count() <= MOST {
        return whole;
    }
    let cut: String = whole.chars().take(MOST).collect();
    let end = cut.rfind(['.', '?', '!']).map_or(cut.len(), |at| at + 1);
    format!("{} {}", &cut[..end], t!("speech.rest"))
}

/// «[the page](https://…)» is «the page».
fn links(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find("](") {
        let Some(end) = rest[at..].find(')') else {
            break;
        };
        out.push_str(&rest[..at]);
        rest = &rest[at + end + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_said_has_no_marks() {
        for (text, said) in [
            (
                "Spotify abierto · Word minimizado",
                "Spotify abierto, Word minimizado.",
            ),
            ("**Listo**: `main` está al día", "Listo: main está al día."),
            ("- Uno\n- Dos\n\n¿Sigo?", "Uno. Dos. ¿Sigo?"),
            ("Mira [la guía](https://a.co/x?y=1).", "Mira la guía."),
            ("Está en https://example.com/a/b", "Está en example.com."),
            ("[[volm 0]] hola", "volm 0 hola."),
            ("-5 °C en la noche", "-5 °C en la noche."),
            ("  \n", ""),
        ] {
            assert_eq!(spoken(text), said, "{text}");
        }
    }

    #[test]
    fn a_long_answer_ends_in_a_whole_sentence() {
        let long = "Esta es una frase. ".repeat(60);
        let said = spoken(&long);
        assert!(said.chars().count() < 560);
        let end = format!("Esta es una frase. {}", t!("speech.rest"));
        assert!(said.ends_with(&end), "{said}");
    }

    #[test]
    fn the_voices_are_read_and_the_best_one_is_chosen() {
        let listed = "Bad News            en_US    # Hello! My name is Bad News.\n\
            Eddy (Español (México)) es_MX    # ¡Hola! Me llamo Eddy.\n\
            Paulina (Español (México)) es_MX    # ¡Hola! Me llamo Paulina.\n\
            Paulina (Español (México)) es_MX    # ¡Hola! Me llamo Paulina.\n\
            Samantha            en_US    # Hello! My name is Samantha.\n";
        let mut voices = read(listed);
        assert_eq!(voices.len(), 4);
        assert_eq!(voices[0].name, "Bad News");
        assert_eq!(voices[1].place, "es_MX");
        let one = |voices: &[Voice], lang| best(voices, lang).unwrap_or_default();
        assert_eq!(one(&voices, Lang::Es), "Paulina (Español (México))");
        assert_eq!(one(&voices, Lang::En), "Samantha");
        voices.extend(read("Jorge (Premium) es_ES    # Hola"));
        assert_eq!(one(&voices, Lang::Es), "Jorge (Premium)");
        assert_eq!(best(&[], Lang::Es), None);
        let same = voice_for(&voices, "Eddy (Español (México))", Lang::Es);
        assert_eq!(same.as_deref(), Some("Eddy (Español (México))"));
        let other = voice_for(&voices, "Samantha", Lang::Es);
        assert_eq!(
            other.as_deref(),
            Some("Jorge (Premium)"),
            "it speaks no Spanish"
        );
    }
}
