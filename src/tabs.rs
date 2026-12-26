//! Browser tabs by voice: which one a phrase is about, and which of the open ones it is. The titles
//! are compared here; they are not sent anywhere.

// It feeds the macOS backend; elsewhere it only builds.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use crate::arrange::{Item, Names, Who, has, one_apart, words};
use crate::switcher::Entry;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Which {
    /// What it is about: words of its title or its site.
    About(Vec<String>),
    /// The same, opened if it is not there.
    Open(Vec<String>),
    Next,
    Previous,
    /// Counted from 1.
    At(usize),
    Last,
    New,
    /// All but the one in front.
    Others,
    All,
    /// All but the ones about this.
    But(Vec<String>),
    /// The one closed last.
    Closed,
    Reload,
    Back,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub which: Which,
    /// The browser, when it is named.
    pub app: Option<usize>,
    /// «The YouTube tabs»: all that fit.
    pub many: bool,
    /// «A new YouTube tab»: even if there is one.
    pub new: bool,
}

impl Tab {
    pub const fn of(which: Which) -> Self {
        Self {
            which,
            app: None,
            many: false,
            new: false,
        }
    }
}

const TAB: &str = "pestana pestanas tab tabs";
const NEW: &str = "nueva nuevo new otra another";
const NOISE: &str = "pagina paginas sitio web navegador browser page site donde where tengo tienes \
    dice llama llamada numero number abierta open aparece sale otra sean son sea abiertas unicamente only nada mas";
const PLACES: &[&str] = &[
    "primera primer primero first uno 1",
    "segunda segundo second dos 2",
    "tercera tercer tercero third tres 3",
    "cuarta cuarto fourth cuatro 4",
    "quinta quinto fifth cinco 5",
    "sexta sexto sixth seis 6",
    "septima septimo seventh siete 7",
    "octava octavo eighth ocho 8",
    "novena noveno ninth nueve 9",
];

/// What people call a site, and what its tab says.
const CALLED: &[(&str, &str)] = &[
    ("correo", "gmail mail outlook inbox recibidos"),
    ("correos", "gmail mail outlook inbox recibidos"),
    ("email", "gmail mail outlook correo recibidos"),
    ("mail", "gmail outlook correo inbox recibidos"),
    ("calendario", "calendar"),
    ("calendar", "calendario"),
    ("documento", "docs document"),
    ("documentos", "docs documents drive"),
    ("hoja", "sheets excel spreadsheet"),
    ("presentacion", "slides powerpoint presentation"),
    ("reunion", "meet zoom teams meeting"),
    ("mapa", "maps"),
    ("mapas", "maps"),
    ("traductor", "translate deepl"),
    ("wasap", "whatsapp"),
    ("yutub", "youtube"),
    ("twitter", "x"),
    // What the buttons of a page say.
    ("play", "reproducir reproduccion"),
    ("reproducir", "play"),
    ("pausa", "pausar pause"),
    ("omitir", "skip saltar"),
    ("completa", "full fullscreen"),
    ("pantalla", "screen fullscreen"),
    ("gusta", "like"),
    ("buscador", "buscar search"),
];

/// The number that a word counts to: «third», «3».
pub fn place(word: &str) -> Option<usize> {
    let at = PLACES.iter().position(|names| has(names, word));
    at.map(|n| n + 1)
}

/// Whether the words say «tab».
pub fn said(words: &[String]) -> bool {
    words.iter().any(|w| has(TAB, w))
}

/// The tab that the words are about, if they say one.
pub fn understand(said: &[String], apps: &Names) -> Option<Tab> {
    let (mut about, mut app) = (Vec::new(), None);
    let (mut new, mut all, mut others) = (false, false, false);
    let many = said.iter().any(|w| has("pestanas tabs", w));
    for (item, at, count) in crate::arrange::spots(said, apps) {
        let words = &said[at..at + count];
        match item {
            Item::Who(Who::App { at, .. }) => {
                // «Notion» can be an app and what a tab is about.
                if app.is_some() {
                    about.extend_from_slice(words);
                }
                app = app.or(Some(at));
            }
            Item::Who(Who::Everything) => all = true,
            Item::Who(Who::Rest) => others = true,
            Item::Unknown(_) if has("otras others demas", &words[0]) => others = true,
            Item::Unknown(_) if has(NEW, &words[0]) => new = true,
            Item::Unknown(_) if !has(TAB, &words[0]) && !has(NOISE, &words[0]) => {
                about.extend_from_slice(words);
            }
            _ => {}
        }
    }
    let which = match about.as_slice() {
        [] if others => Which::Others,
        [] if all => Which::All,
        [] if new => Which::New,
        [] => return None,
        [one] if has("ultima last", one) => Which::Last,
        [one] => place(one).map_or_else(|| Which::About(about.clone()), Which::At),
        _ => Which::About(about),
    };
    Some(Tab {
        which,
        app,
        many: many || all,
        new,
    })
}

/// How well a text fits what is said, from 0 to 1.
pub fn fits(about: &[String], text: &str) -> f32 {
    let text = words(text);
    let joined = text.concat();
    // «Git hub».
    if about.len() > 1 && joined.contains(&about.concat()) {
        return 1.0;
    }
    let one = |word: &str| {
        let each = text.iter().map(|t| {
            let begins = |a: &str, b: &str| b.len() >= 4 && a.starts_with(b);
            if t == word {
                1.0
            } else if begins(t, word) || begins(word, t) {
                0.9
            } else if word.len() > 4 && t.len() > 4 && one_apart(t, word) {
                0.7
            } else {
                0.0
            }
        });
        let inside = if word.len() > 3 && joined.contains(word) {
            0.8
        } else {
            0.0
        };
        each.fold(inside, f32::max)
    };
    let sum: f32 = about
        .iter()
        .map(|word| {
            let called = CALLED.iter().find(|(name, _)| name == word);
            let others = called.map_or("", |(_, others)| others).split_whitespace();
            others.map(|w| one(w) * 0.95).fold(one(word), f32::max)
        })
        .sum();
    sum / about.len().max(1) as f32
}

fn tab_fits(about: &[String], tab: &Entry) -> f32 {
    fits(about, &format!("{} {}", tab.label, tab.detail))
}

/// All the tabs that it is about.
pub fn all<'a>(about: &[String], tabs: &'a [Entry]) -> Vec<&'a Entry> {
    let fit = |t: &&Entry| tab_fits(about, t) >= ENOUGH;
    tabs.iter().filter(fit).collect()
}

/// Sites that can be opened by their name.
const SITES: &[(&str, &str)] = &[
    ("youtube yutub", "https://www.youtube.com"),
    ("gmail correo correos email", "https://mail.google.com"),
    ("google", "https://www.google.com"),
    (
        "calendario calendar googlecalendar",
        "https://calendar.google.com",
    ),
    ("drive googledrive", "https://drive.google.com"),
    ("docs googledocs", "https://docs.google.com/document"),
    (
        "sheets googlesheets",
        "https://docs.google.com/spreadsheets",
    ),
    ("mapas maps googlemaps", "https://maps.google.com"),
    ("traductor translate", "https://translate.google.com"),
    ("github", "https://github.com"),
    ("netflix", "https://www.netflix.com"),
    ("prime primevideo", "https://www.primevideo.com"),
    ("disney disneyplus", "https://www.disneyplus.com"),
    ("whatsapp wasap whatsappweb", "https://web.whatsapp.com"),
    ("chatgpt", "https://chatgpt.com"),
    ("claude", "https://claude.ai"),
    ("linkedin", "https://www.linkedin.com"),
    ("twitter x", "https://x.com"),
    ("instagram", "https://www.instagram.com"),
    ("facebook", "https://www.facebook.com"),
    ("tiktok", "https://www.tiktok.com"),
    ("twitch", "https://www.twitch.tv"),
    ("reddit", "https://www.reddit.com"),
    ("wikipedia", "https://www.wikipedia.org"),
    ("spotify", "https://open.spotify.com"),
    ("figma", "https://www.figma.com"),
    ("notion", "https://www.notion.so"),
    ("amazon", "https://www.amazon.com"),
    ("mercadolibre", "https://www.mercadolibre.com"),
];

/// The addresses of the sites named, only if all the words name one.
pub fn sites(about: &[String]) -> Option<Vec<&'static str>> {
    let site = |name: &str| SITES.iter().find(|(names, _)| has(names, name));
    if let Some((_, url)) = site(&about.concat()) {
        return Some(vec![url]);
    }
    about.iter().map(|w| site(w).map(|(_, url)| *url)).collect()
}

/// Whether what to look for says where: «in Google», «on YouTube».
pub fn names_place(what: &[String]) -> bool {
    let places = "youtube google internet web";
    let pair = |w: &[String]| matches!(w, [on, place] if has("en on in", on) && has(places, place));
    what.len() > 2 && (pair(&what[..2]) || pair(&what[what.len() - 2..]))
}

/// The address that looks for something: in YouTube if it says so, or in Google.
pub fn search(what: &[String]) -> String {
    let (mut what, mut youtube) = (what, false);
    // «Search YouTube for…», «busca … en YouTube».
    let places = [
        ("youtube", true),
        ("google", false),
        ("internet", false),
        ("web", false),
    ];
    let cut = |w: &[String], n: usize| w.len() > n;
    for (name, video) in places {
        if let [on, place, ..] = what
            && has("en on in", on)
            && place == name
            && cut(what, 2)
        {
            (what, youtube) = (&what[2..], video);
        } else if let [.., on, place] = what
            && has("en on in", on)
            && place == name
            && cut(what, 2)
        {
            (what, youtube) = (&what[..what.len() - 2], video);
        }
    }
    let what = what.join("+");
    if youtube {
        format!("https://www.youtube.com/results?search_query={what}")
    } else {
        format!("https://www.google.com/search?q={what}")
    }
}

/// From here on, a tab is what a phrase is about.
const ENOUGH: f32 = 0.6;

/// The tab that fits best. Between equals the first one, but not the one already in front.
pub fn best<'a>(about: &[String], tabs: &'a [Entry]) -> Option<&'a Entry> {
    let mut best: Option<(&Entry, f32)> = None;
    for tab in tabs {
        let score = tab_fits(about, tab);
        let better = best.is_none_or(|(now, top)| {
            score > top + 0.01 || (now.current && (score - top).abs() <= 0.01)
        });
        if score >= ENOUGH && better {
            best = Some((tab, score));
        }
    }
    best.map(|(tab, _)| tab)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::switcher::{EntryKind, Target};

    fn tab(at: usize, label: &str, site: &str) -> Entry {
        Entry {
            label: label.into(),
            kind: EntryKind::Tab,
            detail: site.into(),
            minimized: false,
            current: at == 1,
            claude: None,
            target: Target::Tab {
                pid: 1,
                bundle: String::new(),
                window: 1,
                tab: at,
            },
        }
    }

    #[test]
    fn finds_the_tab_a_phrase_is_about() {
        let tabs = [
            tab(1, "Pull request #19 · padlab", "github.com"),
            tab(2, "Recibidos (3)", "mail.google.com"),
            tab(3, "Lofi mix - YouTube", "youtube.com"),
            tab(4, "Issues · padlab", "github.com"),
            tab(5, "Medellín - Wikipedia", "es.wikipedia.org"),
            tab(6, "Google Calendar - Semana", "calendar.google.com"),
        ];
        for (about, title) in [
            ("pull requests", Some("Pull request #19 · padlab")),
            ("git hub", Some("Issues · padlab")),
            ("correo", Some("Recibidos (3)")),
            ("you tube", Some("Lofi mix - YouTube")),
            ("música lofi", None),
            ("wikipedia de Medellin", Some("Medellín - Wikipedia")),
            ("calendario", Some("Google Calendar - Semana")),
            ("netflix", None),
        ] {
            let mut about = words(about);
            about.retain(|w| w != "de");
            let found = best(&about, &tabs).map(|t| t.label.as_str());
            assert_eq!(found, title, "{about:?}");
        }
        assert_eq!(all(&words("padlab"), &tabs).len(), 2);
    }

    #[test]
    fn opens_sites_and_searches() {
        let of = |text: &str| sites(&words(text)).map(|s| s.len());
        assert_eq!(of("you tube"), Some(1));
        assert_eq!(of("youtube gmail"), Some(2));
        assert_eq!(of("youtube firefox"), None);
        let vuelos = "https://www.google.com/search?q=vuelos+a+cartagena";
        assert_eq!(search(&words("vuelos a Cartagena")), vuelos);
        assert_eq!(search(&words("en Google vuelos a Cartagena")), vuelos);
        assert_eq!(
            search(&words("lofi en YouTube")),
            "https://www.youtube.com/results?search_query=lofi"
        );
    }
}
