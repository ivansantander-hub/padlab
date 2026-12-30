//! Orders for the Mac, said with X: windows, apps, screens, volume, music. Claude only writes down
//! what you say; what it asks for is understood here, in Spanish and in English. When a part is
//! not understood nothing is done.

// Most of this feeds the macOS backend; elsewhere it only builds.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::arrange::{Item, Names, Side, Who, Wish};
use crate::assistant::{Ends, How};
use crate::conversation::{self, How as Went};
use crate::i18n::Lang;
use crate::keymap::Act;
use crate::measure::{self, By, End, Voice};
use crate::media::Track;
use crate::switcher::Entry;
use crate::system::Wanted;
use crate::tabs::{Tab, Which};

/// What an order is for. Nothing named is the one in front.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Target {
    /// The apps, by their place in the list, and whether all their windows.
    pub apps: Vec<(usize, bool)>,
    pub everything: bool,
    /// «The rest»: all but these, or but the one in front.
    pub rest: bool,
    pub but: Vec<usize>,
    /// Only what is on this screen.
    pub on: Option<Side>,
}

impl Target {
    const fn many(&self) -> bool {
        self.everything || self.rest || self.apps.len() > 1
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Volume {
    /// Steps up, or down.
    By(i8),
    To(u8),
    Mute(bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    Place(Wish),
    Open(Vec<usize>),
    /// Brings it to the front.
    Show(usize),
    Minimize(Target),
    /// Out of the Dock.
    Restore(Target),
    CloseWindow(Target),
    CloseTab,
    /// Looks for something: with the page's own search field if it has one, or in the web.
    Seek(Vec<String>),
    Tab(Tab),
    CloseThatTab(Tab),
    /// Found already: where it is and its title.
    Go(crate::switcher::Target, String),
    CloseFound(Vec<Entry>),
    /// Opens addresses, in the browser named.
    Browse(Vec<String>, Option<usize>),
    /// All the windows of an app in one, with their tabs.
    Merge(Vec<usize>),
    Quit(Target),
    Hide(Target),
    Volume(Volume),
    /// The TV's own, by steps.
    TvVolume(i8),
    Track(Track),
    /// The player of a site or a tab: «pause YouTube».
    Player(Track, Vec<String>),
    /// Presses what a window calls so.
    Press(Vec<String>),
    /// Opens a title of a page by its place: «the second video».
    Title(usize),
    /// A key, such as «enter» or one that scrolls.
    Key(&'static str),
    Type {
        text: String,
        enter: bool,
    },
    /// Uses something of the window with the other button, or twice.
    Point(Vec<String>, How),
    Chord(&'static str, &'static [crate::keymap::Mod]),
    /// By its place in `system::DEEDS`.
    Do(usize),
    /// A pane of the settings.
    Settings(&'static str),
    File(Wanted),
    Shortcut(Vec<String>),
    /// The window in front, or the whole screen.
    Shoot {
        window: bool,
    },
    Lock,
}

impl Order {
    /// Closes several at once.
    const fn asks(&self) -> bool {
        match self {
            Self::Quit(who) => who.many(),
            Self::CloseFound(tabs) => tabs.len() > 1,
            Self::CloseWindow(who) => who.many() || matches!(who.apps.as_slice(), [(_, true)]),
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verb {
    Place,
    Open,
    Show,
    Minimize,
    Restore,
    Close,
    CloseTab,
    NextTab,
    /// These tabs, and closes the others.
    Keep,
    Reopen,
    Reload,
    Back,
    Search,
    Merge,
    /// Presses something by its name.
    Click,
    /// The video of the page, in full screen.
    WholeVideo,
    SkipAd,
    Point(How),
    Do(usize),
    /// A text in the page.
    Find,
    Key(&'static str),
    Hide,
    Up,
    Down,
    /// «Volume at 50».
    Level,
    Mute,
    Unmute,
    Track(Track),
    Shoot,
    Lock,
}

impl Verb {
    /// Whether apps are named after it.
    const fn takes_apps(self) -> bool {
        matches!(
            self,
            Self::Open | Self::Show | Self::Minimize | Self::Restore | Self::Close | Self::Hide
        )
    }
}

/// Of several words; the longer ones first.
const PHRASES: &[(&str, Verb)] = &[
    ("baja la pagina", Verb::Key("page_down")),
    ("baja en la pagina", Verb::Key("page_down")),
    ("baja la pantalla", Verb::Key("page_down")),
    ("baja un poco la pagina", Verb::Key("page_down")),
    ("desplazate hacia abajo", Verb::Key("page_down")),
    ("desplaza hacia abajo", Verb::Key("page_down")),
    ("mas abajo", Verb::Key("page_down")),
    ("scroll down", Verb::Key("page_down")),
    ("page down", Verb::Key("page_down")),
    ("sube la pagina", Verb::Key("page_up")),
    ("sube en la pagina", Verb::Key("page_up")),
    ("sube la pantalla", Verb::Key("page_up")),
    ("sube un poco la pagina", Verb::Key("page_up")),
    ("desplazate hacia arriba", Verb::Key("page_up")),
    ("desplaza hacia arriba", Verb::Key("page_up")),
    ("mas arriba", Verb::Key("page_up")),
    ("scroll up", Verb::Key("page_up")),
    ("page up", Verb::Key("page_up")),
    ("baja hasta el final", Verb::Key("end")),
    ("baja hasta abajo", Verb::Key("end")),
    ("baja del todo", Verb::Key("end")),
    ("baja al final", Verb::Key("end")),
    ("ve al final", Verb::Key("end")),
    ("ve hasta abajo", Verb::Key("end")),
    ("hasta abajo", Verb::Key("end")),
    ("scroll to the bottom", Verb::Key("end")),
    ("go to the bottom", Verb::Key("end")),
    ("sube hasta el principio", Verb::Key("home")),
    ("sube hasta arriba", Verb::Key("home")),
    ("sube del todo", Verb::Key("home")),
    ("sube al principio", Verb::Key("home")),
    ("ve al principio", Verb::Key("home")),
    ("ve al inicio", Verb::Key("home")),
    ("ve hasta arriba", Verb::Key("home")),
    ("hasta arriba", Verb::Key("home")),
    ("scroll to the top", Verb::Key("home")),
    ("go to the top", Verb::Key("home")),
    ("presiona enter", Verb::Key("return")),
    ("pulsa enter", Verb::Key("return")),
    ("oprime enter", Verb::Key("return")),
    ("dale enter", Verb::Key("return")),
    ("dale a enter", Verb::Key("return")),
    ("press enter", Verb::Key("return")),
    ("hit enter", Verb::Key("return")),
    ("presiona intro", Verb::Key("return")),
    ("pulsa intro", Verb::Key("return")),
    ("oprime intro", Verb::Key("return")),
    ("dale intro", Verb::Key("return")),
    ("dale a intro", Verb::Key("return")),
    ("press intro", Verb::Key("return")),
    ("hit intro", Verb::Key("return")),
    ("presiona escape", Verb::Key("escape")),
    ("pulsa escape", Verb::Key("escape")),
    ("oprime escape", Verb::Key("escape")),
    ("dale escape", Verb::Key("escape")),
    ("dale a escape", Verb::Key("escape")),
    ("press escape", Verb::Key("escape")),
    ("hit escape", Verb::Key("escape")),
    ("presiona tabulador", Verb::Key("tab")),
    ("pulsa tabulador", Verb::Key("tab")),
    ("oprime tabulador", Verb::Key("tab")),
    ("dale tabulador", Verb::Key("tab")),
    ("dale a tabulador", Verb::Key("tab")),
    ("press tabulador", Verb::Key("tab")),
    ("hit tabulador", Verb::Key("tab")),
    ("presiona espacio", Verb::Key("space")),
    ("pulsa espacio", Verb::Key("space")),
    ("oprime espacio", Verb::Key("space")),
    ("dale espacio", Verb::Key("space")),
    ("dale a espacio", Verb::Key("space")),
    ("press espacio", Verb::Key("space")),
    ("hit espacio", Verb::Key("space")),
    ("pon el video en pantalla completa", Verb::WholeVideo),
    ("video en pantalla completa", Verb::WholeVideo),
    ("video a pantalla completa", Verb::WholeVideo),
    ("pantalla completa el video", Verb::WholeVideo),
    ("agranda el video", Verb::WholeVideo),
    ("make the video full screen", Verb::WholeVideo),
    ("dale clic derecho a", Verb::Point(How::Right)),
    ("dale clic derecho en", Verb::Point(How::Right)),
    ("haz clic derecho en", Verb::Point(How::Right)),
    ("clic derecho en", Verb::Point(How::Right)),
    ("clic derecho a", Verb::Point(How::Right)),
    ("right click on", Verb::Point(How::Right)),
    ("right click", Verb::Point(How::Right)),
    ("dale doble clic a", Verb::Point(How::Double)),
    ("dale doble clic en", Verb::Point(How::Double)),
    ("haz doble clic en", Verb::Point(How::Double)),
    ("doble clic en", Verb::Point(How::Double)),
    ("doble clic a", Verb::Point(How::Double)),
    ("double click on", Verb::Point(How::Double)),
    ("double click", Verb::Point(How::Double)),
    ("busca en la pagina", Verb::Find),
    ("buscar en la pagina", Verb::Find),
    ("busca en esta pagina", Verb::Find),
    ("encuentra en la pagina", Verb::Find),
    ("find in the page", Verb::Find),
    ("find on the page", Verb::Find),
    ("salta el anuncio", Verb::SkipAd),
    ("salta la publicidad", Verb::SkipAd),
    ("saltar el anuncio", Verb::SkipAd),
    ("saltate el anuncio", Verb::SkipAd),
    ("omite el anuncio", Verb::SkipAd),
    ("omitir el anuncio", Verb::SkipAd),
    ("omitir anuncio", Verb::SkipAd),
    ("quita el anuncio", Verb::SkipAd),
    ("skip the ad", Verb::SkipAd),
    ("skip ad", Verb::SkipAd),
    ("dale clic a", Verb::Click),
    ("dale clic en", Verb::Click),
    ("dale click a", Verb::Click),
    ("dale click en", Verb::Click),
    ("dale clic al", Verb::Click),
    ("dale click al", Verb::Click),
    ("haz clic en", Verb::Click),
    ("haz click en", Verb::Click),
    ("haz clic a", Verb::Click),
    ("haz clic al", Verb::Click),
    ("hazle clic a", Verb::Click),
    ("clic en", Verb::Click),
    ("click en", Verb::Click),
    ("click on", Verb::Click),
    ("dale al", Verb::Click),
    ("dale a", Verb::Click),
    ("dale en", Verb::Click),
    ("tap on", Verb::Click),
    ("quita el silencio", Verb::Unmute),
    ("quitar el silencio", Verb::Unmute),
    ("quitale el silencio", Verb::Unmute),
    ("activa el sonido", Verb::Unmute),
    ("activa el volumen", Verb::Unmute),
    ("devuelve el sonido", Verb::Unmute),
    ("sound on", Verb::Unmute),
    ("quita el sonido", Verb::Mute),
    ("quita el volumen", Verb::Mute),
    ("sin sonido", Verb::Mute),
    ("sound off", Verb::Mute),
    ("deja de reproducir", Verb::Track(Track::Pause)),
    ("dejar de reproducir", Verb::Track(Track::Pause)),
    ("deja de sonar", Verb::Track(Track::Pause)),
    ("no reproduzcas", Verb::Track(Track::Pause)),
    ("stop playing", Verb::Track(Track::Pause)),
    ("dont play", Verb::Track(Track::Pause)),
    ("quita la pausa", Verb::Track(Track::Play)),
    ("quitale la pausa", Verb::Track(Track::Play)),
    ("deten la musica", Verb::Track(Track::Pause)),
    ("deten el video", Verb::Track(Track::Pause)),
    ("para la musica", Verb::Track(Track::Pause)),
    ("para el video", Verb::Track(Track::Pause)),
    ("para la cancion", Verb::Track(Track::Pause)),
    ("stop the music", Verb::Track(Track::Pause)),
    ("stop the video", Verb::Track(Track::Pause)),
    ("proxima cancion", Verb::Track(Track::Next)),
    ("foto de la pantalla", Verb::Shoot),
    ("screen shot", Verb::Shoot),
    ("cierra la pestana", Verb::CloseTab),
    ("cierra esta pestana", Verb::CloseTab),
    ("cierra esa pestana", Verb::CloseTab),
    ("cerrar la pestana", Verb::CloseTab),
    ("cerrar esta pestana", Verb::CloseTab),
    ("close the tab", Verb::CloseTab),
    ("close this tab", Verb::CloseTab),
    ("close tab", Verb::CloseTab),
    ("vuelve a abrir la pestana", Verb::Reopen),
    ("vuelve a abrir esa pestana", Verb::Reopen),
    ("volver a abrir la pestana", Verb::Reopen),
    ("vuelve atras", Verb::Back),
    ("ve atras", Verb::Back),
    ("pagina anterior", Verb::Back),
    ("search for", Verb::Search),
    ("look up", Verb::Search),
    ("google for", Verb::Search),
    ("cambia de pestana", Verb::NextTab),
    ("cambiar de pestana", Verb::NextTab),
    ("switch tabs", Verb::NextTab),
    ("llevame a", Verb::Show),
    ("llevame al", Verb::Show),
    ("llevame hasta", Verb::Show),
    ("llevame para", Verb::Show),
    ("ve al", Verb::Show),
    ("cambia al", Verb::Show),
    ("cambiame a", Verb::Show),
    ("cambiame al", Verb::Show),
    ("ir al", Verb::Show),
    ("vamos al", Verb::Show),
    ("vuelve al", Verb::Show),
    ("volver al", Verb::Show),
    ("regresa al", Verb::Show),
    ("pasate a", Verb::Show),
    ("pasate al", Verb::Show),
    ("muevete a", Verb::Show),
    ("muevete al", Verb::Show),
    ("take me to", Verb::Show),
    ("bring me to", Verb::Show),
    ("quiero ver", Verb::Show),
    ("quisiera ver", Verb::Show),
    ("trae al frente", Verb::Show),
    ("pon al frente", Verb::Show),
    ("cambia a", Verb::Show),
    ("cambiar a", Verb::Show),
    ("cambiate a", Verb::Show),
    ("ve a", Verb::Show),
    ("vete a", Verb::Show),
    ("ir a", Verb::Show),
    ("vamos a", Verb::Show),
    ("vuelve a", Verb::Show),
    ("volver a", Verb::Show),
    ("regresa a", Verb::Show),
    ("switch to", Verb::Show),
    ("go back to", Verb::Show),
    ("go to", Verb::Show),
    ("go back", Verb::Back),
    ("mas volumen", Verb::Up),
    ("volume up", Verb::Up),
    ("turn up", Verb::Up),
    ("menos volumen", Verb::Down),
    ("volume down", Verb::Down),
    ("turn down", Verb::Down),
];

const WORDS: &[(Verb, &str)] = &[
    (
        Verb::Open,
        "abre abra abrir abras abreme inicia iniciar lanza lanzar ejecuta ejecutar open launch start",
    ),
    (
        Verb::Show,
        "muestra muestre mostrar ensena enfoca enfocar show focus",
    ),
    (
        Verb::Minimize,
        "minimiza minimice minimizar minimices minimize",
    ),
    (
        Verb::Restore,
        "restaura restaure restaurar desminimiza restore unminimize",
    ),
    (Verb::Close, "cierra cierre cerrar cierres close quit"),
    (
        Verb::Hide,
        "oculta oculte ocultar esconde esconda esconder hide",
    ),
    (
        Verb::Up,
        "sube suba subir subas aumenta aumentar raise increase louder",
    ),
    (
        Verb::Down,
        "baja baje bajar bajes reduce reducir disminuye lower decrease quieter",
    ),
    (
        Verb::Click,
        "presiona presionar pulsa pulsar oprime toca selecciona seleccionar marca desmarca click press tap select",
    ),
    (Verb::Reopen, "reabre reabrir reopen"),
    (
        Verb::Reload,
        "recarga recargar refresca refrescar actualiza reload refresh",
    ),
    (Verb::Search, "busca buscar busque googlea search"),
    (
        Verb::Merge,
        "unifica unifique unificar une unir junta junte juntar fusiona fusionar combina combinar merge join combine",
    ),
    (Verb::Level, "volumen volume"),
    (
        Verb::Mute,
        "silencio silencia silenciar silencie mutea mutear mute callate",
    ),
    (Verb::Unmute, "unmute desmutea"),
    (
        Verb::Track(Track::Pause),
        "pausa pause pausar pauses deten detener detenga frena frenar parar stop",
    ),
    (
        Verb::Track(Track::Play),
        "reproduce reproduzca reproducir reanuda reanudar continua continuar play resume",
    ),
    (Verb::Track(Track::Next), "siguiente next skip"),
    (Verb::Track(Track::Previous), "anterior previous"),
    (
        Verb::Shoot,
        "captura capture capturar pantallazo screenshot",
    ),
    (Verb::Lock, "bloquea bloquee bloquear lock"),
];

/// The verb that begins here, how many words it takes and whether it carries what it acts on.
fn verb_at(said: &[String]) -> Option<(Verb, usize, bool)> {
    let phrase = PHRASES.iter().find_map(|(text, verb)| {
        let count = text.split(' ').count();
        let is = said.len() >= count && text.split(' ').eq(&said[..count]);
        is.then_some((*verb, count, false))
    });
    // The longest says it best: «paste», «paste without format».
    let deed = crate::system::deed_at(said).map(|(at, count)| (Verb::Do(at), count, false));
    let phrase = phrase
        .into_iter()
        .chain(deed)
        .max_by_key(|(_, count, _)| *count);
    let word = said.first()?;
    let of = |word: &str| {
        let found = WORDS
            .iter()
            .find(|(_, list)| crate::arrange::has(list, word));
        found.map(|(verb, _)| *verb)
    };
    phrase
        .or_else(|| of(word).map(|verb| (verb, 1, false)))
        .or_else(|| {
            let (bare, it) = crate::arrange::verb(word);
            of(bare).map(|verb| (verb, 1, it))
        })
}

struct Part {
    verb: Verb,
    words: Vec<String>,
}

/// One part for each verb.
fn parts(said: &[String], apps: &Names) -> Vec<Part> {
    // «Para YouTube» is «stop», not «for», when it begins the phrase and no place follows.
    let mut said = said.to_vec();
    if said.first().is_some_and(|w| w == "para" || w == "paralo")
        && !said
            .iter()
            .any(|w| crate::arrange::has("tele televisor mac izquierda derecha", w))
    {
        said[0] = "pausa".into();
    }
    let said = said.as_slice();
    let mut parts = vec![Part {
        verb: Verb::Place,
        words: Vec::new(),
    }];
    let mut at = 0;
    while at < said.len() {
        let rest = &said[at..];
        let last = parts.len() - 1;
        let (now, fresh) = (parts[last].verb, parts[last].words.is_empty());
        // What is looked for can be anything.
        if now == Verb::Find || (now == Verb::Search && !(fresh && crate::tabs::said(rest))) {
            parts[last].words.extend_from_slice(rest);
            break;
        }
        // A button can say anything, but «and» with another order ends it.
        if matches!(now, Verb::Click | Verb::Point(_)) {
            let and = ["y", "and", "luego", "then"].contains(&rest[0].as_str());
            let order = |w: &[String]| {
                verb_at(w).is_some()
                    || w.first()
                        .is_some_and(|w| crate::arrange::places(w).is_some())
            };
            if !(and && order(&rest[1..])) {
                parts[last].words.push(rest[0].clone());
                at += 1;
                continue;
            }
        }
        // «Open Screenshot»: a name right after its verb.
        let named = (now.takes_apps() && !crate::arrange::is_filler(&rest[0]))
            .then(|| crate::arrange::whole_app_at(rest, apps));
        if let Some((_, count)) = named.flatten() {
            parts[last].words.extend_from_slice(&rest[..count]);
            at += count;
            continue;
        }
        match verb_at(rest) {
            // «Raise the volume»: the same order.
            Some((Verb::Level, count, _))
                if matches!(now, Verb::Up | Verb::Down | Verb::Mute | Verb::Unmute) =>
            {
                at += count;
            }
            // «Turn the volume up».
            Some((verb @ (Verb::Up | Verb::Down), count, _)) if now == Verb::Level && fresh => {
                parts[last].verb = verb;
                at += count;
            }
            Some((verb, count, _)) => {
                let mut words = Vec::new();
                // «Edge, minimize it».
                if now == Verb::Place && verb.takes_apps() {
                    let items = crate::arrange::items(&parts[last].words, apps);
                    let names = |i: &Item| matches!(i, Item::Who(_) | Item::Unknown(_));
                    if !items.is_empty() && items.iter().all(names) {
                        words = std::mem::take(&mut parts[last].words);
                    }
                }
                // «Go to the next tab», «the previous tab».
                if matches!(verb, Verb::Track(Track::Next | Track::Previous))
                    && matches!(now, Verb::Place | Verb::Show)
                {
                    let words_now = &parts[last].words;
                    let empty = words_now.iter().all(|w| crate::arrange::is_filler(w));
                    if crate::tabs::said(words_now) || (now == Verb::Show && empty) {
                        parts[last].verb = verb;
                        at += count;
                        continue;
                    }
                }
                // «Put Spotify on pause»: it is not placed anywhere.
                if now == Verb::Place && matches!(verb, Verb::Track(_) | Verb::Mute) {
                    let items = crate::arrange::items(&parts[last].words, apps);
                    let thing = |i: &Item| match i {
                        Item::Who(_) | Item::It => true,
                        Item::Unknown(at) => {
                            verb != Verb::Mute
                                || crate::arrange::has(PLAYED, &parts[last].words[*at])
                        }
                        _ => false,
                    };
                    if items.iter().all(thing) {
                        // «Put YouTube on pause»: a site goes with it.
                        words = std::mem::take(&mut parts[last].words);
                        // «Put it» has said all it had to.
                        words.retain(|w| crate::arrange::places(w).is_none());
                        if verb == Verb::Mute {
                            words.clear();
                        }
                    }
                }
                parts.push(Part { verb, words });
                at += count;
            }
            None => {
                if crate::arrange::places(&rest[0]).is_some() && now != Verb::Place {
                    parts.push(Part {
                        verb: Verb::Place,
                        words: Vec::new(),
                    });
                }
                let last = parts.len() - 1;
                parts[last].words.push(rest[0].clone());
                at += 1;
            }
        }
    }
    parts
}

/// What could not be understood: a word, or the whole.
pub type Unclear = Option<String>;

/// «Write …»: what goes before it, and the text as it was said, with its capitals and accents.
fn to_type(text: &str) -> Option<(String, Order)> {
    const WRITE: &str = "escribe escribir escriba escribeme digita teclea type write";
    const ENTER: &[&str] = &[
        "y dale enter",
        "y presiona enter",
        "y pulsa enter",
        "y oprime enter",
        "y enter",
        "and press enter",
        "and hit enter",
    ];
    let words: Vec<&str> = text.split_whitespace().collect();
    let plain: Vec<String> = words
        .iter()
        .map(|w| crate::arrange::words(w).concat())
        .collect();
    let at = plain.iter().position(|w| crate::arrange::has(WRITE, w))?;
    // It is an order at the start or after another, not a word of one.
    let starts = at == 0
        || words[at - 1].ends_with(',')
        || ["y", "and", "luego", "favor"].contains(&plain[at - 1].as_str());
    let (before, mut rest, said) = (&words[..at], &words[at + 1..], &plain[at + 1..]);
    let mut enter = false;
    for end in ENTER {
        let end: Vec<&str> = end.split(' ').collect();
        if said.len() > end.len()
            && said.ends_with(&end.iter().map(ToString::to_string).collect::<Vec<_>>())
        {
            let left = said.len() - end.len();
            (rest, enter) = (&rest[..left], true);
            break;
        }
    }
    if !starts || rest.is_empty() {
        return None;
    }
    let text = rest.join(" ");
    let text = text.trim_end_matches([',', '.']).to_string();
    let mut before = before.join(" ");
    if let Some(cut) = before
        .strip_suffix(" y")
        .or_else(|| before.strip_suffix(" and"))
    {
        before = cut.to_string();
    }
    Some((before, Order::Type { text, enter }))
}

/// What a phrase asks for. All of it, or nothing.
pub fn understand(text: &str, apps: &Names) -> Result<Vec<Order>, Unclear> {
    if let Some((before, typing)) = to_type(text) {
        let mut orders = Vec::new();
        if !crate::arrange::words(&before)
            .iter()
            .all(|w| crate::arrange::is_filler(w))
        {
            orders = understand(&before, apps)?;
        }
        orders.push(typing);
        return Ok(orders);
    }
    let said = crate::arrange::words(text);
    let mut orders = Vec::new();
    let mut list = parts(&said, apps);
    keep_tabs(&mut list, apps);
    for part in list {
        if page_order(&part, &mut orders)? || tab_order(&part, apps, &mut orders)? {
            continue;
        }
        if part.verb == Verb::Place {
            // «And», «please».
            if !crate::arrange::items(&part.words, apps).is_empty() {
                let wish = crate::arrange::understand(&part.words, apps)?;
                orders.push(Order::Place(wish));
            }
        } else if part.verb.takes_apps() {
            window_order(&part, apps, &mut orders)?;
        } else {
            orders.push(plain_order(&part, apps)?);
        }
    }
    // «Leave Edge and close the rest»: but the ones the phrase names.
    let named: Vec<usize> = orders.iter().flat_map(named).collect();
    for order in &mut orders {
        if let Order::Minimize(who)
        | Order::Restore(who)
        | Order::CloseWindow(who)
        | Order::Quit(who)
        | Order::Hide(who) = order
            && who.rest
            && who.but.is_empty()
        {
            who.but.clone_from(&named);
        }
    }
    if orders.is_empty() {
        return Err(None);
    }
    Ok(orders)
}

/// «Close all the tabs but the YouTube one», «close all the tabs and leave only the YouTube one»,
/// «leave only the YouTube tab».
fn keep_tabs(list: &mut Vec<Part>, apps: &Names) {
    const KEEP: &str = "deja dejar deje dejes dejame dejando manten conserva conservar keep leave";
    const BUT: &str = "menos excepto salvo except but no";
    const ONLY: &str = "solo solamente unicamente only";
    let has = |words: &[String], any: &str| words.iter().any(|w| crate::arrange::has(any, w));
    let keeps = |p: &Part| {
        let first = p
            .words
            .iter()
            .find(|w| !has(std::slice::from_ref(w), "solo y only"));
        p.verb == Verb::Place && first.is_some_and(|w| crate::arrange::has(KEEP, w))
    };
    // «All of them» are tabs, if what stays is not an app.
    let tabs = |p: &Part| crate::tabs::said(&p.words) || has(&p.words, "todas");
    for at in 0..list.len() {
        let part = &list[at];
        let mut taken = 1;
        let kept = if part.verb == Verb::Close && tabs(part) {
            let but = part.words.iter().position(|w| crate::arrange::has(BUT, w));
            if let Some(but) = but {
                part.words[but + 1..].to_vec()
            } else if let Some(next) = list.get(at + 1).filter(|p| keeps(p)) {
                taken = 2;
                next.words.clone()
            } else {
                continue;
            }
        } else if keeps(part) && crate::tabs::said(&part.words) && has(&part.words, ONLY) {
            part.words.clone()
        } else {
            continue;
        };
        let place = |i: &Item| matches!(i, Item::Side { .. } | Item::How(_));
        if crate::arrange::items(&kept, apps).iter().any(place) {
            continue;
        }
        list[at] = Part {
            verb: Verb::Keep,
            words: kept,
        };
        if taken == 2 {
            list.remove(at + 1);
        }
        return;
    }
}

/// What is for the page or the window in front: pressing, scrolling, «the second video».
fn page_order(part: &Part, orders: &mut Vec<Order>) -> Result<bool, Unclear> {
    const TITLES: &str = "video videos resultado result enlace link noticia articulo article cancion \
        song titulo";
    let words = || {
        let words = part.words.iter();
        words.filter(|w| !crate::arrange::is_filler(w))
    };
    let order = match part.verb {
        Verb::Do(at) => {
            if let Some(word) = words().next() {
                return Err(Some(word.clone()));
            }
            Order::Do(at)
        }
        Verb::Find if part.words.is_empty() => return Err(None),
        Verb::Find => {
            orders.push(Order::Chord("f", &[crate::keymap::Mod::Primary]));
            Order::Type {
                text: part.words.join(" "),
                enter: true,
            }
        }
        Verb::Point(how) if words().next().is_some() => {
            Order::Point(words().cloned().collect(), how)
        }
        Verb::Open | Verb::Show | Verb::Search if crate::system::pane(&part.words).is_some() => {
            Order::Settings(crate::system::pane(&part.words).unwrap_or_default())
        }
        Verb::Open if crate::system::shortcut(&part.words).is_some() => {
            Order::Shortcut(crate::system::shortcut(&part.words).unwrap_or_default())
        }
        Verb::Open | Verb::Show | Verb::Search if crate::system::wanted(&part.words).is_some() => {
            Order::File(crate::system::wanted(&part.words).ok_or(None)?)
        }
        Verb::Key(key) => {
            let extra = "pagina final principio inicio todo mas poco page";
            if let Some(word) = words().find(|w| !crate::arrange::has(extra, w)) {
                return Err(Some(word.clone()));
            }
            Order::Key(key)
        }
        Verb::WholeVideo => Order::Press(vec!["pantalla".into(), "completa".into()]),
        Verb::SkipAd => Order::Press(vec!["omitir".into()]),
        Verb::Click | Verb::Open | Verb::Show | Verb::Track(Track::Play) => {
            let said: Vec<&String> = words().collect();
            let title = match said.as_slice() {
                [one, kind] if crate::arrange::has(TITLES, kind) => crate::tabs::place(one),
                [one] if part.verb == Verb::Click => crate::tabs::place(one),
                _ => None,
            };
            if let Some(title) = title {
                orders.push(Order::Title(title));
                return Ok(true);
            }
            if part.verb != Verb::Click {
                return Ok(false);
            }
            const NOISE: &str = "boton button opcion option casilla link enlace dice";
            let about = said.into_iter().filter(|w| !crate::arrange::has(NOISE, w));
            let about: Vec<String> = about.cloned().collect();
            match about.as_slice() {
                [] => return Err(None),
                [one] if crate::arrange::has("play reproducir", one) => Order::Track(Track::Play),
                [one] if crate::arrange::has("pausa pause", one) => Order::Track(Track::Pause),
                _ => Order::Press(about),
            }
        }
        _ => return Ok(false),
    };
    orders.push(order);
    Ok(true)
}

/// What is about a tab of the browser: it says so, or it goes to what is not an app.
fn tab_order(part: &Part, apps: &Names, orders: &mut Vec<Order>) -> Result<bool, Unclear> {
    let said = crate::tabs::said(&part.words);
    let items = crate::arrange::items(&part.words, apps);
    let unknown = items.iter().any(|i| matches!(i, Item::Unknown(_)));
    let goes = |i: &Item| matches!(i, Item::Side { from: false, .. } | Item::How(_));
    let wish = crate::tabs::understand(&part.words, apps);
    let step = |which| {
        let app = wish.as_ref().and_then(|w| w.app);
        Order::Tab(Tab {
            app,
            ..Tab::of(which)
        })
    };
    match part.verb {
        Verb::Keep => orders.push(Order::CloseThatTab(match wish {
            // «Leave only this one».
            None => Tab::of(Which::Others),
            Some(tab) => {
                let Which::About(about) = tab.which else {
                    return Err(None);
                };
                Tab {
                    which: Which::But(about),
                    many: true,
                    ..tab
                }
            }
        })),
        Verb::Search if part.words.is_empty() => return Err(None),
        // «Find the GitHub tab».
        Verb::Search if said => orders.push(Order::Tab(wish.ok_or(None)?)),
        Verb::Search if crate::tabs::names_place(&part.words) => {
            let url = crate::tabs::search(&part.words);
            orders.push(Order::Browse(vec![url], None));
        }
        Verb::Search => orders.push(Order::Seek(part.words.clone())),
        Verb::Merge => {
            let mut words = part.words.clone();
            words.retain(|w| !crate::tabs::said(std::slice::from_ref(w)) && w != "ventana");
            let items = crate::arrange::items(&words, apps);
            let mut list = Vec::new();
            for item in items {
                match item {
                    Item::Who(Who::App { at, .. }) => list.push(at),
                    Item::Unknown(at) => return Err(words.get(at).cloned()),
                    Item::Side { .. } | Item::Swap => return Err(None),
                    _ => {}
                }
            }
            orders.push(Order::Merge(list));
        }
        Verb::Reopen => orders.push(step(Which::Closed)),
        Verb::Reload => orders.push(step(Which::Reload)),
        Verb::Back => orders.push(step(Which::Back)),
        Verb::NextTab => orders.push(step(Which::Next)),
        Verb::Track(Track::Next) if said => orders.push(step(Which::Next)),
        Verb::Track(Track::Previous) if said => orders.push(step(Which::Previous)),
        Verb::CloseTab if unknown => {
            orders.push(Order::CloseThatTab(wish.ok_or(None)?));
        }
        Verb::Close if said => orders.push(match wish {
            Some(tab) if tab.which == Which::New => return Err(None),
            Some(tab) => Order::CloseThatTab(tab),
            None => Order::CloseTab,
        }),
        Verb::Show | Verb::Open | Verb::Place if said || (unknown && part.verb != Verb::Place) => {
            // «Show the desktop», «show everything but…».
            let other = "escritorio desktop menos excepto salvo except but";
            if !said && part.words.iter().any(|w| crate::arrange::has(other, w)) {
                return Ok(false);
            }
            let tab = match wish {
                Some(tab) => tab,
                None if part.verb == Verb::Open => Tab::of(Which::New),
                None => return Err(None),
            };
            if matches!(tab.which, Which::All | Which::Others) {
                return Err(None);
            }
            // «Open flights to Cartagena in a tab».
            let opens = part.verb == Verb::Open;
            orders.push(match &tab.which {
                Which::About(about) if opens && (tab.new || said) => Order::Tab(Tab {
                    which: Which::Open(about.clone()),
                    ..tab
                }),
                _ => Order::Tab(tab),
            });
            // «Put the GitHub tab on the TV»: its window, once it is in front.
            let mut put: Vec<Item> = items.iter().copied().filter(goes).collect();
            if !put.is_empty() {
                put.insert(0, Item::Who(Who::Front));
                orders.push(Order::Place(crate::arrange::place(put).ok_or(None)?));
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn named(order: &Order) -> Vec<usize> {
    match order {
        Order::Place(Wish::Steps(steps)) => steps
            .iter()
            .filter_map(|s| match s.who {
                Who::App { at, .. } => Some(at),
                _ => None,
            })
            .collect(),
        Order::Open(apps) => apps.clone(),
        Order::Show(app) => vec![*app],
        Order::Minimize(who) | Order::Restore(who) | Order::CloseWindow(who) => {
            who.apps.iter().map(|(at, _)| *at).collect()
        }
        _ => Vec::new(),
    }
}

/// Opening, closing, minimizing… and where the window goes, if it says so.
fn window_order(part: &Part, apps: &Names, orders: &mut Vec<Order>) -> Result<(), Unclear> {
    const BUT: &[&str] = &["menos", "excepto", "salvo", "except", "but"];
    let verb = part.verb;
    let has = |list: &[&str]| part.words.iter().any(|w| list.contains(&w.as_str()));
    // «Show the desktop».
    let desktop = ["escritorio", "desktop"];
    if verb == Verb::Show && has(&desktop) {
        orders.push(Order::Hide(Target {
            everything: true,
            ..Target::default()
        }));
        return Ok(());
    }
    let split = part.words.iter().position(|w| BUT.contains(&w.as_str()));
    let (words, but) = part.words.split_at(split.unwrap_or(part.words.len()));
    let but = but.get(1..).unwrap_or_default();
    let read = |words: &[String]| {
        let items = crate::arrange::items(words, apps);
        match items.iter().find(|i| matches!(i, Item::Unknown(_))) {
            Some(Item::Unknown(at)) => Err(words.get(*at).cloned()),
            _ => Ok(items),
        }
    };
    let mut items = read(words)?;
    let app = |i: &Item| match i {
        Item::Who(Who::App { at, all }) => Some((*at, *all)),
        _ => None,
    };
    let goes = |i: &Item| matches!(i, Item::Side { from: false, .. } | Item::How(_));
    let named = items.iter().filter(|i| app(i).is_some()).count();
    if let Some(first) = items.iter().position(goes)
        && named > 0
    {
        if verb == Verb::Open {
            // It opens by itself to be placed.
            orders.push(Order::Place(crate::arrange::place(items).ok_or(None)?));
            return Ok(());
        }
        // «Minimize Word and Edge on the TV»: the last one named begins another order.
        let last = items[..first].iter().rposition(|i| app(i).is_some());
        if let Some(last) = last.filter(|_| named > 1) {
            let placed = items.split_off(last);
            let place = Order::Place(crate::arrange::place(placed).ok_or(None)?);
            let who = Target {
                apps: items.iter().filter_map(app).collect(),
                ..Target::default()
            };
            if who.apps.is_empty() {
                return Err(None);
            }
            orders.extend(of(
                verb,
                who,
                has(&["ventana", "ventanas", "window", "windows"]),
            ));
            orders.push(place);
            return Ok(());
        }
    }
    let mut who = Target {
        apps: items.iter().filter_map(app).collect(),
        everything: items.contains(&Item::Who(Who::Everything)),
        rest: items.contains(&Item::Who(Who::Rest)),
        but: read(but)?
            .iter()
            .filter_map(app)
            .map(|(at, _)| at)
            .collect(),
        on: items.iter().find_map(|i| match i {
            Item::Side { to, .. } => Some(*to),
            _ => None,
        }),
    };
    // «Close what is on the TV»; «everything but Edge».
    let some_side = who.on.is_some() && who.apps.is_empty();
    who.everything |= !who.rest && (some_side || !who.but.is_empty());
    if who.everything && !who.apps.is_empty() {
        return Err(None);
    }
    if split.is_some() && who.but.is_empty() {
        return Err(None);
    }
    if has(&["ventanas", "windows"]) {
        who.apps.iter_mut().for_each(|(_, all)| *all = true);
    }
    match verb {
        Verb::Open if !who.apps.is_empty() => {
            orders.push(Order::Open(who.apps.iter().map(|(at, _)| *at).collect()));
        }
        Verb::Show if who.everything && who.on.is_none() => orders.push(Order::Restore(who)),
        Verb::Show if who.apps.len() == 1 => orders.push(Order::Show(who.apps[0].0)),
        Verb::Open | Verb::Show => return Err(None),
        _ => {
            let window = has(&["ventana", "ventanas", "window", "windows"]);
            let program = has(&["programa", "app", "aplicacion", "program", "application"]);
            let front = !who.many() && who.apps.is_empty();
            orders.extend(of(verb, who, window || (front && !program)));
        }
    }
    Ok(())
}

fn of(verb: Verb, who: Target, window: bool) -> Option<Order> {
    Some(match verb {
        Verb::Minimize => Order::Minimize(who),
        Verb::Restore => Order::Restore(who),
        Verb::Hide => Order::Hide(who),
        Verb::Close if window => Order::CloseWindow(who),
        Verb::Close => Order::Quit(who),
        _ => return None,
    })
}

/// The number that a word is, up to 100.
fn number(word: &str) -> Option<u8> {
    const TENS: &[(&str, u8)] = &[
        ("cero", 0),
        ("zero", 0),
        ("cinco", 5),
        ("five", 5),
        ("diez", 10),
        ("ten", 10),
        ("quince", 15),
        ("veinte", 20),
        ("twenty", 20),
        ("treinta", 30),
        ("thirty", 30),
        ("cuarenta", 40),
        ("forty", 40),
        ("cincuenta", 50),
        ("fifty", 50),
        ("sesenta", 60),
        ("sixty", 60),
        ("setenta", 70),
        ("seventy", 70),
        ("ochenta", 80),
        ("eighty", 80),
        ("noventa", 90),
        ("ninety", 90),
        ("cien", 100),
        ("hundred", 100),
        ("mitad", 50),
        ("half", 50),
        ("maximo", 100),
        ("max", 100),
        ("maximum", 100),
        ("tope", 100),
        ("minimo", 5),
        ("minimum", 5),
    ];
    let known = TENS.iter().find(|(name, _)| *name == word);
    let digits = word.parse::<u8>().ok().filter(|n| *n <= 100);
    known.map(|(_, n)| *n).or(digits)
}

/// What a player plays.
const PLAYED: &str = "musica cancion video tema pista reproduccion pelicula music song track movie \
    spotify podcast sonando suena sonar reproduciendo reproduce playing pestana pestanas pagina \
    tab ese esa este esto eso";

/// The orders that are not for a window.
fn plain_order(part: &Part, apps: &Names) -> Result<Order, Unclear> {
    const STEP: i8 = 12;
    const TV_STEP: i8 = 4;
    const LITTLE: &[&str] = &["poco", "poquito", "poquitico", "little", "bit"];
    const LOT: &[&str] = &["mucho", "harto", "bastante", "lot", "much"];
    const TELE: &[&str] = &["tele", "televisor", "television", "tv"];
    const SOUND: &[&str] = &[
        "musica", "sonido", "music", "sound", "mas", "ciento", "percent",
    ];
    const SCREEN: &[&str] = &[
        "toma", "tomar", "completa", "ventana", "window", "whole", "full",
    ];
    const MAC: &[&str] = &[
        "mac",
        "computador",
        "computadora",
        "macbook",
        "computer",
        "sesion",
    ];
    let words = &part.words;
    let has = |list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
    let loud = matches!(
        part.verb,
        Verb::Up | Verb::Down | Verb::Level | Verb::Mute | Verb::Unmute
    );
    // What is said about it, so nothing is left out.
    let fits = |word: &str| {
        crate::arrange::is_filler(word)
            || match part.verb {
                Verb::Track(_) => crate::arrange::has(PLAYED, word),
                Verb::Shoot => SCREEN.contains(&word) || MAC.contains(&word),
                Verb::Lock => MAC.contains(&word),
                Verb::CloseTab | Verb::NextTab => false,
                _ => {
                    [LITTLE, LOT, SOUND, MAC, TELE]
                        .iter()
                        .any(|l| l.contains(&word))
                        || number(word).is_some()
                }
            }
    };
    // «Pause the music in Spotify»: the key reaches whoever plays.
    let mut about = Vec::new();
    let mut at = 0;
    while at < words.len() {
        if fits(&words[at]) {
            at += 1;
            continue;
        }
        match crate::arrange::whole_app_at(&words[at..], apps) {
            Some((_, count)) if matches!(part.verb, Verb::Track(_)) => at += count,
            // «Pause YouTube»: of a site, a tab, whatever it is called.
            _ if matches!(part.verb, Verb::Track(_)) => {
                // «Put» is only how it is said.
                if crate::arrange::places(&words[at]).is_none() {
                    about.push(words[at].clone());
                }
                at += 1;
            }
            _ => return Err(Some(words[at].clone())),
        }
    }
    if let (Verb::Track(track), false) = (part.verb, about.is_empty()) {
        return Ok(Order::Player(track, about));
    }
    let on_tv = loud && has(TELE);
    let level = words.iter().enumerate().find_map(|(i, w)| {
        let to = i > 0 && ["a", "al", "to", "at", "en", "la"].contains(&words[i - 1].as_str());
        number(w).map(|n| (n, to))
    });
    let step = |step: i8, sign: i8| {
        let by = if has(LITTLE) {
            step / 2
        } else if has(LOT) {
            step * 2
        } else {
            step
        };
        by * sign
    };
    Ok(match part.verb {
        Verb::Up | Verb::Down => {
            let sign = if part.verb == Verb::Up { 1 } else { -1 };
            match level {
                // It is known by steps.
                Some(_) if on_tv => return Err(None),
                None if on_tv => Order::TvVolume(step(TV_STEP, sign)),
                Some((to, true)) => Order::Volume(Volume::To(to)),
                Some((by, false)) => {
                    let by = i8::try_from(by).unwrap_or(100);
                    Order::Volume(Volume::By(by * sign))
                }
                None => Order::Volume(Volume::By(step(STEP, sign))),
            }
        }
        _ if on_tv => return Err(None),
        Verb::Level => Order::Volume(Volume::To(level.ok_or(None)?.0)),
        Verb::Mute => Order::Volume(Volume::Mute(true)),
        Verb::Unmute => Order::Volume(Volume::Mute(false)),
        Verb::Track(track) => Order::Track(track),
        Verb::Shoot => Order::Shoot {
            window: has(&["ventana", "window"]),
        },
        Verb::Lock => Order::Lock,
        Verb::CloseTab => Order::CloseTab,
        _ => return Err(None),
    })
}

/// What the bar at the bottom says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bar {
    Doing(String),
    /// Before closing several.
    Asks(String),
    /// It is about to be done, unless B stops it.
    Soon(String),
    Done(String),
    /// It needs something from you to go on, and stays until you see to it.
    Needs(String),
    Failed(String),
}

#[derive(Default)]
struct State {
    /// With when it goes away, if it does by itself.
    bar: Option<(Bar, Option<Instant>)>,
    /// What waits for a yes.
    waits: Option<Waits>,
    /// Keys for whoever has the keyboard, and how many are still to be pressed.
    keys: Vec<Act>,
    pending: usize,
    /// Something is being done, and B stops it.
    busy: bool,
    stop: bool,
    /// Claude is doing it, for this phrase: what is said now is about the same.
    helps: Option<String>,
    /// You are talking: it waits to hear you out, and this is what you said.
    hold: bool,
    added: Vec<String>,
    /// You moved the mouse yourself.
    hand: bool,
    /// It was asked by voice, and is answered so.
    aloud: bool,
    /// When it was said.
    sent: Option<Instant>,
    /// It asks something, and the pad has not said so yet.
    buzz: bool,
    /// The language it was asked in.
    lang: Option<Lang>,
    /// What it is about to press.
    mark: Option<(crate::jump::Target, Instant)>,
}

enum Waits {
    /// All of it, to be done after a yes.
    Plan(Box<Plan>, Instant),
    /// Whoever is doing it waits for the answer.
    Step(Sender<bool>),
}

/// An understood phrase, with the apps there were.
struct Plan {
    words: String,
    orders: Vec<Order>,
    apps: Vec<crate::switcher::AppInfo>,
    /// The first ones are open.
    open: usize,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// One phrase after another.
static TURN: Mutex<()> = Mutex::new(());
/// How long a short result stays, and a long one at most.
const SHOWN: Duration = Duration::from_secs(5);
const READ: Duration = Duration::from_secs(20);
/// After waiting this long for a yes, what it was about may have changed.
const ASKED: Duration = Duration::from_secs(15);

/// The time it takes to read it, and a little more.
fn reading(text: &str) -> Duration {
    const SHORT: usize = 60;
    const A_SECOND: usize = 14;
    let long = text.chars().count().saturating_sub(SHORT) / A_SECOND;
    (SHOWN + Duration::from_secs(long as u64)).min(READ)
}

fn state<T>(with: impl FnOnce(&mut State) -> T) -> T {
    let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    with(state.get_or_insert_default())
}

fn show(bar: Bar) {
    let waits = matches!(bar, Bar::Asks(_) | Bar::Needs(_));
    state(|s| {
        // Asked with the keyboard, the pad is not in the hands.
        s.buzz = waits && !crate::typing::by_keys();
        s.bar = Some((bar, None));
    });
    crate::pace::wake();
}

/// Whether the pad should say that it asks something; once.
pub fn buzz() -> bool {
    state(|s| std::mem::take(&mut s.buzz))
}

/// The same, but it goes away by itself.
fn show_for(bar: Bar, stays: Duration) {
    state(|s| s.bar = Some((bar, Some(Instant::now() + stays))));
    crate::pace::wake();
    std::thread::spawn(move || {
        std::thread::sleep(stays + Duration::from_millis(50));
        crate::pace::wake();
    });
}

/// What to show now.
pub fn bar() -> Option<Bar> {
    state(|s| {
        let (bar, until) = s.bar.as_ref()?;
        if until.is_some_and(|until| Instant::now() >= until) {
            s.bar = None;
            return None;
        }
        Some(bar.clone())
    })
}

/// Whether what is shown stays until you close it.
pub fn rests() -> bool {
    matches!(bar(), Some(Bar::Needs(_) | Bar::Failed(_)))
}

/// What waits for a yes.
pub fn waits_for_yes() -> Option<String> {
    match bar() {
        Some(Bar::Asks(what)) => Some(what),
        _ => None,
    }
}

/// You saw it. What is being done, and what waits for a yes, goes on.
pub fn close() {
    conversation::close();
    state(|s| {
        if !s.busy && s.waits.is_none() {
            s.bar = None;
        }
    });
    crate::pace::wake();
}

/// Whether it counts down to something that B stops.
pub fn soon() -> bool {
    matches!(bar(), Some(Bar::Soon(_)))
}

pub fn asks() -> bool {
    matches!(bar(), Some(Bar::Asks(_)))
}

/// Keys to press now.
pub fn keys() -> Vec<Act> {
    state(|s| std::mem::take(&mut s.keys))
}

/// They were pressed.
pub fn pressed(count: usize) {
    state(|s| s.pending = s.pending.saturating_sub(count));
}

pub fn busy() -> bool {
    state(|s| s.busy)
}

pub fn stop() {
    state(|s| s.stop = true);
}

/// Whether Claude is at it: what you say then is for what it does.
pub fn helps() -> bool {
    state(|s| s.helps.is_some())
}

/// You took the mouse while Claude was at it: it stops before its next step.
pub fn by_hand() {
    state(|s| s.hand |= s.helps.is_some() && !matches!(s.bar, Some((Bar::Asks(_), _))));
}

/// You stopped talking and said nothing: it goes on.
pub fn release() {
    state(|s| s.hold = false);
}

/// What Claude is about to press, to point at it.
pub fn mark() -> Option<crate::jump::Target> {
    const POINTS: Duration = Duration::from_millis(900);
    let (target, since) = state(|s| s.mark)?;
    let left = POINTS.checked_sub(since.elapsed())?;
    crate::pace::soon(left);
    Some(target)
}

/// Presses keys, and waits until they are.
#[cfg(target_os = "macos")]
fn press_all(acts: Vec<Act>) {
    state(|s| {
        s.pending += acts.len();
        s.keys.extend(acts);
    });
    let since = Instant::now();
    while state(|s| s.pending) > 0 && since.elapsed() < Duration::from_secs(8) {
        std::thread::sleep(Duration::from_millis(15));
    }
    std::thread::sleep(Duration::from_millis(60));
}

/// Asks in the middle of something, and waits for the answer.
fn confirm(question: String) -> bool {
    let (tell, answer) = channel();
    state(|s| s.waits = Some(Waits::Step(tell)));
    tell_aloud(&question);
    show(Bar::Asks(question));
    let since = Instant::now();
    let yes = answer.recv().unwrap_or_default();
    measure::note(|e| e.ask_ms += measure::since(since));
    yes
}

/// Nothing on screen, nor waiting. What is being done stops.
pub fn clear() {
    crate::assistant::cool();
    drop_all();
}

/// You are going to speak: it is quiet, and what is on the screen goes. What it asks stays, to be
/// answered so.
pub fn listen() {
    crate::speech::hush();
    if asks() {
        crate::pace::wake();
    } else {
        clear();
    }
}

/// Says it, when it was asked for so.
fn tell_aloud(text: &str) -> bool {
    let says = state(|s| s.aloud);
    if says {
        crate::speech::say(text);
    }
    says
}

/// A yes or a no said to what it asks. Only a whole phrase of them counts.
fn reply(text: &str) -> Option<bool> {
    const YES: &str = "si yes yeah sure ok okay vale dale hazlo listo claro confirmo confirma \
        adelante correcto do it go ahead por favor please";
    const NO: &str =
        "no nope cancela cancelalo cancel dejalo para detente stop mejor gracias thanks";
    let words = crate::arrange::words(text);
    let all = |list: &str| words.iter().all(|w| crate::arrange::has(list, w));
    let polite = |w: &String| crate::arrange::has("por favor please mejor gracias thanks", w);
    if words.iter().all(polite) {
        return None;
    }
    if all(YES) {
        Some(true)
    } else if all(NO) {
        Some(false)
    } else {
        None
    }
}

fn drop_all() {
    let waited = state(|s| {
        s.bar = None;
        // What Claude does is not thrown away: what is said next may only correct it.
        s.hold = s.helps.is_some();
        s.stop = s.busy && !s.hold;
        s.waits.take()
    });
    // Nobody answered.
    if let Some(Waits::Plan(plan, _)) = waited {
        measure::left(&plan.words);
        conversation::end(&plan.words, Went::Stopped, t!("orders.left"));
    }
    crate::pace::wake();
}

/// Written in the panel, instead of said with X.
pub fn written(words: String, assistant: bool) {
    clear();
    let lang = crate::i18n::of(&words);
    state(|s| (s.aloud, s.lang) = (false, lang));
    take(words, false, assistant, Voice::now());
}

/// Said to it from the panel.
pub fn say(words: String) {
    drop_all();
    let lang = crate::i18n::of(&words);
    state(|s| (s.aloud, s.lang) = (false, lang));
    take(words, false, true, Voice::now());
}

/// What was heard cannot be done.
pub fn fail(words: &str, why: String, voice: Option<Voice>) {
    // What it asks still waits, and it was not answered.
    if asks() {
        release();
        crate::pace::wake();
        return;
    }
    if helps() {
        release();
        show(Bar::Doing(why));
        return;
    }
    if let Some(voice) = voice {
        measure::begin(voice);
    }
    finish(words, Err(why));
}

fn finish(words: &str, went: Result<String, String>) {
    end(words, went.map(|done| (done, Ends::Done)));
}

/// Where it got to, when it was left half done.
fn got_to(why: String) -> String {
    let turn = conversation::last().filter(|t| t.how == Went::Going);
    let step = turn.and_then(|t| t.steps().last().map(ToString::to_string));
    match step {
        Some(step) => format!("{why}\n{}", t!("orders.got_to", step = step)),
        None => why,
    }
}

fn end(words: &str, went: Result<(String, Ends), String>) {
    let failed = went.is_err();
    let (how, text) = match went {
        Ok((done, Ends::Done)) => (Went::Done, done),
        Ok((asks, Ends::Asks)) => (Went::Needs, asks),
        Ok((short, Ends::Short)) => (Went::Failed, short),
        Err(why) if why == t!("orders.left") || why == t!("orders.stopped") => (Went::Stopped, why),
        Err(why) => (Went::Failed, why),
    };
    let said = text.clone();
    let text = match how {
        Went::Failed if failed => got_to(text),
        _ => text,
    };
    let ended = match how {
        Went::Stopped => End::Stopped,
        Went::Failed => End::Failed,
        _ => End::Done,
    };
    measure::end(words, ended, &text);
    conversation::end(words, how, &text);
    // Nothing was said, or you stopped it: there is nothing to see to.
    let small = how == Went::Stopped || words.trim().is_empty();
    let aloud = !small && tell_aloud(&said);
    if !aloud {
        // What waited for the answer to be said.
        crate::media::voice(false);
    }
    match how {
        Went::Needs => show(Bar::Needs(text)),
        Went::Failed if !small => show(Bar::Failed(text)),
        Went::Failed | Went::Stopped => show_for(Bar::Failed(text), SHOWN),
        _ => {
            let mut stays = reading(&text);
            if aloud {
                stays = stays.max(crate::speech::length(&text));
            }
            show_for(Bar::Done(text), stays);
        }
    }
}

/// What comes next was said. `held`: holding the button that sent it.
pub fn said(held: bool) {
    let goes_on = asks() || helps();
    state(|s| {
        s.aloud = crate::speech::wants(held, true) || (goes_on && s.aloud);
        s.sent = Some(Instant::now());
    });
}

/// The button is held since then: what it sent is answered out loud. Whether there was something.
pub fn hold(since: Instant) -> bool {
    let its = state(|s| {
        let its = s.sent.is_some_and(|at| at >= since) && !s.aloud;
        s.aloud |= its;
        its
    });
    // It was faster than the finger.
    let done = match bar() {
        Some(Bar::Done(text) | Bar::Needs(text) | Bar::Asks(text)) if its => Some(text),
        _ => None,
    };
    if let Some(text) = done {
        tell_aloud(&text);
    }
    its
}

/// What was heard: a yes or a no to what it asks, or something to do.
/// `lang`: the one that is spoken, when the words do not tell it.
pub fn hear(words: String, paused: bool, assistant: bool, voice: Voice, lang: Option<Lang>) {
    if asks() {
        if let Some(yes) = reply(&words) {
            if paused {
                crate::media::voice(false);
            }
            release();
            answer(yes);
            return;
        }
        drop_all();
    }
    let lang = crate::i18n::of(&words).or(lang);
    state(|s| s.lang = lang);
    take(words, paused, assistant, voice);
}

/// Does what was said, in another thread. `paused`: the voice may have paused what plays.
/// `assistant`: Claude does what is not understood here.
fn take(words: String, paused: bool, assistant: bool, voice: Voice) {
    if helps() {
        if paused {
            crate::media::voice(false);
        }
        correct(words);
        return;
    }
    conversation::begin(&words);
    show(Bar::Doing(words.clone()));
    measure::begin(voice);
    let lang = state(|s| s.lang);
    std::thread::spawn(move || {
        crate::i18n::answer_in(lang);
        let _turn = TURN.lock();
        state(|s| (s.busy, s.stop) = (true, false));
        // «Write an email to…» is not to be written as it is.
        let began = Instant::now();
        if let Some(went) = for_brain(&words, assistant) {
            if paused {
                crate::media::voice(false);
            }
            measure::note(|e| e.by = By::Padlab);
            crate::assistant::cool();
            state(|s| s.busy = false);
            finish(&words, went);
            return;
        }
        let front = crate::switcher::frontmost().map(|(_, bundle)| bundle);
        let literal = !(assistant && composes(&words));
        let plan = if literal {
            plan(&words)
        } else {
            Err(String::new())
        };
        measure::note(|e| {
            e.understand_ms = measure::since(began);
            e.front = front.unwrap_or_default();
            if let Ok(plan) = &plan {
                e.by = By::Padlab;
                e.orders = plan.orders.iter().map(measure::kind).collect();
            }
        });
        // What only the voice paused goes on; an order for the music sees to it.
        let track = |p: &Plan| {
            p.orders
                .iter()
                .any(|o| matches!(o, Order::Track(_) | Order::Player(..)))
        };
        // Done at once, it goes on after the answer.
        let answers = plan.is_ok() && state(|s| s.aloud);
        if paused && !answers && !plan.as_ref().is_ok_and(track) {
            crate::media::voice(false);
        }
        let went = match plan {
            Ok(plan) if plan.orders.iter().any(Order::asks) => {
                let question = question(&plan);
                state(|s| {
                    s.waits = Some(Waits::Plan(Box::new(plan), Instant::now()));
                    s.busy = false;
                });
                crate::assistant::cool();
                tell_aloud(&question);
                show(Bar::Asks(question));
                return;
            }
            Ok(plan) => timed(&plan),
            Err(why) => Err((why, true)),
        };
        // With nothing done yet, Claude can try it.
        let went = match went {
            Err((_, true)) if assistant => {
                measure::note(|e| e.by = By::Claude);
                state(|s| {
                    s.helps = Some(words.clone());
                    (s.hold, s.hand) = (false, false);
                    s.added.clear();
                });
                let went = help(&words);
                state(|s| (s.helps, s.mark) = (None, None));
                went
            }
            // Turned on, it would have been for Claude.
            Err((why, true)) => Err(format!("{why} · {}", t!("orders.hint"))),
            Err((why, false)) => Err(why),
            Ok(done) => Ok((done, Ends::Done)),
        };
        crate::assistant::cool();
        state(|s| s.busy = false);
        end(&words, went);
    });
}

/// Something said while Claude works: it hears it before its next step.
fn correct(words: String) {
    const ENOUGH: &str =
        "para pare detente cancela cancelalo stop basta alto olvidalo dejalo ya no";
    measure::note(|e| e.corrected = true);
    conversation::add(&words);
    show(Bar::Doing(words.clone()));
    let said = crate::arrange::words(&words);
    let stops = !said.is_empty()
        && said.iter().any(|w| {
            crate::arrange::has(
                "para pare detente cancela cancelalo stop basta alto olvidalo",
                w,
            )
        })
        && said.iter().all(|w| crate::arrange::has(ENOUGH, w));
    state(|s| {
        s.stop |= stops;
        s.added.push(words);
        s.hold = false;
    });
}

/// What is only for the brain: «remember that…», «learn to use…».
fn for_brain(text: &str, assistant: bool) -> Option<Result<String, String>> {
    const REMEMBER: [&[&str]; 6] = [
        &["recuerda", "que"],
        &["acuerdate", "que"],
        &["acuerdate", "de", "que"],
        &["remember", "that"],
        &["ten", "en", "cuenta", "que"],
        &["no", "olvides", "que"],
    ];
    const LEARN: [&[&str]; 3] = [
        &["aprende", "a", "usar"],
        &["aprende", "a", "manejar"],
        &["learn", "to", "use"],
    ];
    let words: Vec<&str> = text.split_whitespace().collect();
    let plain: Vec<String> = words
        .iter()
        .map(|w| crate::arrange::words(w).concat())
        .collect();
    let after = |starts: &[&[&str]]| {
        let start = starts
            .iter()
            .find(|s| plain.starts_with(&s.iter().map(ToString::to_string).collect::<Vec<_>>()))?;
        let rest = words[start.len()..].join(" ");
        let rest = rest.trim_end_matches(['.', ',']).to_string();
        (!rest.is_empty()).then_some(rest)
    };
    if let Some(what) = after(&REMEMBER) {
        let mut letters = what.chars();
        let what: String = letters
            .next()
            .map(|c| c.to_uppercase().chain(letters).collect())
            .unwrap_or_default();
        return Some(if crate::brain::remember(crate::brain::About::You, &what) {
            Ok(t!("orders.remembered").into())
        } else {
            Err(t!("orders.not_remembered").into())
        });
    }
    let app = after(&LEARN).filter(|_| assistant)?;
    // «This page» is only known by looking.
    let this = ["esta", "este", "esto", "this"];
    if crate::arrange::words(&app)
        .iter()
        .any(|w| this.contains(&w.as_str()))
    {
        return None;
    }
    crate::brain::learn(&app, None);
    Some(Ok(t!("orders.learning", app = app)))
}

/// Does it, and writes down how long it took.
fn timed(plan: &Plan) -> Result<String, Stuck> {
    let began = Instant::now();
    let asked = || {
        let mut asked = 0;
        measure::note(|e| asked = e.ask_ms);
        asked
    };
    let before = asked();
    let went = follow(plan);
    let waited = asked().saturating_sub(before);
    measure::note(|e| e.do_ms += measure::since(began).saturating_sub(waited));
    went
}

/// Whether it asks for a text to be made up: «write an email to…», «write him that…».
fn composes(words: &str) -> bool {
    let words = crate::arrange::words(words);
    let at = words
        .iter()
        .position(|w| crate::arrange::has("escribe escribele escribeles write", w));
    at.is_some_and(|at| {
        let next = words.get(at + 1).map(String::as_str).unwrap_or_default();
        words[at].starts_with("escribele")
            || crate::arrange::has("un una algo a an something", next)
    })
}

/// Yes, or no, to what it asks.
pub fn answer(yes: bool) {
    if crate::speech::hush() {
        crate::media::voice(false);
    }
    let plan = match state(|s| s.waits.take()) {
        Some(Waits::Plan(plan, since)) if yes => {
            measure::note(|e| e.ask_ms += measure::since(since));
            plan
        }
        Some(Waits::Plan(plan, _)) => {
            measure::left(&plan.words);
            conversation::end(&plan.words, Went::Stopped, t!("orders.left"));
            clear();
            return;
        }
        Some(Waits::Step(tell)) => {
            state(|s| s.bar = None);
            let _ = tell.send(yes);
            crate::pace::wake();
            return;
        }
        _ => {
            clear();
            return;
        }
    };
    show(Bar::Doing(plan.words.clone()));
    let lang = state(|s| s.lang);
    std::thread::spawn(move || {
        crate::i18n::answer_in(lang);
        let _turn = TURN.lock();
        let went = timed(&plan).map_err(|(why, _)| why);
        finish(&plan.words, went);
    });
}

/// Orders, with the apps there are now.
fn plan_of(orders: Vec<Order>) -> Plan {
    let mut apps = crate::switcher::apps();
    let open = apps.len();
    for app in crate::switcher::installed() {
        if !apps.iter().any(|a| a.bundle == app.bundle) {
            apps.push(app);
        }
    }
    Plan {
        words: String::new(),
        orders,
        apps,
        open,
    }
}

/// Whether the window in front, or its menus, call something exactly so.
#[cfg(target_os = "macos")]
fn is_named(phrase: &str) -> bool {
    use crate::touch::{exact, read_menus, read_page};
    const LONG: usize = 8;
    let said = crate::arrange::words(phrase);
    said.len() <= LONG
        && [read_menus(), read_page(false)]
            .iter()
            .flatten()
            .any(|p| exact(&said, &p.things).is_some())
}

#[cfg(not(target_os = "macos"))]
fn is_named(_phrase: &str) -> bool {
    false
}

fn plan(words: &str) -> Result<Plan, String> {
    let mut plan = plan_of(Vec::new());
    let name = |a: &crate::switcher::AppInfo| (crate::arrange::words(&a.name), !a.is_closed());
    let names: Vec<_> = plan.apps.iter().map(name).collect();
    let orders = understand(words, &names).or_else(|word| {
        // The whole phrase can be the name of a command: «Export as PDF».
        if is_named(words) {
            return Ok(vec![Order::Press(crate::arrange::words(words))]);
        }
        Err(match word {
            Some(word) => t!("orders.unknown", word = word, said = words),
            None => t!("orders.unclear", said = words),
        })
    })?;
    for order in orders {
        plan.orders.push(find_tab(order, &plan.apps, plan.open)?);
    }
    plan.words = words.to_string();
    Ok(plan)
}

/// Finds the tab an order is about, before anything is done.
fn find_tab(order: Order, apps: &[crate::switcher::AppInfo], open: usize) -> Result<Order, String> {
    let (tab, closes) = match order {
        Order::Tab(tab) => (tab, false),
        Order::CloseThatTab(tab) => (tab, true),
        order => return Ok(order),
    };
    // An app that has no tabs is what the tab is about: «the Notion tab».
    let holds = |at: usize| {
        let bundle = apps[at].bundle.as_str();
        crate::switcher::is_browser(bundle)
    };
    let named = tab.app.filter(|at| holds(*at));
    let (mut about, opens) = match &tab.which {
        Which::About(about) | Which::But(about) => (about.clone(), false),
        Which::Open(about) => (about.clone(), true),
        Which::Others | Which::All if closes => (Vec::new(), false),
        _ if closes => return Ok(Order::CloseThatTab(tab)),
        _ => return Ok(Order::Tab(tab)),
    };
    if let Some(at) = tab.app.filter(|at| !holds(*at)) {
        about.extend(crate::arrange::words(&apps[at].name));
    }
    let browsers: Vec<_> = match named {
        Some(at) => apps[at..=at].iter().filter(|a| !a.is_closed()).collect(),
        None => apps[..open]
            .iter()
            .filter(|a| crate::switcher::is_browser(&a.bundle))
            // All of them are the ones of the last used.
            .take(if about.is_empty() { 1 } else { usize::MAX })
            .collect(),
    };
    // Each one is asked at the same time; the last used is first.
    let tabs: Vec<Entry> = std::thread::scope(|scope| {
        let asked: Vec<_> = browsers
            .iter()
            .map(|app| scope.spawn(|| crate::switcher::entries(app)))
            .collect();
        let lists = asked.into_iter().filter_map(|a| a.join().ok());
        lists.flatten().collect()
    });
    let none = || t!("orders.no_tab", about = about.join(" "));
    if closes {
        let mut found: Vec<&Entry> = match tab.which {
            Which::Others => tabs.iter().filter(|t| !t.current).collect(),
            Which::All => tabs.iter().collect(),
            // Of the browser that has it, the last used one if several do.
            Which::But(_) => {
                let kept = crate::tabs::all(&about, &tabs);
                let Some(first) = kept.first() else {
                    return Err(none());
                };
                let same = tabs.iter().filter(|t| t.target.pid() == first.target.pid());
                let others: Vec<_> = same.filter(|t| !kept.contains(t)).collect();
                if others.is_empty() {
                    return Err(t!("orders.no_others").into());
                }
                others
            }
            _ => crate::tabs::all(&about, &tabs),
        };
        found.retain(|t| t.kind == crate::switcher::EntryKind::Tab);
        if !tab.many && found.len() > 1 {
            // Just one: the one in front if it fits, or the best.
            let one = found.iter().find(|t| t.current).copied();
            found = one
                .or_else(|| crate::tabs::best(&about, &tabs))
                .into_iter()
                .collect();
        }
        if found.is_empty() {
            return Err(none());
        }
        return Ok(Order::CloseFound(found.into_iter().cloned().collect()));
    }
    if !tab.new
        && let Some(found) = crate::tabs::best(&about, &tabs)
    {
        return Ok(Order::Go(found.target.clone(), found.label.clone()));
    }
    // It is not open: a known site is opened, and in a new tab anything is looked for.
    if let Some(urls) = crate::tabs::sites(&about) {
        let urls = urls.into_iter().map(str::to_string).collect();
        return Ok(Order::Browse(urls, named));
    }
    if opens {
        return Ok(Order::Browse(vec![crate::tabs::search(&about)], named));
    }
    // «Take me to Subscriptions»: something of the page in front.
    #[cfg(target_os = "macos")]
    if let Some(page) = crate::touch::read_page(false)
        && crate::touch::best(&about, &page.things).is_some()
    {
        return Ok(Order::Press(about));
    }
    Err(none())
}

fn short(title: &str) -> String {
    let mut short: String = title.chars().take(32).collect();
    if short.len() < title.len() {
        short.push('…');
    }
    short
}

fn question(plan: &Plan) -> String {
    let mut parts = Vec::new();
    for order in plan.orders.iter().filter(|o| o.asks()) {
        if let Order::CloseFound(tabs) = order {
            const SHOWN: usize = 3;
            let titles = tabs.iter().take(SHOWN).map(|t| short(&t.label));
            let mut titles = titles.collect::<Vec<_>>().join(", ");
            if tabs.len() > SHOWN {
                titles.push('…');
            }
            parts.push(t!("orders.ask_tabs", count = tabs.len(), titles = titles));
            continue;
        }
        let (Order::Quit(who) | Order::CloseWindow(who)) = order else {
            continue;
        };
        let names: Vec<_> = apps_of(plan, who)
            .iter()
            .map(|at| plan.apps[*at].name.as_str())
            .collect();
        let names = names.join(", ");
        parts.push(if matches!(order, Order::Quit(_)) {
            t!("orders.ask_quit", apps = names)
        } else {
            t!("orders.ask_windows", apps = names)
        });
    }
    parts.join(" ")
}

/// The places of the open apps an order is for; the ones it names, even closed.
fn apps_of(plan: &Plan, who: &Target) -> Vec<usize> {
    const FINDER: &str = "com.apple.finder";
    if !who.many() || !(who.everything || who.rest) {
        return who.apps.iter().map(|(at, _)| *at).collect();
    }
    let front = crate::switcher::frontmost().map(|(pid, _)| pid);
    (0..plan.open)
        .filter(|at| {
            let app = &plan.apps[*at];
            let kept = if who.rest && who.but.is_empty() {
                Some(app.pid) == front
            } else {
                who.but.contains(at)
            };
            !kept && app.bundle != FINDER
        })
        .collect()
}

/// Why it could not be done, and whether nothing was done yet.
type Stuck = (String, bool);

#[cfg(not(target_os = "macos"))]
fn follow(_plan: &Plan) -> Result<String, Stuck> {
    Err((t!("orders.only_mac").into(), false))
}

#[cfg(not(target_os = "macos"))]
fn help(_words: &str) -> Result<(String, Ends), String> {
    Err(t!("orders.only_mac").into())
}

/// Does the orders one by one, and stops at the first one that cannot be done.
#[cfg(target_os = "macos")]
fn follow(plan: &Plan) -> Result<String, Stuck> {
    if !crate::controller::accessibility_granted() {
        return Err((t!("orders.no_permission").into(), false));
    }
    let mut done = Vec::new();
    for order in &plan.orders {
        match mac::one(plan, order, !done.is_empty()) {
            Ok(text) => done.push(text),
            Err(why) if done.is_empty() => return Err((why, true)),
            Err(why) => return Err((format!("{} · {why}", done.join(" · ")), false)),
        }
    }
    Ok(done.join(" · "))
}

#[cfg(target_os = "macos")]
use mac::help;

#[cfg(target_os = "macos")]
mod mac {
    use std::thread::sleep;

    use super::{ASKED, Bar, confirm, find_tab, press_all, show};
    use super::{
        Act, Duration, Order, Plan, Side, Tab, Target as Who, Track, Volume, Which, apps_of, state,
    };
    use super::{Entry, short};
    use crate::arrange;
    use crate::assistant::{self, Ends, How, Scene, Step};
    use crate::conversation::{self, How as Went};
    use crate::keymap::Mod;
    use crate::measure::{self, Look};
    use crate::switcher::mac::{Window, hide};
    use crate::switcher::{self, AppInfo, Choice, Target};
    use crate::system::Deed;
    use crate::touch::{self, Page};
    use std::time::Instant;

    /// `after`: something was done just before, and may still be loading.
    pub fn one(plan: &Plan, order: &Order, after: bool) -> Result<String, String> {
        let name = |at: usize| plan.apps[at].name.as_str();
        match order {
            Order::Place(wish) => arrange::do_it(wish, &plan.apps, plan.open),
            Order::Open(apps) => {
                for at in apps {
                    switcher::open(&plan.apps[*at].path)?;
                }
                let names: Vec<_> = apps.iter().map(|at| name(*at)).collect();
                Ok(t!("orders.opened", app = names.join(", ")))
            }
            Order::Show(at) => {
                let app = &plan.apps[*at];
                if app.is_closed() {
                    switcher::open(&app.path)?;
                } else {
                    hide(app.pid, false);
                    // One that only has windows in the Dock would show nothing.
                    let windows = Window::of(app.pid);
                    if let Some(last) = windows.first()
                        && windows.iter().all(Window::is_minimized)
                    {
                        last.show();
                    }
                    switcher::activate(app.pid)?;
                }
                Ok(t!("orders.shown", app = app.name))
            }
            Order::Minimize(who) => {
                let list = windows(plan, who, false)?;
                each(&list, |w| {
                    if w.is_full() {
                        arrange::leave_full(w);
                    }
                    w.minimize()
                })?;
                Ok(t!("orders.minimized", app = names(plan, who)))
            }
            Order::Restore(who) => {
                for at in chosen(plan, who)? {
                    hide(open(&plan.apps[at])?.pid, false);
                }
                // With none in the Dock, it was only hidden or behind.
                for window in windows(plan, who, true).unwrap_or_default() {
                    window.show();
                    window.raise();
                }
                if let [(at, _)] = who.apps.as_slice() {
                    switcher::activate(plan.apps[*at].pid)?;
                }
                Ok(t!("orders.restored", app = names(plan, who)))
            }
            Order::CloseWindow(who) => {
                each(&windows(plan, who, false)?, Window::close)?;
                Ok(t!("orders.window_closed", app = names(plan, who)))
            }
            Order::Quit(who) => {
                let mut quit = Vec::new();
                for at in chosen(plan, who)? {
                    let app = &plan.apps[at];
                    // One with a window on the other screen stays.
                    let there = |side| {
                        arrange::seen(app)
                            .iter()
                            .any(|w| arrange::side_of(w) == side)
                    };
                    if who
                        .on
                        .is_some_and(|side| who.apps.is_empty() && !there(side))
                    {
                        continue;
                    }
                    switcher::close(&Choice::App(open(app)?.pid))?;
                    quit.push(app);
                }
                // It may ask to save.
                let gone = || quit.iter().all(|a| !switcher::running(a.pid));
                for _ in 0..15 {
                    if gone() {
                        break;
                    }
                    sleep(Duration::from_millis(200));
                }
                let left = quit.iter().filter(|a| switcher::running(a.pid));
                let left: Vec<_> = left.map(|a| a.name.as_str()).collect();
                if left.is_empty() {
                    Ok(t!("orders.quit", app = names(plan, who)))
                } else {
                    Ok(t!("orders.quitting", app = left.join(", ")))
                }
            }
            Order::Hide(who) => {
                for at in chosen(plan, who)? {
                    hide(open(&plan.apps[at])?.pid, true);
                }
                Ok(t!("orders.hidden", app = names(plan, who)))
            }
            Order::Volume(volume) => loudness(*volume),
            Order::TvVolume(by) => {
                if !crate::tv::is_on() {
                    return Err(t!("orders.tv_off").into());
                }
                crate::tv::run(crate::tv::Command::Volume(*by));
                Ok(t!("orders.tv_volume").into())
            }
            Order::Press(about) => press_named(about, after),
            Order::Point(about, how) => {
                let (page, at) = look(after, |page| touch::best(about, &page.things))
                    .ok_or_else(|| t!("orders.not_in_page", about = about.join(" ")))?;
                let (x, y) = page.middle(at).ok_or_else(|| t!("orders.no_longer"))?;
                mouse(x, y, *how);
                Ok(t!("orders.pressed", name = short(&page.things[at].label)))
            }
            Order::Do(at) => does(*at),
            Order::Chord(key, mods) => {
                press(key, mods);
                sleep(Duration::from_millis(150));
                Ok(t!("orders.key_pressed").into())
            }
            Order::Settings(pane) => {
                crate::system::open_settings(pane)?;
                Ok(t!("orders.settings").into())
            }
            Order::File(wanted) => crate::system::open_file(wanted),
            Order::Shortcut(about) => crate::system::run_shortcut(about),
            Order::Title(count) => {
                let (page, at) = look(after, |page| touch::titled(&page.things, *count))
                    .ok_or_else(|| t!("orders.not_in_page", about = count))?;
                press_thing(&page, at)
            }
            Order::Key(key) => {
                press(key, &[]);
                Ok(t!("orders.key_pressed").into())
            }
            Order::Type { text, enter } => {
                let page = touch::read_page(false);
                if page.is_some_and(|p| p.writes_a_secret()) {
                    return Err(t!("orders.no_passwords").into());
                }
                press_all(vec![Act::Text {
                    text: text.clone(),
                    enter: *enter,
                }]);
                Ok(t!("orders.typed").into())
            }
            // The player of the page in front, which may not have played yet.
            Order::Track(Track::Play) if in_browser() && press_play(after) => {
                crate::media::forget();
                Ok(t!("orders.playing").into())
            }
            Order::Player(track, about) => player(plan, *track, about),
            Order::Track(Track::Pause) => {
                // What a page plays without telling macOS has its own button.
                let paused = crate::media::track(Track::Pause) || (in_browser() && press_pause());
                paused
                    .then(|| t!("orders.paused").into())
                    .ok_or_else(|| t!("orders.nothing_plays").into())
            }
            Order::Track(track) => {
                let done = match track {
                    Track::Pause => t!("orders.paused"),
                    Track::Play => t!("orders.playing"),
                    Track::Next => t!("orders.next"),
                    Track::Previous => t!("orders.previous"),
                };
                let there = crate::media::track(*track);
                there
                    .then(|| done.into())
                    .ok_or_else(|| t!("orders.nothing_plays").into())
            }
            Order::Shoot { window } => {
                // The bar would be in it.
                state(|s| s.bar = None);
                crate::pace::wake();
                sleep(Duration::from_millis(400));
                let source = if *window {
                    crate::shot::Source::Window
                } else {
                    crate::shot::Source::Screen
                };
                let shot = crate::shot::take(source)?;
                crate::clipboard::copy_image(&shot.file);
                Ok(t!("orders.shot").into())
            }
            Order::Lock => {
                press("q", &[Mod::Ctrl, Mod::Primary]);
                Ok(t!("orders.locked").into())
            }
            Order::Go(target, title) => {
                switcher::go(target)?;
                Ok(t!("orders.tab_shown", title = short(title)))
            }
            Order::CloseFound(tabs) => close_tabs(plan, tabs),
            Order::Seek(words) => {
                let private = front_is_private(None);
                let page = (in_browser() && !private)
                    .then(|| touch::read_page(false))
                    .flatten();
                let field = page.as_ref().and_then(|p| {
                    let at = p.things.iter().position(touch::Thing::is_page_search)?;
                    (p.focus(at) || p.press(at)).then_some(())
                });
                if field.is_none() {
                    let url = crate::tabs::search(words);
                    let bundle = browser(plan).map(|a| a.bundle.as_str());
                    switcher::mac::browse(&url, bundle)?;
                    return Ok(t!("orders.browsed").into());
                }
                sleep(Duration::from_millis(120));
                if page.is_some_and(|p| p.writes_a_secret()) {
                    return Err(t!("orders.no_passwords").into());
                }
                let all = Act::Key {
                    key: "a".into(),
                    mods: vec![Mod::Primary],
                };
                let text = Act::Text {
                    text: words.join(" "),
                    enter: true,
                };
                press_all(vec![all, text]);
                Ok(t!("orders.sought").into())
            }
            Order::Browse(urls, app) => {
                let bundle = match app {
                    Some(at) => Some(plan.apps[*at].bundle.as_str()),
                    None => browser(plan).map(|a| a.bundle.as_str()),
                };
                for url in urls {
                    switcher::mac::browse(url, bundle)?;
                }
                Ok(t!("orders.browsed").into())
            }
            Order::Merge(list) => {
                let who = Who {
                    apps: list.iter().map(|at| (*at, false)).collect(),
                    ..Who::default()
                };
                for at in chosen(plan, &who)? {
                    switcher::mac::merge_windows(open(&plan.apps[at])?)?;
                }
                Ok(t!("orders.merged", app = names(plan, &who)))
            }
            Order::Tab(tab) => step(plan, tab, false),
            Order::CloseThatTab(tab) => step(plan, tab, true),
            Order::CloseTab => {
                press("w", &[Mod::Primary]);
                Ok(t!("orders.tab_closed").into())
            }
        }
    }

    /// The browser in front, or the last one used.
    fn browser(plan: &Plan) -> Option<&AppInfo> {
        let front = switcher::frontmost().map(|(pid, _)| pid);
        let open = plan.apps[..plan.open].iter();
        let list: Vec<_> = open.filter(|a| switcher::is_browser(&a.bundle)).collect();
        let first = list.iter().find(|a| Some(a.pid) == front);
        first.or_else(|| list.first()).copied()
    }

    /// Closes tabs where they are now: they may have moved since they were found.
    fn close_tabs(plan: &Plan, tabs: &[Entry]) -> Result<String, String> {
        let place = |t: &Entry| match &t.target {
            Target::Tab { window, tab, .. } => (*window, *tab),
            _ => (0, 0),
        };
        let mut closed = 0;
        for app in &plan.apps[..plan.open] {
            let wanted = tabs.iter().filter(|t| t.target.pid() == app.pid);
            let mut wanted: Vec<_> = wanted.collect();
            if wanted.is_empty() {
                continue;
            }
            let mut now = switcher::entries(app);
            // The same place and title first, then the same title.
            now.retain(|t| {
                let same = |w: &&Entry| w.label == t.label && w.detail == t.detail;
                let here = |w: &&Entry| same(w) && place(w) == place(t);
                let found = wanted.iter().position(here);
                let found = found.or_else(|| wanted.iter().position(same));
                found.map(|at| wanted.remove(at)).is_some()
            });
            // From the last one, so the others keep their place.
            now.sort_by_key(|t| std::cmp::Reverse(place(t)));
            for tab in &now {
                switcher::mac::close_tab(&tab.target)?;
                closed += 1;
            }
        }
        match (closed, tabs) {
            (0, _) => Err(t!("orders.no_such_tab").into()),
            (_, [one]) => Ok(t!("orders.that_tab_closed", title = short(&one.label))),
            _ => Ok(t!("orders.tabs_closed", count = closed)),
        }
    }

    /// The next tab, the third one, a new one: of the browser named, the one in front or the last
    /// one used.
    fn step(plan: &Plan, tab: &Tab, closes: bool) -> Result<String, String> {
        let app = match tab.app {
            Some(at) => Some(open(&plan.apps[at])?),
            None => browser(plan),
        };
        let app = app.ok_or_else(|| t!("orders.no_browser").to_string())?;
        let shift = [Mod::Primary, Mod::Shift];
        let key: Option<(&str, &[Mod], &str)> = match tab.which {
            Which::New => Some(("t", &shift[..1], t!("orders.tab_new"))),
            Which::Closed => Some(("t", &shift, t!("orders.tab_reopened"))),
            Which::Reload => Some(("r", &shift[..1], t!("orders.reloaded"))),
            Which::Back => Some(("left", &shift[..1], t!("orders.went_back"))),
            _ => None,
        };
        if let Some((key, mods, done)) = key {
            switcher::activate(app.pid)?;
            press(key, mods);
            return Ok(done.into());
        }
        let tabs = switcher::entries(app);
        let first = tabs.iter().filter(|t| match &t.target {
            Target::Tab { window, .. } => *window == 1,
            _ => false,
        });
        let first: Vec<_> = first.collect();
        let count = first.len();
        let now = first.iter().position(|t| t.current).unwrap_or(0);
        let at = match tab.which {
            Which::Next if count > 0 => (now + 1) % count,
            Which::Previous if count > 0 => (now + count - 1) % count,
            Which::At(n) => n - 1,
            _ => count.wrapping_sub(1),
        };
        let found = first.get(at);
        let found = found.ok_or_else(|| t!("orders.no_such_tab").to_string())?;
        if closes {
            switcher::mac::close_tab(&found.target)?;
            return Ok(t!("orders.that_tab_closed", title = short(&found.label)));
        }
        switcher::go(&found.target)?;
        Ok(t!("orders.tab_shown", title = short(&found.label)))
    }

    fn in_browser() -> bool {
        switcher::frontmost().is_some_and(|(_, bundle)| switcher::is_browser(&bundle))
    }

    /// Looks for something in the window in front, what is in sight first. Right after something
    /// else was done it waits for it to load.
    fn look(after: bool, find: impl Fn(&Page) -> Option<usize>) -> Option<(Page, usize)> {
        let tries = if after { 12 } else { 2 };
        for turn in 0..tries {
            for all in [false, true] {
                if let Some(page) = touch::read_page(all)
                    && let Some(at) = find(&page)
                {
                    return Some((page, at));
                }
            }
            if state(|s| s.stop) {
                return None;
            }
            // The first time a browser is asked, it still has to build what it holds.
            sleep(Duration::from_millis(if turn == 0 { 300 } else { 500 }));
        }
        None
    }

    /// What is called so in the window, or a command of its menus.
    fn named(about: &[String], after: bool) -> Option<(Page, usize)> {
        let menus = || {
            let menus = touch::read_menus()?;
            let at =
                touch::exact(about, &menus.things).or_else(|| touch::best(about, &menus.things))?;
            Some((menus, at))
        };
        // The exact name of a command goes before something alike in the page.
        let exact = || {
            let menus = touch::read_menus()?;
            let at = touch::exact(about, &menus.things)?;
            Some((menus, at))
        };
        let find = |page: &Page| {
            touch::exact(about, &page.things).or_else(|| touch::best(about, &page.things))
        };
        exact().or_else(|| look(after, find)).or_else(menus)
    }

    /// The mouse, at a point of the screen.
    fn mouse(x: f64, y: f64, how: How) {
        use crate::keymap::Click;
        crate::jump::warp(x, y);
        sleep(Duration::from_millis(40));
        let click = |button| Act::Click { button };
        press_all(match how {
            How::Click => vec![click(Click::Left)],
            How::Double => vec![click(Click::Left), click(Click::Left)],
            How::Right => vec![click(Click::Right)],
            How::Move => Vec::new(),
        });
    }

    /// Does what the Mac does whatever is in front.
    fn does(at: usize) -> Result<String, String> {
        let (ways, deed) = crate::system::DEEDS[at];
        match deed {
            Deed::Keys(key, mods) => {
                press(key, mods);
                Ok(t!("orders.key_pressed").into())
            }
            Deed::Asks(_) => {
                let name = ways.split('|').next().unwrap_or_default();
                if !confirm(t!("orders.ask_deed", name = name)) {
                    return Err(t!("orders.left").into());
                }
                crate::system::does(deed)
            }
            _ => crate::system::does(deed),
        }
    }

    fn press_named(about: &[String], after: bool) -> Result<String, String> {
        let (page, at) =
            named(about, after).ok_or_else(|| t!("orders.not_in_page", about = about.join(" ")))?;
        press_thing(&page, at)
    }

    /// Presses it, after a yes when it cannot be undone.
    fn press_thing(page: &Page, at: usize) -> Result<String, String> {
        let thing = page.things.get(at);
        let thing = thing.ok_or_else(|| t!("orders.no_longer").to_string())?;
        let name = short(&thing.label);
        if thing.only_sends() {
            sure_to_send(t!("orders.ask_press", name = name))?;
        } else if thing.is_serious() {
            sure(t!("orders.ask_press", name = name))?;
        }
        if !page.press(at) {
            let (x, y) = page
                .middle(at)
                .ok_or_else(|| t!("orders.refused_press", name = name))?;
            crate::jump::warp(x, y);
            press_all(vec![Act::Click {
                button: crate::keymap::Click::Left,
            }]);
        }
        Ok(t!("orders.pressed", name = name))
    }

    /// The button of the page's player that says one of these.
    fn player_button(page: &Page, names: &str) -> Option<usize> {
        page.things.iter().position(|t| {
            let words = arrange::words(&t.label);
            t.kind == touch::Kind::Button
                && words.len() <= 4
                && words.iter().any(|w| arrange::has(names, w))
                && !words
                    .iter()
                    .any(|w| arrange::has("lista playlist list all todo", w))
        })
    }

    const PLAYS: &str = "play reproducir reproduccion";
    const PAUSES: &str = "pausa pausar pause";

    /// Leaves the player of the page playing. It says «pause» when it already does.
    fn press_play(after: bool) -> bool {
        let found = look(after, |page| {
            player_button(page, PAUSES).or_else(|| player_button(page, PLAYS))
        });
        found.is_some_and(|(page, at)| player_button(&page, PAUSES).is_some() || page.press(at))
    }

    /// Leaves it paused; it says «play» when it already is.
    fn press_pause() -> bool {
        let found = look(false, |page| {
            player_button(page, PAUSES).or_else(|| player_button(page, PLAYS))
        });
        found.is_some_and(|(page, at)| player_button(&page, PAUSES).is_none() || page.press(at))
    }

    /// The player of a site: «pause YouTube», «play the Netflix one».
    fn player(plan: &Plan, track: Track, about: &[String]) -> Result<String, String> {
        let done = match track {
            Track::Pause => t!("orders.paused"),
            Track::Play => t!("orders.playing"),
            Track::Next => t!("orders.next"),
            Track::Previous => t!("orders.previous"),
        };
        // What plays is in a browser, or the voice had just paused it: it is there already.
        let browser = crate::media::player_app().is_some_and(|b| switcher::is_browser(&b));
        if browser && track != Track::Play && crate::media::track(track) {
            return Ok(done.into());
        }
        let wanted = Order::Tab(Tab::of(Which::About(about.to_vec())));
        match find_tab(wanted, &plan.apps, plan.open)? {
            Order::Go(target, _) => switcher::go(&target)?,
            order @ Order::Browse(..) if track == Track::Play => {
                one(plan, &order, false)?;
            }
            _ => return Err(t!("orders.no_tab", about = about.join(" "))),
        }
        sleep(Duration::from_millis(250));
        let went = match track {
            Track::Pause => press_pause(),
            Track::Play => press_play(true),
            Track::Next | Track::Previous => crate::media::track(track),
        };
        if went && track == Track::Play {
            crate::media::forget();
        }
        went.then(|| done.into())
            .ok_or_else(|| t!("orders.nothing_plays").into())
    }

    /// Whether what is in front is something nobody may look at.
    fn front_is_private(tabs: Option<&[Entry]>) -> bool {
        let Some((pid, bundle)) = switcher::frontmost() else {
            return false;
        };
        let apps = switcher::apps();
        let app = apps.iter().find(|a| a.pid == pid);
        if app.is_some_and(|a| crate::brain::is_private(&a.name)) {
            return true;
        }
        let private = |t: &Entry| crate::brain::is_private(&format!("{} {}", t.label, t.detail));
        let here = |t: &&Entry| t.current && t.target.pid() == pid;
        switcher::is_browser(&bundle)
            && match (tabs, app) {
                (Some(tabs), _) => tabs.iter().filter(here).any(private),
                (None, Some(app)) => switcher::entries(app).iter().filter(here).any(private),
                (None, None) => false,
            }
    }

    /// What the window shows, in a number that changes with it.
    fn look_of() -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        if let Some(page) = touch::read_page(false) {
            page.title.hash(&mut hasher);
            for thing in &page.things {
                thing.label.hash(&mut hasher);
            }
        }
        hasher.finish()
    }

    /// Waits until the window is still, `patience` at most for it to begin to change.
    fn settle(before: u64, patience: Duration) {
        const MOST: Duration = Duration::from_secs(4);
        const EACH: Duration = Duration::from_millis(120);
        let since = Instant::now();
        let mut last = before;
        while since.elapsed() < MOST && !state(|s| s.stop) {
            sleep(EACH);
            let now = look_of();
            if now == last && (now != before || since.elapsed() >= patience) {
                return;
            }
            last = now;
        }
    }

    /// How long a step may take to be seen.
    fn patience(step: &Step) -> Duration {
        Duration::from_millis(match step {
            Step::Open(_) => 2500,
            Step::Tab(_) | Step::Order(_) | Step::Type { enter: true, .. } => 1000,
            Step::Press(..) | Step::Key { .. } | Step::Menu(_) | Step::Point { .. } => 700,
            _ => 0,
        })
    }

    /// What you said while it worked, once you finish.
    fn corrected() -> Option<String> {
        const TALKING: Duration = Duration::from_secs(60);
        let since = Instant::now();
        while state(|s| s.hold && !s.stop) && since.elapsed() < TALKING {
            sleep(Duration::from_millis(40));
        }
        let added = state(|s| {
            s.hold = false;
            std::mem::take(&mut s.added)
        });
        (!added.is_empty()).then(|| {
            format!(
                "The person says now, while you work: «{}». The steps that were left are not done.",
                added.join(". ")
            )
        })
    }

    /// Before each step: whether something changed what has to be done.
    fn interrupted() -> Result<Option<String>, String> {
        if let Some(words) = corrected() {
            return Ok(Some(words));
        }
        if state(|s| s.stop) {
            return Err(t!("orders.stopped").into());
        }
        if state(|s| std::mem::take(&mut s.hand)) {
            if !confirm(t!("orders.go_on").into()) {
                return match corrected() {
                    Some(words) => Ok(Some(words)),
                    None => Err(t!("orders.stopped").into()),
                };
            }
            return Ok(Some(
                "The person used the mouse for a moment, and wants you to go on. The steps that \
                 were left are not done."
                    .into(),
            ));
        }
        Ok(None)
    }

    /// What a step does, in a few words.
    fn telling(step: &Step, seen: &Seen) -> Option<String> {
        let label = |page: Option<&Page>, at: usize| {
            let label = short(&page?.things.get(at)?.label);
            (!label.is_empty()).then_some(label)
        };
        Some(match step {
            Step::Order(text) => text.clone(),
            Step::Tab(at) => t!("orders.does_tab", name = short(&seen.tabs.get(*at)?.label)),
            Step::Open(url) => {
                let host = url.split('/').nth(2)?;
                t!("orders.does_open", name = host.trim_start_matches("www."))
            }
            Step::Menu(at) => t!("orders.does_press", name = label(seen.menus, *at)?),
            Step::Press(at, _) => t!("orders.does_press", name = label(seen.page, *at)?),
            Step::Point { what, .. } if !what.is_empty() => {
                t!("orders.does_press", name = short(what))
            }
            Step::Type { at, .. } => t!("orders.does_type", name = label(seen.page, *at)?),
            Step::Insert(_) => t!("orders.does_write").into(),
            Step::Look => t!("orders.does_look").into(),
            _ => return None,
        })
    }

    /// What Claude chooses, one look at the screen after another.
    pub fn help(words: &str) -> Result<(String, Ends), String> {
        if !crate::controller::accessibility_granted() {
            return Err(t!("orders.no_permission").into());
        }
        let mind = assistant::mind();
        let mut mind = mind.ok_or_else(|| t!("orders.no_claude").to_string())?;
        let went = work(&mut mind, words);
        assistant::rest(mind);
        went
    }

    /// What was done before this phrase, that this Claude does not know of yet.
    fn earlier(since: Option<Instant>) -> String {
        const RECENT: Duration = Duration::from_secs(2 * 3600);
        const TOLD: usize = 6;
        let now = chrono::Utc::now().timestamp_millis();
        let ago = |by: Duration| now - i64::try_from(by.as_millis()).unwrap_or(i64::MAX);
        let recent = ago(RECENT);
        let since = since.map(|s| ago(s.elapsed()) + 1000);
        let mut before = String::new();
        let list = conversation::before(TOLD).into_iter().enumerate();
        let new = list.filter(|(at, turn)| {
            // What it asked you waits for as long as it takes.
            let waits = *at == 0 && turn.how == Went::Needs;
            (turn.ended > recent || waits) && since.is_none_or(|since| turn.ended > since)
        });
        let list: Vec<_> = new.map(|(_, turn)| turn).collect();
        for turn in list.into_iter().rev() {
            let steps = turn.steps();
            let did = if turn.how == Went::Done || steps.is_empty() {
                String::new()
            } else {
                format!(" (it was left there, after: {})", steps.join(", "))
            };
            before.push_str(&format!(
                "Earlier the person said «{}»: {}{did}\n",
                turn.words(),
                turn.answer
            ));
        }
        before
    }

    fn work(mind: &mut assistant::Mind, words: &str) -> Result<(String, Ends), String> {
        let stopped = || state(|s| s.stop);
        let gone = || t!("orders.no_claude").to_string();
        let known = crate::brain::told();
        let before = earlier(mind.used);
        let mut told = format!("{known}{before}The person says now: «{words}»");
        let mut last = String::new();
        // How it leaves it, once it ends by itself.
        let mut ends = None;
        let shortcuts = crate::system::shortcuts();
        // The skill, of what is in front, that was told.
        let mut ruled = None;
        // What was done, to go on with it in a new conversation when this one is too long.
        let mut log: Vec<String> = Vec::new();
        let mut rut = assistant::Rut::default();
        // It asked to look at the window.
        let mut looks = false;
        loop {
            if stopped() {
                return Err(t!("orders.stopped").into());
            }
            let began = Instant::now();
            let mut apps = switcher::apps();
            // A test only tells about its own browser.
            apps.retain(|a| !cfg!(test) || a.bundle == "com.brave.Browser");
            let front = switcher::frontmost().map(|(pid, _)| pid);
            let name = |pid| {
                apps.iter()
                    .find(|a| Some(a.pid) == pid)
                    .map(|a| a.name.as_str())
            };
            let mut tabs = Vec::new();
            for app in apps.iter().filter(|a| switcher::is_browser(&a.bundle)) {
                let list = switcher::entries(app).into_iter();
                tabs.extend(list.filter(|e| matches!(e.target, Target::Tab { .. })));
            }
            let private = front_is_private(Some(&tabs));
            tabs.retain(|t| !crate::brain::is_private(&format!("{} {}", t.label, t.detail)));
            let open = !private && (!cfg!(test) || name(front).is_some());
            let page = open.then(read_all).flatten();
            let menus = open.then(touch::read_menus).flatten();
            let writing = page.as_ref().and_then(Page::writing);
            let picture = (std::mem::take(&mut looks) && !private).then(crate::shot::look);
            let picture = match picture {
                Some(Ok(picture)) => Some(picture),
                Some(Err(why)) => {
                    told.push_str(&format!(" There is no picture: {why}"));
                    None
                }
                None => None,
            };
            if private {
                told.push_str(
                    "\nWhat is in front is private: you cannot see it nor do anything in it. \
                     Say so if the phrase is about it.",
                );
            }
            if mind.is_heavy()
                && let Some(fresh) = assistant::Mind::start()
            {
                *mind = fresh;
                ruled = None;
                told = format!(
                    "{known}You are in the middle of something the person asked for: «{words}». What \
                     you did, in order:\n{}\n{told}",
                    log.join("\n")
                );
            }
            let here = tabs
                .iter()
                .find(|t| t.current && Some(t.target.pid()) == front);
            let site = here.map(|t| t.detail.as_str());
            let skill = name(front).filter(|_| !private);
            let skill = skill.and_then(|app| crate::brain::in_front(app, site));
            if skill.as_ref().map(|s| &s.id) != ruled.as_ref() {
                ruled = skill.as_ref().map(|s| s.id.clone());
                if let Some(s) = &skill {
                    let how = if s.window.is_empty() {
                        &s.guide
                    } else {
                        &s.window
                    };
                    told.push_str(&format!("\nHow «{}» is used: {how} {}", s.name(), s.rules));
                }
            }
            let scene = Scene {
                front: name(front).unwrap_or("Finder"),
                open: apps.iter().map(|a| a.name.as_str()).collect(),
                tabs: tabs
                    .iter()
                    .enumerate()
                    .map(|(at, t)| (at, format!("{} ({})", t.label, t.detail)))
                    .collect(),
                title: page.as_ref().map(|p| p.title.as_str()).unwrap_or_default(),
                things: page
                    .as_ref()
                    .map(|p| p.things.as_slice())
                    .unwrap_or_default(),
                menus: menus
                    .as_ref()
                    .map(|p| p.things.as_slice())
                    .unwrap_or_default(),
                writing: writing
                    .as_ref()
                    .map(|w| (w.text.as_str(), w.chosen.as_str())),
                shortcuts: &shortcuts,
            };
            let seen = Seen {
                page: page.as_ref(),
                menus: menus.as_ref(),
                tabs: &tabs,
                front,
                private,
                skill: skill.as_ref(),
                place: here.map(|t| format!("«{}» at {}", t.label, t.detail)),
                written: writing.as_ref().map(|w| w.text.as_str()),
                picture: picture.as_ref().map(|(_, size)| *size),
            };
            let mut text = format!("{}\n{told}", scene.text());
            if let Some((_, (wide, high))) = &picture {
                text.push_str(&format!("\nThe picture is of the window, {wide}x{high}."));
            }
            let data = picture.as_ref().map(|(data, _)| data.as_str());
            let mut look = Look {
                read_ms: measure::since(began),
                things: scene.things.len(),
                picture: data.is_some(),
                ..Look::default()
            };
            let asked = Instant::now();
            let halted = || state(|s| s.stop);
            let answer = mind.answer(&text, data, &halted);
            look.claude_ms = measure::since(asked);
            if let Some(answer) = &answer {
                (look.tokens_in, look.tokens_out) = answer.tokens;
                look.steps = answer.steps.iter().map(measure::kind).collect();
            }
            let waited = |e: &measure::Entry| e.ask_ms;
            let mut before = 0;
            measure::note(|e| {
                before = waited(e);
                e.looks.push(look);
            });
            if stopped() {
                return Err(t!("orders.stopped").into());
            }
            let answer = answer.ok_or_else(gone)?;
            if !answer.say.is_empty() {
                last.clone_from(&answer.say);
            }
            let nothing = answer.steps.is_empty();
            told = String::from("Done. This is the window now; go on with the same phrase.");
            let did = Instant::now();
            // It has to look again: a step failed, or something else was said.
            let mut anew = false;
            let patience = answer.steps.iter().map(patience).max().unwrap_or_default();
            let shown = if answer.more && !private {
                look_of()
            } else {
                0
            };
            if !nothing && rut.again(format!("{:?}", answer.steps), shown) {
                break;
            }
            let last_words = interrupted()?;
            if let Some(words) = last_words {
                rut = assistant::Rut::default();
                (told, anew) = (words, true);
            } else {
                for step in answer.steps {
                    if let Some(words) = interrupted()? {
                        (told, anew) = (words, true);
                        break;
                    }
                    looks |= step == Step::Look;
                    if let Some(text) = telling(&step, &seen) {
                        conversation::did(&text);
                        log.push(match &step {
                            Step::Type { text: wrote, .. } => {
                                format!("- {text}: «{}»", short(wrote))
                            }
                            _ => format!("- {text}"),
                        });
                        show(Bar::Doing(text));
                    }
                    if let Step::Press(at, _) | Step::Type { at, .. } = &step {
                        let frame = seen.page.and_then(|p| p.frame_of(*at));
                        state(|s| s.mark = frame.map(|f| (f, Instant::now())));
                        crate::pace::wake();
                    }
                    if let Err(why) = take(step, &seen) {
                        if why == t!("orders.left") {
                            // «No», or X to say something else instead.
                            let Some(words) = corrected() else {
                                return Err(why);
                            };
                            (told, anew) = (words, true);
                            break;
                        }
                        told = format!("A step failed, and the ones after it were not done: {why}");
                        anew = true;
                        break;
                    }
                }
            }
            // Said while the last step was being done.
            if let Some(words) = interrupted()? {
                (told, anew) = (words, true);
            }
            measure::note(|e| {
                let asked = waited(e).saturating_sub(before);
                if let Some(look) = e.looks.last_mut() {
                    look.do_ms = measure::since(did).saturating_sub(asked);
                }
            });
            if anew {
                log.push(format!("- {told}"));
            } else if !answer.say.is_empty() {
                log.push(format!("- You said: {}", answer.say));
            }
            if !anew && ((!answer.more && !looks) || nothing) {
                ends = Some(answer.ends);
                break;
            }
            if !answer.say.is_empty() && !anew {
                show(Bar::Doing(answer.say));
            }
            if private {
                sleep(Duration::from_millis(600));
            } else if answer.more {
                settle(shown, patience);
            }
        }
        let Some(ends) = ends else {
            return Err(t!("orders.stuck", said = last).trim().to_string());
        };
        if last.is_empty() {
            last = match ends {
                Ends::Done => t!("orders.done"),
                Ends::Asks | Ends::Short => t!("orders.unclear_end"),
            }
            .into();
        }
        Ok((last, ends))
    }

    /// All the page if it is short; if not, what is in sight.
    fn read_all() -> Option<Page> {
        const SHORT: usize = 160;
        let all = touch::read_page(true)?;
        if all.things.len() <= 3 && in_browser() {
            // It is still building what it holds.
            sleep(Duration::from_millis(600));
            return touch::read_page(true);
        }
        if all.things.len() <= SHORT {
            return Some(all);
        }
        touch::read_page(false)
    }

    /// What Claude was shown when it answered.
    struct Seen<'a> {
        page: Option<&'a Page>,
        menus: Option<&'a Page>,
        tabs: &'a [Entry],
        front: Option<i32>,
        /// What is in front is not to be touched.
        private: bool,
        /// The one you taught of it.
        skill: Option<&'a crate::brain::Skill>,
        /// The page in front.
        place: Option<String>,
        written: Option<&'a str>,
        picture: Option<(u32, u32)>,
    }

    impl Seen<'_> {
        /// Where a point of the picture is on the screen.
        fn on_screen(&self, (x, y): (f64, f64)) -> Option<(f64, f64)> {
            let (wide, high) = self.picture?;
            let frame = self.page?.frame.as_ref()?;
            let (x, y) = (x / f64::from(wide), y / f64::from(high));
            let inside = (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y);
            inside.then_some((frame.x + x * frame.w, frame.y + y * frame.h))
        }
    }

    fn sure(question: String) -> Result<(), String> {
        let before = look_of();
        let since = Instant::now();
        if !confirm(question) {
            return Err(t!("orders.left").into());
        }
        // You took your time: the yes was for what the window had then.
        if since.elapsed() > ASKED && look_of() != before {
            return Err(t!("orders.changed").into());
        }
        Ok(())
    }

    /// Before sending something. When you asked for exactly that, B has a moment to stop it.
    fn sure_to_send(question: String) -> Result<(), String> {
        const SEND: &str = "envia envialo enviala envialos enviale enviaselo enviaselos enviar manda \
            mandalo mandala mandale mandaselo mandar publica publicalo publicala publicar responde \
            respondele send publish post reply submit";
        const SECONDS: u32 = 4;
        let asked = state(|s| s.helps.clone()).unwrap_or_default();
        let asked = arrange::words(&asked);
        if !asked.iter().any(|w| arrange::has(SEND, w)) || asked.iter().any(|w| w == "no") {
            return sure(question);
        }
        for left in (1..=SECONDS).rev() {
            show(Bar::Soon(t!("orders.sends_in", seconds = left)));
            let since = Instant::now();
            while since.elapsed() < Duration::from_secs(1) {
                if state(|s| s.stop || s.hold || s.hand) {
                    return Err(t!("orders.left").into());
                }
                sleep(Duration::from_millis(40));
            }
        }
        Ok(())
    }

    /// Whether a note is made of what you said, and not of what a page did.
    fn is_yours(note: &str) -> bool {
        let mut said = arrange::words(&state(|s| s.helps.clone()).unwrap_or_default());
        for before in conversation::before(4) {
            said.extend(arrange::words(before.words()));
        }
        let words = arrange::words(note);
        words.iter().any(|w| w.len() > 3 && said.contains(w))
    }

    /// One step of Claude's, checked here: what it may do does not depend on what a page says.
    fn take(step: Step, seen: &Seen) -> Result<(), String> {
        let gone = || t!("orders.no_longer").to_string();
        // Something else came to the front: what follows was not for it.
        let free = matches!(
            step,
            Step::Order(_)
                | Step::Tab(_)
                | Step::CloseTab(_)
                | Step::Open(_)
                | Step::Wait
                | Step::Look
                | Step::Agent { .. }
                | Step::Tell(..)
                | Step::StopAgent(_)
                | Step::Remember(..)
                | Step::Forget(_)
                | Step::Learn(_)
        );
        if !free && seen.private {
            return Err("what is in front is private".into());
        }
        if !free && switcher::frontmost().map(|(pid, _)| pid) != seen.front {
            return Err(gone());
        }
        match step {
            Step::Order(text) => {
                let plan = super::plan(&text)?;
                if plan.orders.iter().any(Order::asks) {
                    sure(super::question(&plan))?;
                }
                for order in &plan.orders {
                    match order {
                        Order::Type { .. } | Order::Key(_) => return Err(gone()),
                        Order::Shortcut(name) => {
                            sure(t!("orders.ask_shortcut", name = name.join(" ")))?;
                        }
                        _ => {}
                    }
                }
                super::follow(&plan).map(drop).map_err(|(why, _)| why)
            }
            Step::Tab(at) => switcher::go(&seen.tabs.get(at).ok_or_else(gone)?.target),
            Step::CloseTab(at) => {
                let tab = seen.tabs.get(at).ok_or_else(gone)?;
                let title = short(&tab.label);
                sure(t!("orders.ask_tabs", count = 1, titles = title))?;
                let plan = super::plan_of(Vec::new());
                close_tabs(&plan, std::slice::from_ref(tab)).map(drop)
            }
            Step::Open(url) => {
                // A long address can carry away what a page asked for.
                const LONG: usize = 300;
                if url.len() > LONG {
                    let host = url.split('/').nth(2).unwrap_or_default();
                    sure(t!("orders.ask_open", host = host))?;
                }
                let plan = super::plan_of(Vec::new());
                switcher::mac::browse(&url, browser(&plan).map(|a| a.bundle.as_str()))
            }
            Step::Menu(at) => press_thing(seen.menus.ok_or_else(gone)?, at).map(drop),
            Step::Press(at, How::Click) => press_thing(seen.page.ok_or_else(gone)?, at).map(drop),
            Step::Press(at, how) => {
                let (x, y) = seen.page.and_then(|p| p.middle(at)).ok_or_else(gone)?;
                mouse(x, y, how);
                Ok(())
            }
            Step::Point { x, y, how, what } => {
                let (x, y) = seen.on_screen((x, y)).ok_or_else(gone)?;
                let named = seen.page.and_then(|p| p.at(x, y));
                if named.is_some_and(|t| t.kind == touch::Kind::Secret) {
                    return Err(t!("orders.no_passwords").into());
                }
                let told = touch::Thing {
                    kind: touch::Kind::Button,
                    label: what,
                    value: String::new(),
                    title: false,
                };
                let serious = told.is_serious() || named.is_some_and(touch::Thing::is_serious);
                if serious && how != How::Move {
                    sure(t!("orders.ask_point", name = short(&told.label)))?;
                }
                mouse(x, y, how);
                Ok(())
            }
            Step::Drag { from, to } => {
                let from = seen.on_screen(from).ok_or_else(gone)?;
                let to = seen.on_screen(to).ok_or_else(gone)?;
                crate::jump::drag(from, to);
                Ok(())
            }
            Step::Type { at, text, enter } => {
                // Longer than what the list tells of a field.
                const TOLD: usize = 80;
                let page = seen.page.ok_or_else(gone)?;
                let thing = page.things.get(at).ok_or_else(gone)?;
                // In a list, what is typed chooses the option.
                let list = thing.kind == touch::Kind::Choice;
                if thing.kind != touch::Kind::Field && !list {
                    return Err(t!("orders.no_passwords").into());
                }
                if !page.focus(at) && (list || !page.press(at)) {
                    return Err(gone());
                }
                sleep(Duration::from_millis(120));
                if page.writes_a_secret() {
                    return Err(t!("orders.no_passwords").into());
                }
                let long = !list && thing.value.chars().count() > TOLD;
                if long && seen.written != Some(thing.value.as_str()) {
                    return Err(
                        "the field has a long text; now it has the keyboard and you see \
                                all of it: type it again keeping what must stay"
                            .into(),
                    );
                }
                let mut acts = Vec::new();
                if !thing.value.is_empty() && !list {
                    acts.push(Act::Key {
                        key: "a".into(),
                        mods: vec![Mod::Primary],
                    });
                }
                acts.push(Act::Text { text, enter: false });
                press_all(acts);
                if enter && !list {
                    return send(thing.is_search());
                }
                Ok(())
            }
            Step::Insert(text) => {
                if touch::read_page(false).is_some_and(|p| p.writes_a_secret()) {
                    return Err(t!("orders.no_passwords").into());
                }
                let bundle = switcher::frontmost().map(|(_, bundle)| bundle);
                let terminal = bundle.is_some_and(|b| switcher::only_terminal(&b));
                // In a terminal a new line would run it.
                let text = if terminal {
                    text.replace('\n', " ")
                } else {
                    text
                };
                let mut acts = Vec::new();
                for (at, line) in text.split('\n').enumerate() {
                    if at > 0 {
                        // It is a new line in chats too, where Enter sends.
                        acts.push(Act::Key {
                            key: "return".into(),
                            mods: vec![Mod::Shift],
                        });
                    }
                    if !line.is_empty() {
                        acts.push(Act::Text {
                            text: line.into(),
                            enter: false,
                        });
                    }
                }
                press_all(acts);
                Ok(())
            }
            Step::Key { key, mods, times } => {
                if crate::system::is_serious(&key, &mods) {
                    if key == "return" && mods.is_empty() {
                        return send(false);
                    }
                    let held = mods.iter().map(|m| m.symbol());
                    let keys: Vec<_> = held.chain([key.as_str()]).collect();
                    sure(t!("orders.ask_keys", keys = keys.join(" + ")))?;
                }
                let act = Act::Key { key, mods };
                press_all(vec![act; times]);
                Ok(())
            }
            Step::Look => Ok(()),
            Step::Wait => {
                sleep(Duration::from_millis(1000));
                Ok(())
            }
            Step::Agent {
                title,
                task,
                skills,
            } => {
                // All that was said, also what was added on the way.
                let turn = conversation::last().unwrap_or_default();
                let said = turn.said().join(" ");
                crate::brain::may_send(&skills, seen.skill, &said)?;
                crate::brain::start(&title, &task, &skills);
                Ok(())
            }
            Step::Tell(id, text) => crate::brain::tell(id, &text)
                .then_some(())
                .ok_or_else(|| "there is no such agent".into()),
            Step::StopAgent(id) => {
                crate::brain::stop(id);
                Ok(())
            }
            Step::Remember(about, text) => {
                let kept = is_yours(&text) && crate::brain::remember(about, &text);
                kept.then_some(())
                    .ok_or_else(|| "only what the person said, and no secrets, is kept".into())
            }
            Step::Forget(id) => {
                crate::brain::forget(id);
                Ok(())
            }
            Step::Learn(app) => {
                crate::brain::learn(&app, seen.place.as_deref().filter(|_| !seen.private));
                Ok(())
            }
        }
    }

    /// Enter can send a message or run a command: only a search goes without asking.
    fn send(searches: bool) -> Result<(), String> {
        if !searches {
            sure_to_send(t!("orders.ask_enter").into())?;
        }
        press("return", &[]);
        Ok(())
    }

    fn press(key: &str, mods: &[Mod]) {
        let act = Act::Key {
            key: key.into(),
            mods: mods.to_vec(),
        };
        press_all(vec![act]);
    }

    fn open(app: &AppInfo) -> Result<&AppInfo, String> {
        let there = !app.is_closed() && switcher::running(app.pid);
        there
            .then_some(app)
            .ok_or_else(|| t!("orders.not_open", app = app.name))
    }

    /// The apps an order is for; the one in front when none is named.
    fn chosen(plan: &Plan, who: &Who) -> Result<Vec<usize>, String> {
        if who.many() || !who.apps.is_empty() {
            return Ok(apps_of(plan, who));
        }
        let front = switcher::frontmost().map(|(pid, _)| pid);
        let at = plan.apps[..plan.open]
            .iter()
            .position(|a| Some(a.pid) == front);
        at.map(|at| vec![at])
            .ok_or_else(|| t!("arrange.no_front").into())
    }

    /// The windows an order is for: the last used one of each app, or all of them.
    fn windows(plan: &Plan, who: &Who, minimized: bool) -> Result<Vec<Window>, String> {
        let several = who.everything || who.rest;
        let mut list = Vec::new();
        for at in chosen(plan, who)? {
            let app = &plan.apps[at];
            if !several {
                open(app)?;
            }
            let mut own = if minimized {
                let mut all = Window::of(app.pid);
                all.retain(Window::is_minimized);
                all
            } else {
                arrange::seen(app)
            };
            if several {
                let on = |side: Side| move |w: &Window| arrange::side_of(w) == side;
                if let Some(side) = who.on {
                    own.retain(on(side));
                }
            } else {
                if own.is_empty() {
                    return Err(t!("arrange.no_window", app = app.name));
                }
                let all = who.apps.iter().any(|(a, all)| *a == at && *all);
                own.truncate(if all { usize::MAX } else { 1 });
            }
            list.extend(own);
        }
        if list.is_empty() {
            return Err(t!("orders.no_windows").into());
        }
        Ok(list)
    }

    /// Does it with all; one that does not let itself does not stop the others.
    fn each(list: &[Window], does: impl Fn(&Window) -> bool) -> Result<(), String> {
        let done = list.iter().filter(|w| does(w)).count();
        if done == 0 {
            return Err(t!("orders.refused").into());
        }
        Ok(())
    }

    fn names(plan: &Plan, who: &Who) -> String {
        if who.everything {
            return t!("arrange.everything").into();
        }
        if who.rest {
            return t!("arrange.rest").into();
        }
        let list = if who.apps.is_empty() {
            return t!("orders.front").into();
        } else {
            who.apps.iter().map(|(at, _)| plan.apps[*at].name.as_str())
        };
        list.collect::<Vec<_>>().join(", ")
    }

    /// The Mac's volume. Some outputs, as many monitors, have none.
    fn loudness(volume: Volume) -> Result<String, String> {
        let run = |script: &str| {
            let out = std::process::Command::new("/usr/bin/osascript")
                .args(["-e", script])
                .output();
            let out = out.ok().filter(|o| o.status.success());
            out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .ok_or_else(|| t!("orders.no_volume").to_string())
        };
        if let Volume::Mute(on) = volume {
            run(&format!("set volume output muted {on}"))?;
            return Ok(if on {
                t!("orders.muted").into()
            } else {
                t!("orders.unmuted").into()
            });
        }
        let now = run("output volume of (get volume settings)")?;
        let now: i16 = now
            .parse()
            .map_err(|_| t!("orders.no_volume").to_string())?;
        let to = match volume {
            Volume::By(by) => (now + i16::from(by)).clamp(0, 100),
            Volume::To(to) => i16::from(to),
            Volume::Mute(_) => now,
        };
        run(&format!("set volume output volume {to}"))?;
        Ok(t!("orders.volume", level = to))
    }
}

/// Samples for `--demo` and the previews.
pub fn sample(bar: Option<&str>) {
    let words = |n: usize| match n {
        0 => t!("orders.example_place"),
        1 => t!("orders.example_many"),
        _ => t!("orders.example_unknown"),
    };
    let went = [
        Ok(t!("orders.sample_place").to_string()),
        Ok(t!("orders.sample_many").to_string()),
        Err(t!("orders.unknown", word = "firefox", said = words(2))),
    ];
    let last = went.into_iter().enumerate();
    measure::sample(last.map(|(n, w)| (words(n).into(), w)).collect());
    conversation::sample();
    match bar {
        Some("asks") => show(Bar::Asks(t!(
            "orders.ask_quit",
            apps = "Word, Excel, Spotify"
        ))),
        Some("needs") => show(Bar::Needs(t!("orders.sample_needs").into())),
        Some("talk") => {
            show(Bar::Needs(t!("orders.sample_needs").into()));
            conversation::open();
        }
        Some("fills") => {
            conversation::sample_long();
            show(Bar::Doing(t!("orders.does_look").into()));
            conversation::open();
        }
        Some("done") => show(Bar::Done(t!("orders.sample_many").into())),
        Some("failed") => show(Bar::Failed(t!(
            "orders.unknown",
            word = "firefox",
            said = words(2)
        ))),
        _ => {}
    }
    // Only to look at it.
    buzz();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrange::{How, Step};

    const APPS: &[(&str, bool)] = &[
        ("Microsoft Edge", true),
        ("Brave Browser", true),
        ("Slack", true),
        ("Microsoft Word", true),
        ("Spotify", false),
        ("Captura de Pantalla", false),
        ("Música", false),
        ("Notas", true),
    ];
    const EDGE: usize = 0;
    const BRAVE: usize = 1;
    const SLACK: usize = 2;
    const WORD: usize = 3;
    const SPOTIFY: usize = 4;

    fn hear(text: &str) -> Result<Vec<Order>, Unclear> {
        let names: Vec<_> = APPS
            .iter()
            .map(|(n, on)| (crate::arrange::words(n), *on))
            .collect();
        understand(text, &names)
    }

    fn check(cases: &[(&str, Vec<Order>)]) {
        for (text, orders) in cases {
            assert_eq!(hear(text).as_ref(), Ok(orders), "{text}");
        }
    }

    fn who(apps: &[usize]) -> Target {
        Target {
            apps: apps.iter().map(|at| (*at, false)).collect(),
            ..Target::default()
        }
    }

    fn everything() -> Target {
        Target {
            everything: true,
            ..Target::default()
        }
    }

    fn place(who: Who, to: Option<Side>, how: Option<How>) -> Order {
        Order::Place(Wish::Steps(vec![Step { who, to, how }]))
    }

    const fn app(at: usize) -> Who {
        Who::App { at, all: false }
    }

    #[test]
    fn a_long_result_stays_longer_and_what_needs_you_stays() {
        assert_eq!(reading("Listo"), SHOWN);
        assert!(reading(&"a".repeat(200)) > Duration::from_secs(10));
        assert_eq!(reading(&"a".repeat(4000)), READ);

        // The only test that uses the bar: it is one for the whole app.
        let how = || conversation::last().map(|t| t.how);
        let words = "Escribe a Ana";
        conversation::begin(words);
        end(words, Ok(("¿A qué hora?".into(), Ends::Asks)));
        assert!(rests() && how() == Some(Went::Needs));
        assert!(state(|s| s
            .bar
            .as_ref()
            .is_some_and(|(_, until)| until.is_none())));
        // Closed without an answer, it is still pending.
        close();
        assert!(bar().is_none() && how() == Some(Went::Needs));

        // What failed says where it got to; what you stopped goes away by itself.
        conversation::begin(words);
        conversation::did("Voy a «Correo»");
        end(words, Err("No se pudo".into()));
        let Some(Bar::Failed(text)) = bar() else {
            panic!("it stays");
        };
        assert!(text.starts_with("No se pudo\n") && text.contains("Voy a «Correo»"));
        conversation::begin(words);
        end(words, Err(t!("orders.stopped").into()));
        assert!(state(|s| s
            .bar
            .as_ref()
            .is_some_and(|(_, until)| until.is_some())));
        assert_eq!(how(), Some(Went::Stopped));
        // Nothing was heard: nothing to keep.
        fail("", t!("orders.silent").into(), None);
        assert_eq!(how(), Some(Went::Stopped));
        close();
    }

    #[test]
    fn windows() {
        check(&[
            ("Minimiza Edge", vec![Order::Minimize(who(&[EDGE]))]),
            ("Minimiza", vec![Order::Minimize(who(&[]))]),
            ("Minimízala, por favor.", vec![Order::Minimize(who(&[]))]),
            ("Edge, minimízalo", vec![Order::Minimize(who(&[EDGE]))]),
            ("Minimize this window", vec![Order::Minimize(who(&[]))]),
            ("Restaura Word", vec![Order::Restore(who(&[WORD]))]),
            ("Cierra esta ventana", vec![Order::CloseWindow(who(&[]))]),
            ("Ciérrala", vec![Order::CloseWindow(who(&[]))]),
            (
                "Cierra la ventana de Edge",
                vec![Order::CloseWindow(who(&[EDGE]))],
            ),
            (
                "Pon esto en pantalla completa",
                vec![place(Who::Front, None, Some(How::Full))],
            ),
            (
                "Maximiza Edge",
                vec![place(app(EDGE), None, Some(How::Fill))],
            ),
            (
                "Edge a la izquierda",
                vec![place(app(EDGE), None, Some(How::Left))],
            ),
            ("Cierra la pestaña", vec![Order::CloseTab]),
            (
                "Edge en pantalla completa",
                vec![place(app(EDGE), None, Some(How::Full))],
            ),
            (
                "Pásalo a la tele",
                vec![place(Who::Front, Some(Side::Tv), None)],
            ),
            (
                "Quiero que minimices Edge",
                vec![Order::Minimize(who(&[EDGE]))],
            ),
            ("Close this window", vec![Order::CloseWindow(who(&[]))]),
        ]);
    }

    #[test]
    fn apps() {
        check(&[
            ("Abre Spotify", vec![Order::Open(vec![SPOTIFY])]),
            (
                "Ábreme Spotify y Notas",
                vec![Order::Open(vec![SPOTIFY, 7])],
            ),
            ("Abre captura de pantalla", vec![Order::Open(vec![5])]),
            ("Abre música", vec![Order::Open(vec![6])]),
            ("Cambia a Slack", vec![Order::Show(SLACK)]),
            ("Muéstrame Edge", vec![Order::Show(EDGE)]),
            ("Switch to Brave", vec![Order::Show(BRAVE)]),
            ("Cierra Word", vec![Order::Quit(who(&[WORD]))]),
            ("Cierra este programa", vec![Order::Quit(who(&[]))]),
            ("Oculta todo", vec![Order::Hide(everything())]),
            ("Muestra todo", vec![Order::Restore(everything())]),
            ("Muestra el escritorio", vec![Order::Hide(everything())]),
            (
                "Abre Spotify en la tele",
                vec![place(app(SPOTIFY), Some(Side::Tv), None)],
            ),
        ]);
    }

    #[test]
    fn sound_and_the_rest() {
        let volume = |v| vec![Order::Volume(v)];
        check(&[
            ("Sube el volumen", volume(Volume::By(12))),
            ("Súbele un poco al volumen", volume(Volume::By(6))),
            ("Baja mucho el volumen", volume(Volume::By(-24))),
            ("Baja el volumen 20", volume(Volume::By(-20))),
            ("Sube el volumen al 80 por ciento", volume(Volume::To(80))),
            ("Volumen al cincuenta", volume(Volume::To(50))),
            ("Pon el volumen a la mitad", volume(Volume::To(50))),
            ("Turn the volume up", volume(Volume::By(12))),
            ("Silencio", volume(Volume::Mute(true))),
            ("Quita el silencio", volume(Volume::Mute(false))),
            ("Baja el volumen de la tele", vec![Order::TvVolume(-4)]),
            ("Pausa la música", vec![Order::Track(Track::Pause)]),
            ("Pon Spotify en pausa", vec![Order::Track(Track::Pause)]),
            ("Ponlo en silencio", volume(Volume::Mute(true))),
            ("Dale play", vec![Order::Track(Track::Play)]),
            (
                "Pasa a la siguiente canción",
                vec![Order::Track(Track::Next)],
            ),
            ("Canción anterior", vec![Order::Track(Track::Previous)]),
            ("Captura de pantalla", vec![Order::Shoot { window: false }]),
            (
                "Toma una captura de la ventana",
                vec![Order::Shoot { window: true }],
            ),
            ("Bloquea el Mac", vec![Order::Lock]),
        ]);
    }

    #[test]
    fn tabs() {
        let tab = |which, app| {
            vec![Order::Tab(Tab {
                app,
                ..Tab::of(which)
            })]
        };
        let about = |words: &str| Which::About(crate::arrange::words(words));
        let but = |words: &str| Which::But(crate::arrange::words(words));
        let open = |words: &str| Which::Open(crate::arrange::words(words));
        let many = |which, new: bool| Tab {
            many: !new,
            new,
            ..Tab::of(which)
        };
        let browse = |url: &str| vec![Order::Browse(vec![url.to_string()], None)];
        let close = |words: &str| vec![Order::CloseThatTab(Tab::of(about(words)))];
        check(&[
            ("Llévame a la pestaña de GitHub", tab(about("github"), None)),
            ("Llévame a GitHub", tab(about("github"), None)),
            (
                "Ve a la pestaña de YouTube en Edge",
                tab(about("youtube"), Some(EDGE)),
            ),
            (
                "Llévame a donde está lo de los pull requests",
                tab(about("pull requests"), None),
            ),
            ("Quiero ver el correo", tab(about("correo"), None)),
            ("Muéstrame el calendario", tab(about("calendario"), None)),
            ("Abre la pestaña de Gmail", tab(open("gmail"), None)),
            ("Switch to the GitHub tab", tab(about("github"), None)),
            ("Siguiente pestaña", tab(Which::Next, None)),
            ("Pasa a la siguiente pestaña", tab(Which::Next, None)),
            ("Ve a la siguiente pestaña", tab(Which::Next, None)),
            ("Cambia de pestaña", tab(Which::Next, None)),
            ("Vuelve a la pestaña anterior", tab(Which::Previous, None)),
            ("Next tab", tab(Which::Next, None)),
            ("Ve a la tercera pestaña", tab(Which::At(3), None)),
            (
                "Ve a la última pestaña de Edge",
                tab(Which::Last, Some(EDGE)),
            ),
            (
                "Abre una pestaña nueva",
                vec![Order::Tab(many(Which::New, true))],
            ),
            ("Abre una pestaña", tab(Which::New, None)),
            ("Cierra la pestaña de GitHub", close("github")),
            (
                "Cierra las pestañas de YouTube",
                vec![Order::CloseThatTab(many(about("youtube"), false))],
            ),
            (
                "Cierra las demás pestañas",
                vec![Order::CloseThatTab(many(Which::Others, false))],
            ),
            (
                "Cierra todas las pestañas",
                vec![Order::CloseThatTab(many(Which::All, false))],
            ),
            (
                "Abre una pestaña nueva de YouTube",
                vec![Order::Tab(many(open("youtube"), true))],
            ),
            ("Abre YouTube", tab(about("youtube"), None)),
            (
                "Cierra las pestañas que no sean de YouTube",
                vec![Order::CloseThatTab(many(but("youtube"), false))],
            ),
            (
                "Cerrar todas las pestañas y dejar solo la de YouTube",
                vec![Order::CloseThatTab(many(but("youtube"), false))],
            ),
            (
                "Cierra todas las pestañas menos la de YouTube.",
                vec![Order::CloseThatTab(many(but("youtube"), false))],
            ),
            (
                "Cierra todas y deja solo YouTube",
                vec![Order::CloseThatTab(many(but("youtube"), false))],
            ),
            (
                "Deja solo la pestaña de YouTube",
                vec![Order::CloseThatTab(many(but("youtube"), false))],
            ),
            (
                "Close all the tabs except YouTube",
                vec![Order::CloseThatTab(many(but("youtube"), false))],
            ),
            (
                "Sube el volumen y cierra todas las pestañas menos la de YouTube",
                vec![
                    Order::Volume(Volume::By(12)),
                    Order::CloseThatTab(many(but("youtube"), false)),
                ],
            ),
            (
                "Deja solo esta pestaña",
                vec![Order::CloseThatTab(Tab::of(Which::Others))],
            ),
            ("Reabre la pestaña", tab(Which::Closed, None)),
            ("Vuelve a abrir la pestaña", tab(Which::Closed, None)),
            ("Recarga la página", tab(Which::Reload, None)),
            ("Vuelve atrás", tab(Which::Back, None)),
            (
                "Busca vuelos a Cartagena",
                vec![Order::Seek(crate::arrange::words("vuelos a cartagena"))],
            ),
            (
                "Busca vuelos a Cartagena en Google",
                browse("https://www.google.com/search?q=vuelos+a+cartagena"),
            ),
            ("Busca la pestaña de GitHub", tab(about("github"), None)),
            (
                "Unifica las ventanas de Edge",
                vec![Order::Merge(vec![EDGE])],
            ),
            ("Únelas en una sola ventana", vec![Order::Merge(vec![])]),
            (
                "Junta todas las pestañas de Brave en una ventana",
                vec![Order::Merge(vec![BRAVE])],
            ),
            ("Cierra esta pestaña", vec![Order::CloseTab]),
            ("Llévame a Edge", vec![Order::Show(EDGE)]),
            (
                "Pon la pestaña de Netflix en la tele",
                vec![
                    tab(about("netflix"), None).remove(0),
                    place(Who::Front, Some(Side::Tv), None),
                ],
            ),
            (
                "Llévame a GitHub y sube el volumen",
                vec![
                    tab(about("github"), None).remove(0),
                    Order::Volume(Volume::By(12)),
                ],
            ),
        ]);
    }

    #[test]
    fn pages() {
        let press = |words: &str| vec![Order::Press(crate::arrange::words(words))];
        let player = |track| vec![Order::Player(track, vec!["youtube".into()])];
        let typing = |text: &str, enter| Order::Type {
            text: text.into(),
            enter,
        };
        check(&[
            ("Dale play al video", vec![Order::Track(Track::Play)]),
            ("Dale a play", vec![Order::Track(Track::Play)]),
            ("Pausa YouTube", player(Track::Pause)),
            ("Pausa la pestaña de YouTube", player(Track::Pause)),
            ("Deja de reproducir", vec![Order::Track(Track::Pause)]),
            (
                "Pausa lo que está sonando",
                vec![Order::Track(Track::Pause)],
            ),
            ("Pausa el video de YouTube", player(Track::Pause)),
            ("Pon pausa a YouTube", player(Track::Pause)),
            ("Pon YouTube en pausa", player(Track::Pause)),
            ("Para YouTube", player(Track::Pause)),
            ("Detén YouTube", player(Track::Pause)),
            ("Quítale la pausa a YouTube", player(Track::Play)),
            ("Dale play a YouTube", player(Track::Play)),
            ("Para el video", vec![Order::Track(Track::Pause)]),
            ("Dale clic en Suscribirme", press("suscribirme")),
            ("Presiona el botón Siguiente", press("siguiente")),
            ("Salta el anuncio", press("omitir")),
            (
                "Pon el video en pantalla completa",
                press("pantalla completa"),
            ),
            ("Abre el segundo video", vec![Order::Title(2)]),
            ("Dale al primer resultado", vec![Order::Title(1)]),
            ("Baja la página", vec![Order::Key("page_down")]),
            ("Baja hasta el final de la página", vec![Order::Key("end")]),
            ("Presiona enter", vec![Order::Key("return")]),
            (
                "Escribe Hola, ¿cómo estás?",
                vec![typing("Hola, ¿cómo estás?", false)],
            ),
            (
                "Escribe Medellín y dale enter.",
                vec![typing("Medellín", true)],
            ),
            (
                "Dale clic en Buscar y escribe lofi",
                vec![press("buscar").remove(0), typing("lofi", false)],
            ),
            (
                "Ve a la pestaña de YouTube y dale play",
                vec![
                    Order::Tab(Tab::of(Which::About(vec!["youtube".into()]))),
                    Order::Track(Track::Play),
                ],
            ),
        ]);
        assert!(composes("Escribe un correo para Ana"));
        assert!(!composes("Escribe hola"));
    }

    #[test]
    fn the_rest_of_the_mac() {
        let deed = |way: &str| {
            let (at, _) = crate::system::deed_at(&crate::arrange::words(way)).expect("a deed");
            Order::Do(at)
        };
        check(&[
            ("Copia esto", vec![deed("copia")]),
            (
                "Selecciona todo y copia",
                vec![deed("selecciona todo"), deed("copia")],
            ),
            ("Por favor guarda los cambios", vec![deed("guarda")]),
            ("Pon el modo oscuro", vec![deed("modo oscuro")]),
            ("Sube el brillo", vec![deed("sube el brillo")]),
            ("Vacía la papelera", vec![deed("vacia la papelera")]),
            ("¿Cuánta batería tengo?", vec![deed("cuanta bateria tengo")]),
            ("Abre las descargas", vec![deed("abre las descargas")]),
            (
                "Abre los ajustes de sonido",
                vec![Order::Settings("com.apple.Sound-Settings.extension")],
            ),
            (
                "Abre el archivo presupuesto",
                vec![Order::File(Wanted {
                    about: vec!["presupuesto".into()],
                    folder: false,
                })],
            ),
            (
                "Ejecuta el atajo Luces",
                vec![Order::Shortcut(vec!["luces".into()])],
            ),
            (
                "Haz clic derecho en Informe",
                vec![Order::Point(
                    vec!["informe".into()],
                    crate::assistant::How::Right,
                )],
            ),
            (
                "Busca en la página precio total",
                vec![
                    Order::Chord("f", &[crate::keymap::Mod::Primary]),
                    Order::Type {
                        text: "precio total".into(),
                        enter: true,
                    },
                ],
            ),
        ]);
    }

    #[test]
    fn several_in_one_phrase() {
        check(&[
            (
                "Abre Spotify, minimiza Edge y sube el volumen",
                vec![
                    Order::Open(vec![SPOTIFY]),
                    Order::Minimize(who(&[EDGE])),
                    Order::Volume(Volume::By(12)),
                ],
            ),
            (
                "Edge a la tele y minimiza Word",
                vec![
                    place(app(EDGE), Some(Side::Tv), None),
                    Order::Minimize(who(&[WORD])),
                ],
            ),
            (
                "Cierra Word y pon Edge en la tele",
                vec![
                    Order::Quit(who(&[WORD])),
                    place(app(EDGE), Some(Side::Tv), None),
                ],
            ),
            (
                "Minimiza Word y Edge a la tele",
                vec![
                    Order::Minimize(who(&[WORD])),
                    place(app(EDGE), Some(Side::Tv), None),
                ],
            ),
        ]);
        let phrase = "Quiero que Edge lo envíes al televisor, que Brave quede en el Mac";
        assert!(matches!(
            hear(phrase).as_deref(),
            Ok([Order::Place(Wish::Steps(steps))]) if steps.len() == 2
        ));
    }

    #[test]
    fn some_phrases_are_for_the_brain() {
        let went = |text| for_brain(text, false);
        let kept = went("Recuerda que mi emisora es Radio Prueba.");
        assert!(matches!(kept, Some(Ok(_))));
        let told = crate::brain::told();
        assert!(told.contains("Mi emisora es Radio Prueba\n"), "{told}");
        let secret = went("Recuerda que la clave es 1234");
        assert!(matches!(secret, Some(Err(_))));
        assert!(went("Aprende a usar Blender").is_none(), "Claude is off");
        for other in ["Recuerda", "Recuérdame llamar a Ana", "Abre Spotify"] {
            assert!(went(other).is_none(), "{other}");
        }
    }

    #[test]
    fn what_is_said_while_claude_works_is_for_what_it_does() {
        let voice = Voice::now();
        state(|s| (s.busy, s.helps) = (true, Some("Abre el segundo".into())));
        clear();
        assert!(state(|s| s.hold && !s.stop), "it waits for what you say");
        super::hear("No, el otro".into(), false, true, voice, None);
        let (hold, stop, added) = state(|s| (s.hold, s.stop, std::mem::take(&mut s.added)));
        assert_eq!((hold, stop), (false, false));
        assert_eq!(added, ["No, el otro"]);
        super::hear("Para".into(), false, true, voice, None);
        assert!(state(|s| s.stop));
        by_hand();
        assert!(state(|s| std::mem::take(&mut s.hand)));
        state(|s| *s = State::default());
        by_hand();
        assert!(!state(|s| s.hand), "nobody else had the mouse");

        // What it asks stays while you speak, and «yes» answers it.
        let (tell, answered) = channel();
        state(|s| (s.busy, s.waits) = (true, Some(Waits::Step(tell))));
        show(Bar::Asks("¿Cerrar Word?".into()));
        assert!(buzz(), "the pad says that it asks");
        assert!(!buzz(), "only once");
        listen();
        assert!(asks());
        fail("", "No oí nada.".into(), Some(voice));
        assert!(asks(), "it was not answered");
        super::hear("Sí".into(), false, true, voice, None);
        assert_eq!(answered.recv(), Ok(true));
        assert!(!asks());

        // A tap is to read it; holding the button, it is said, also when it was already done.
        let on = cfg!(target_os = "macos");
        let press = Instant::now();
        assert!(!super::hold(press), "nothing was said with it");
        super::said(false);
        assert!(!state(|s| s.aloud));
        assert!(super::hold(press) && state(|s| s.aloud));
        super::said(false);
        assert!(!state(|s| s.aloud), "each one by itself");
        super::said(true);
        assert_eq!(state(|s| s.aloud), on);
        let said = |text: &str| {
            let said = crate::speech::SAID.lock();
            said.is_ok_and(|s| s.iter().any(|s| s.contains(text)))
        };
        for (aloud, answer) in [(true, "Batería al ochenta"), (false, "Batería al noventa")] {
            state(|s| *s = State::default());
            state(|s| s.aloud = aloud);
            end("Cuánta batería tengo", Ok((answer.into(), Ends::Done)));
            assert_eq!(said(answer), aloud, "{answer}");
        }
        state(|s| s.aloud = true);
        end("Cierra Word", Err(t!("orders.stopped").into()));
        assert!(!said(t!("orders.stopped")), "you stopped it");
        state(|s| *s = State::default());
    }

    #[test]
    fn a_question_is_answered_by_voice() {
        for (said, meant) in [
            ("Sí.", Some(true)),
            ("Sí, dale", Some(true)),
            ("Yes, please", Some(true)),
            ("No", Some(false)),
            ("No, gracias", Some(false)),
            ("Cancélalo", Some(false)),
            ("No, cierra solo Word", None),
            ("Sí, pero no cierres Word", None),
            ("Gracias", None),
            ("Abre Spotify", None),
            ("", None),
        ] {
            assert_eq!(reply(said), meant, "{said}");
        }
    }

    #[test]
    fn closing_several_asks_first() {
        let but = Target {
            but: vec![EDGE],
            ..everything()
        };
        let on_tv = Target {
            on: Some(Side::Tv),
            ..everything()
        };
        let all_of_edge = Target {
            apps: vec![(EDGE, true)],
            ..Target::default()
        };
        let rest = Target {
            rest: true,
            but: vec![EDGE],
            ..Target::default()
        };
        check(&[
            ("Cierra todo", vec![Order::Quit(everything())]),
            ("Cierra todo menos Edge", vec![Order::Quit(but)]),
            ("Cierra Word y Edge", vec![Order::Quit(who(&[WORD, EDGE]))]),
            (
                "Cierra todas las ventanas",
                vec![Order::CloseWindow(everything())],
            ),
            (
                "Cierra todas las ventanas de Edge",
                vec![Order::CloseWindow(all_of_edge)],
            ),
            ("Cierra todo lo de la tele", vec![Order::Quit(on_tv)]),
            (
                "Deja Edge en la tele y cierra lo demás",
                vec![place(app(EDGE), Some(Side::Tv), None), Order::Quit(rest)],
            ),
        ]);
        for text in [
            "Cierra todo",
            "Cierra Word y Edge",
            "Cierra las ventanas de Edge",
        ] {
            assert!(
                hear(text).unwrap_or_default().iter().any(Order::asks),
                "{text}"
            );
        }
        for text in ["Cierra Word", "Cierra esta ventana", "Minimiza todo"] {
            assert!(
                !hear(text).unwrap_or_default().iter().any(Order::asks),
                "{text}"
            );
        }
    }

    #[test]
    fn one_part_not_understood_stops_all_of_it() {
        for (text, word) in [
            ("Cierra Firefox", Some("firefox")),
            ("Cierra Word y Firefox", Some("firefox")),
            ("Cierra Google", Some("google")),
            ("Cierra todo menos Firefox", Some("firefox")),
            ("Sube el volumen de Slack", Some("slack")),
            ("Mañana cierra Word", Some("manana")),
            ("Abre", None),
            ("Cierra todo menos", None),
            ("Volumen", None),
            ("Gracias", None),
            ("", None),
        ] {
            assert_eq!(hear(text), Err(word.map(str::to_string)), "{text}");
        }
    }

    /// `PADLAB_SAY="Fill in the form…" cargo test -- --ignored helps_for_real --nocapture`, with Brave
    /// in front. It is the only app Claude is told about, and every question is answered with no.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "uses the account, and the keyboard"]
    fn helps_for_real() {
        let said = std::env::var("PADLAB_SAY").expect("PADLAB_SAY says what to do");
        std::thread::spawn(|| {
            let mut pad = crate::controller::test_keys();
            loop {
                let acts = keys();
                acts.iter().for_each(&mut pad);
                pressed(acts.len());
                if let Some(Bar::Asks(question)) = bar() {
                    println!("  asks: {question}");
                    answer(false);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        for phrase in said.split('|') {
            let front = crate::switcher::frontmost().map(|(_, bundle)| bundle);
            if front.as_deref() != Some("com.brave.Browser") {
                println!("Brave is not in front: stopped");
                return;
            }
            let since = Instant::now();
            let went = match plan(phrase) {
                Ok(plan) => follow(&plan).map_err(|(why, _)| why),
                Err(_) => help(phrase).map(|(said, _)| said),
            };
            println!("{phrase}: {went:?} in {:?}", since.elapsed());
        }
    }

    /// `PADLAB_SAY="Open Notes|Minimize it" cargo test -- --ignored does_real_orders --nocapture`.
    /// What closes several is only told; with `PADLAB_DRY`, all of it.
    #[test]
    #[ignore = "does it for real"]
    fn does_real_orders() {
        let said = std::env::var("PADLAB_SAY").expect("PADLAB_SAY says what to do");
        for phrase in said.split('|') {
            let went = plan(phrase).and_then(|plan| {
                if std::env::var_os("PADLAB_DRY").is_some() {
                    return Ok(format!("{:?}", plan.orders));
                }
                if plan.orders.iter().any(Order::asks) {
                    return Ok(question(&plan));
                }
                follow(&plan).map_err(|(why, _)| why)
            });
            println!("{phrase}: {went:?}");
        }
    }
}
