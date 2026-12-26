//! Orders for the Mac, said with X: windows, apps, screens, volume, music. Claude only writes down
//! what you say; what it asks for is understood here, in Spanish and in English. When a part is
//! not understood nothing is done.

// Most of this feeds the macOS backend; elsewhere it only builds.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::arrange::{Item, Names, Side, Who, Wish};
use crate::keymap::Act;
use crate::media::Track;
use crate::switcher::Entry;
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
    ("quita la pausa", Verb::Track(Track::Play)),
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
    (Verb::Track(Track::Pause), "pausa pause pausar pauses"),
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
        if now == Verb::Search && !(fresh && crate::tabs::said(rest)) {
            parts[last].words.extend_from_slice(rest);
            break;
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
                    let played = |at: &usize| crate::arrange::has(PLAYED, &parts[last].words[*at]);
                    if items.iter().all(|i| match i {
                        Item::Who(_) | Item::It => true,
                        Item::Unknown(at) => played(at),
                        _ => false,
                    }) {
                        parts[last].words.clear();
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

/// What a phrase asks for. All of it, or nothing.
pub fn understand(text: &str, apps: &Names) -> Result<Vec<Order>, Unclear> {
    let said = crate::arrange::words(text);
    let mut orders = Vec::new();
    let mut list = parts(&said, apps);
    keep_tabs(&mut list, apps);
    for part in list {
        if tab_order(&part, apps, &mut orders)? {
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
        Verb::Search => {
            let url = crate::tabs::search(&part.words);
            orders.push(Order::Browse(vec![url], None));
        }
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
    spotify podcast";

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
    let mut at = 0;
    while at < words.len() {
        if fits(&words[at]) {
            at += 1;
            continue;
        }
        match crate::arrange::whole_app_at(&words[at..], apps) {
            Some((_, count)) if matches!(part.verb, Verb::Track(_)) => at += count,
            _ => return Err(Some(words[at].clone())),
        }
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
    Done(String),
    Failed(String),
}

/// An order that was said, and how it went.
#[derive(Clone, Debug)]
pub struct Said {
    pub words: String,
    pub went: Result<String, String>,
}

#[derive(Default)]
struct State {
    bar: Option<(Bar, Instant)>,
    /// What waits for a yes.
    waits: Option<Plan>,
    said: VecDeque<Said>,
    /// Keys for whoever has the keyboard.
    keys: Vec<Act>,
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
/// How long the result stays, and how long a question waits.
const SHOWN: Duration = Duration::from_secs(5);
const ASKED: Duration = Duration::from_secs(15);
const KEPT: usize = 12;

fn state<T>(with: impl FnOnce(&mut State) -> T) -> T {
    let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    with(state.get_or_insert_default())
}

fn show(bar: Bar) {
    let stays = if matches!(bar, Bar::Asks(_)) {
        ASKED
    } else {
        SHOWN
    };
    state(|s| s.bar = Some((bar, Instant::now())));
    crate::pace::wake();
    std::thread::spawn(move || {
        std::thread::sleep(stays + Duration::from_millis(50));
        crate::pace::wake();
    });
}

/// What to show now.
pub fn bar() -> Option<Bar> {
    state(|s| {
        let (bar, since) = s.bar.as_ref()?;
        let stays = match bar {
            Bar::Doing(_) => Duration::MAX,
            Bar::Asks(_) => ASKED,
            Bar::Done(_) | Bar::Failed(_) => SHOWN,
        };
        if since.elapsed() >= stays {
            (s.bar, s.waits) = (None, None);
            return None;
        }
        Some(bar.clone())
    })
}

/// The last orders, the newest first.
pub fn said() -> Vec<Said> {
    state(|s| s.said.iter().cloned().collect())
}

pub fn asks() -> bool {
    matches!(bar(), Some(Bar::Asks(_)))
}

/// Keys to press now.
pub fn keys() -> Vec<Act> {
    state(|s| std::mem::take(&mut s.keys))
}

/// Nothing on screen, nor waiting.
pub fn clear() {
    state(|s| (s.bar, s.waits) = (None, None));
    crate::pace::wake();
}

/// What was heard cannot be done.
pub fn fail(words: &str, why: String) {
    finish(words, Err(why));
}

fn finish(words: &str, went: Result<String, String>) {
    show(match &went {
        Ok(done) => Bar::Done(done.clone()),
        Err(why) => Bar::Failed(why.clone()),
    });
    let words = words.trim().to_string();
    if words.is_empty() {
        return;
    }
    state(|s| {
        s.said.push_front(Said { words, went });
        s.said.truncate(KEPT);
    });
}

/// Does what was said, in another thread. `paused`: the voice may have paused what plays.
pub fn hear(words: String, paused: bool) {
    show(Bar::Doing(words.clone()));
    std::thread::spawn(move || {
        let _turn = TURN.lock();
        let plan = plan(&words);
        // What only the voice paused goes on; an order for the music sees to it.
        let track = |p: &Plan| p.orders.iter().any(|o| matches!(o, Order::Track(_)));
        if paused && !plan.as_ref().is_ok_and(track) {
            crate::media::voice(false);
        }
        match plan {
            Err(why) => finish(&words, Err(why)),
            Ok(plan) if plan.orders.iter().any(Order::asks) => {
                let question = question(&plan);
                state(|s| s.waits = Some(plan));
                show(Bar::Asks(question));
            }
            Ok(plan) => {
                let went = follow(&plan);
                finish(&words, went);
            }
        }
    });
}

/// Yes, or no, to what it asks.
pub fn answer(yes: bool) {
    let plan = state(|s| s.waits.take());
    let Some(plan) = plan.filter(|_| yes) else {
        clear();
        return;
    };
    show(Bar::Doing(plan.words.clone()));
    std::thread::spawn(move || {
        let _turn = TURN.lock();
        let went = follow(&plan);
        finish(&plan.words, went);
    });
}

fn plan(words: &str) -> Result<Plan, String> {
    let mut apps = crate::switcher::apps();
    let open = apps.len();
    for app in crate::switcher::installed() {
        if !apps.iter().any(|a| a.bundle == app.bundle) {
            apps.push(app);
        }
    }
    let name = |a: &crate::switcher::AppInfo| (crate::arrange::words(&a.name), !a.is_closed());
    let names: Vec<_> = apps.iter().map(name).collect();
    let orders = understand(words, &names).map_err(|word| match word {
        Some(word) => t!("orders.unknown", word = word, said = words),
        None => t!("orders.unclear", said = words),
    })?;
    let mut found = Vec::new();
    for order in orders {
        found.push(find_tab(order, &apps, open)?);
    }
    let orders = found;
    Ok(Plan {
        words: words.to_string(),
        orders,
        apps,
        open,
    })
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
        crate::switcher::is_browser(bundle) || bundle == crate::switcher::ORCA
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

#[cfg(not(target_os = "macos"))]
fn follow(_plan: &Plan) -> Result<String, String> {
    Err(t!("orders.only_mac").into())
}

/// Does the orders one by one, and stops at the first one that cannot be done.
#[cfg(target_os = "macos")]
fn follow(plan: &Plan) -> Result<String, String> {
    if !crate::controller::accessibility_granted() {
        return Err(t!("orders.no_permission").into());
    }
    let mut done = Vec::new();
    for order in &plan.orders {
        match mac::one(plan, order) {
            Ok(text) => done.push(text),
            Err(why) if done.is_empty() => return Err(why),
            Err(why) => return Err(format!("{} · {why}", done.join(" · "))),
        }
    }
    Ok(done.join(" · "))
}

#[cfg(target_os = "macos")]
mod mac {
    use std::thread::sleep;

    use super::{
        Act, Duration, Order, Plan, Side, Tab, Target as Who, Track, Volume, Which, apps_of, state,
    };
    use super::{Entry, short};
    use crate::arrange;
    use crate::keymap::Mod;
    use crate::switcher::mac::{Window, hide};
    use crate::switcher::{self, AppInfo, Choice, Target};

    pub fn one(plan: &Plan, order: &Order) -> Result<String, String> {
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

    fn press(key: &str, mods: &[Mod]) {
        let act = Act::Key {
            key: key.into(),
            mods: mods.to_vec(),
        };
        state(|s| s.keys.push(act));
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
    state(|s| {
        let said = went.into_iter().enumerate();
        s.said = said
            .map(|(n, went)| Said {
                words: words(n).into(),
                went,
            })
            .collect();
    });
    match bar {
        Some("asks") => show(Bar::Asks(t!(
            "orders.ask_quit",
            apps = "Word, Excel, Spotify"
        ))),
        Some("done") => show(Bar::Done(t!("orders.sample_many").into())),
        Some("failed") => show(Bar::Failed(t!(
            "orders.unknown",
            word = "firefox",
            said = words(2)
        ))),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrange::{How, Step};

    const APPS: &[(&str, bool)] = &[
        ("Microsoft Edge", true),
        ("Brave Browser", true),
        ("Orca", true),
        ("Microsoft Word", true),
        ("Spotify", false),
        ("Captura de Pantalla", false),
        ("Música", false),
        ("Notas", true),
    ];
    const EDGE: usize = 0;
    const BRAVE: usize = 1;
    const ORCA: usize = 2;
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
            ("Cambia a Orca", vec![Order::Show(ORCA)]),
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
            ("Sube el volumen de Orca", Some("orca")),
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
                follow(&plan)
            });
            println!("{phrase}: {went:?}");
        }
    }
}
