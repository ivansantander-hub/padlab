//! What the Mac does whatever is in front: everyday keys, its settings, its files, your shortcuts,
//! what it can tell. A new thing it can do is a line in a table.

// It feeds the macOS backend; elsewhere it only builds.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::keymap::Mod::{self, Alt, Ctrl, Primary, Shift};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deed {
    Keys(&'static str, &'static [Mod]),
    Run(&'static [&'static str]),
    /// One that is asked first.
    Asks(&'static [&'static str]),
    /// The brightness key, up or down.
    Bright(bool),
    Folder(&'static str),
    Tell(Fact),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fact {
    Battery,
    Time,
    Date,
    Room,
}

const SCRIPT: &str = "/usr/bin/osascript";
const DARK: &str =
    "tell application \"System Events\" to tell appearance preferences to set dark mode to ";

/// How it is said, and what it does.
pub const DEEDS: &[(&str, Deed)] = &[
    (
        "copia|copiar|copialo|copia esto|copia eso|copy|copy this|copy that",
        Deed::Keys("c", &[Primary]),
    ),
    (
        "pega|pegar|pegalo|pega eso|pega aqui|paste|paste it",
        Deed::Keys("v", &[Primary]),
    ),
    (
        "pega sin formato|paste without format",
        Deed::Keys("v", &[Primary, Alt, Shift]),
    ),
    (
        "corta|cortar|cortalo|corta esto|cut|cut this",
        Deed::Keys("x", &[Primary]),
    ),
    (
        "deshacer|deshaz|deshazlo|deshaz eso|deshacer eso|undo|undo that",
        Deed::Keys("z", &[Primary]),
    ),
    (
        "rehacer|rehaz|rehazlo|redo",
        Deed::Keys("z", &[Primary, Shift]),
    ),
    (
        "selecciona todo|seleccionar todo|select all",
        Deed::Keys("a", &[Primary]),
    ),
    (
        "guarda|guardar|guardalo|guarda esto|guarda los cambios|save|save it|save this",
        Deed::Keys("s", &[Primary]),
    ),
    (
        "imprime|imprimir|imprime esto|print|print this",
        Deed::Keys("p", &[Primary]),
    ),
    (
        "borra la ultima palabra|borra una palabra|borra la palabra|delete the last word",
        Deed::Keys("backspace", &[Alt]),
    ),
    (
        "acerca la pagina|acercar|haz zoom|acerca|agranda la letra|agranda el texto|zoom in|bigger text",
        Deed::Keys("=", &[Primary]),
    ),
    (
        "aleja la pagina|alejar|quita zoom|aleja|achica la letra|achica el texto|zoom out|smaller text",
        Deed::Keys("-", &[Primary]),
    ),
    (
        "tamano normal|zoom normal|quita el zoom|reset zoom|actual size",
        Deed::Keys("0", &[Primary]),
    ),
    (
        "ventana nueva|nueva ventana|abre una ventana nueva|abre otra ventana|new window|open a new window",
        Deed::Keys("n", &[Primary]),
    ),
    (
        "ventana privada|ventana de incognito|abre una ventana privada|abre una ventana de incognito|nueva ventana de incognito|private window|incognito window|open a private window",
        Deed::Keys("n", &[Primary, Shift]),
    ),
    (
        "ve a la barra de direcciones|barra de direcciones|address bar",
        Deed::Keys("l", &[Primary]),
    ),
    (
        "pagina siguiente|ve adelante|ve hacia adelante|go forward|next page",
        Deed::Keys("]", &[Primary]),
    ),
    (
        "siguiente campo|campo siguiente|next field",
        Deed::Keys("tab", &[]),
    ),
    (
        "campo anterior|anterior campo|previous field",
        Deed::Keys("tab", &[Shift]),
    ),
    ("abre spotlight|spotlight", Deed::Keys("space", &[Primary])),
    (
        "abre los emojis|muestra los emojis|emojis",
        Deed::Keys("space", &[Primary, Ctrl]),
    ),
    (
        "siguiente escritorio|escritorio siguiente|escritorio de la derecha|next desktop",
        Deed::Keys("right", &[Ctrl]),
    ),
    (
        "anterior escritorio|escritorio anterior|escritorio de la izquierda|previous desktop",
        Deed::Keys("left", &[Ctrl]),
    ),
    (
        "mission control|muestra todas las ventanas|muestrame todas las ventanas|show all windows",
        Deed::Run(&["/usr/bin/open", "-a", "Mission Control"]),
    ),
    (
        "sube el brillo|subele el brillo|mas brillo|brightness up|turn the brightness up",
        Deed::Bright(true),
    ),
    (
        "baja el brillo|bajale el brillo|menos brillo|brightness down|turn the brightness down",
        Deed::Bright(false),
    ),
    (
        "modo oscuro|pon el modo oscuro|activa el modo oscuro|pon modo oscuro|dark mode|turn on dark mode",
        Deed::Run(&[SCRIPT, "-e", DARK, "true"]),
    ),
    (
        "modo claro|pon el modo claro|activa el modo claro|pon modo claro|quita el modo oscuro|desactiva el modo oscuro|light mode|turn off dark mode",
        Deed::Run(&[SCRIPT, "-e", DARK, "false"]),
    ),
    (
        "apaga la pantalla|apaga las pantallas|turn off the screen|turn off the display",
        Deed::Run(&["/usr/bin/pmset", "displaysleepnow"]),
    ),
    (
        "pon el protector de pantalla|protector de pantalla|salvapantallas|screen saver|start the screen saver",
        Deed::Run(&["/usr/bin/open", "-a", "ScreenSaverEngine"]),
    ),
    (
        "enciende el wifi|prende el wifi|activa el wifi|turn on the wifi|turn on wifi|turn wifi on",
        Deed::Run(&["wifi", "on"]),
    ),
    (
        "apaga el wifi|desactiva el wifi|quita el wifi|turn off the wifi|turn off wifi|turn wifi off",
        Deed::Asks(&["wifi", "off"]),
    ),
    (
        "duerme el mac|suspende el mac|pon el mac a dormir|suspende el computador|duerme el computador|put the mac to sleep|sleep the mac",
        Deed::Asks(&["/usr/bin/pmset", "sleepnow"]),
    ),
    (
        "reinicia el mac|reinicia el computador|reiniciar el mac|restart the mac|restart the computer",
        Deed::Asks(&[
            SCRIPT,
            "-e",
            "tell application \"System Events\" to restart",
        ]),
    ),
    (
        "apaga el mac|apaga el computador|apagar el mac|shut down the mac|turn off the mac",
        Deed::Asks(&[
            SCRIPT,
            "-e",
            "tell application \"System Events\" to shut down",
        ]),
    ),
    (
        "vacia la papelera|vaciar la papelera|vacia la basura|empty the trash",
        Deed::Asks(&[SCRIPT, "-e", "tell application \"Finder\" to empty trash"]),
    ),
    (
        "abre las descargas|abre descargas|abre la carpeta de descargas|abre la carpeta descargas|muestra las descargas|open downloads|open the downloads folder",
        Deed::Folder("Downloads"),
    ),
    (
        "abre mis documentos|abre la carpeta de documentos|abre la carpeta documentos|open documents|open the documents folder",
        Deed::Folder("Documents"),
    ),
    (
        "abre la carpeta del escritorio|abre la carpeta escritorio|open the desktop folder",
        Deed::Folder("Desktop"),
    ),
    (
        "abre las imagenes|abre la carpeta de imagenes|open the pictures folder",
        Deed::Folder("Pictures"),
    ),
    (
        "abre la papelera|abre la basura|open the trash",
        Deed::Folder(".Trash"),
    ),
    (
        "cuanta bateria tengo|cuanta bateria queda|cuanta bateria me queda|cuanta bateria hay|como va la bateria|nivel de bateria|how much battery do i have|how much battery is left|battery level",
        Deed::Tell(Fact::Battery),
    ),
    (
        "que hora es|dime la hora|que horas son|what time is it",
        Deed::Tell(Fact::Time),
    ),
    (
        "que dia es hoy|que dia es|que fecha es hoy|que fecha es|what day is it|what is the date",
        Deed::Tell(Fact::Date),
    ),
    (
        "cuanto espacio queda|cuanto espacio tengo|cuanto espacio me queda|cuanto disco queda|how much space is left|how much space do i have",
        Deed::Tell(Fact::Room),
    ),
];

/// The deed that a phrase begins with, the longest, and how many words say it.
pub fn deed_at(said: &[String]) -> Option<(usize, usize)> {
    let ways = DEEDS.iter().enumerate();
    let ways = ways.flat_map(|(at, (ways, _))| ways.split('|').map(move |way| (at, way)));
    ways.filter_map(|(at, way)| {
        let count = way.split(' ').count();
        let is = said.len() >= count && way.split(' ').eq(&said[..count]);
        is.then_some((at, count))
    })
    .max_by_key(|(_, count)| *count)
}

/// One way to say each deed in a language, to tell Claude what there is.
pub fn told() -> String {
    let first = |(ways, _): &(&'static str, Deed)| ways.split('|').next().unwrap_or_default();
    DEEDS.iter().map(first).collect::<Vec<_>>().join(", ")
}

/// The panes of the settings: how they are called, and their address.
const PANES: &[(&str, &str)] = &[
    ("wifi wi", "com.apple.wifi-settings-extension"),
    ("bluetooth", "com.apple.BluetoothSettings"),
    ("red redes network", "com.apple.Network-Settings.extension"),
    (
        "sonido audio volumen sound microfono altavoces parlantes",
        "com.apple.Sound-Settings.extension",
    ),
    (
        "pantalla pantallas monitor monitores brillo resolucion display displays",
        "com.apple.Displays-Settings.extension",
    ),
    (
        "bateria energia battery",
        "com.apple.Battery-Settings.extension",
    ),
    (
        "notificaciones notificacion notifications",
        "com.apple.Notifications-Settings.extension",
    ),
    (
        "concentracion molestar enfoque focus",
        "com.apple.Focus-Settings.extension",
    ),
    (
        "privacidad seguridad permisos privacy security",
        "com.apple.settings.PrivacySecurity.extension",
    ),
    (
        "teclado dictado keyboard",
        "com.apple.Keyboard-Settings.extension",
    ),
    ("trackpad touchpad", "com.apple.Trackpad-Settings.extension"),
    ("mouse raton", "com.apple.Mouse-Settings.extension"),
    ("fondo wallpaper", "com.apple.Wallpaper-Settings.extension"),
    (
        "apariencia tema oscuro appearance",
        "com.apple.Appearance-Settings.extension",
    ),
    (
        "dock escritorio desktop",
        "com.apple.Desktop-Settings.extension",
    ),
    (
        "control centro center",
        "com.apple.ControlCenter-Settings.extension",
    ),
    (
        "impresora impresoras escaner printer printers",
        "com.apple.Print-Scan-Settings.extension",
    ),
    (
        "almacenamiento espacio disco storage",
        "com.apple.settings.Storage",
    ),
    (
        "actualizacion actualizaciones update updates",
        "com.apple.Software-Update-Settings.extension",
    ),
    (
        "accesibilidad accessibility",
        "com.apple.Accessibility-Settings.extension",
    ),
    (
        "usuarios usuario users",
        "com.apple.Users-Groups-Settings.extension",
    ),
    (
        "inicio arranque login startup",
        "com.apple.LoginItems-Settings.extension",
    ),
    (
        "fecha hora date time",
        "com.apple.Date-Time-Settings.extension",
    ),
    (
        "idioma region language",
        "com.apple.Localization-Settings.extension",
    ),
    ("compartir sharing", "com.apple.Sharing-Settings.extension"),
    (
        "airdrop airplay handoff",
        "com.apple.AirDrop-Handoff-Settings.extension",
    ),
    ("bloqueo lock", "com.apple.Lock-Screen-Settings.extension"),
    ("huella touch", "com.apple.Touch-ID-Settings.extension"),
    (
        "mando mandos control controller",
        "com.apple.Game-Controller-Settings.extension",
    ),
    ("siri", "com.apple.Siri-Settings.extension"),
    (
        "cuentas correo accounts",
        "com.apple.Internet-Accounts-Settings.extension",
    ),
];

/// «The settings of the sound»: the address to open. Without a pane, all of them.
pub fn pane(words: &[String]) -> Option<&'static str> {
    use crate::arrange::has;
    const SETTINGS: &str =
        "ajustes ajuste configuracion configuraciones preferencias settings preferences";
    // What does not say which one.
    const AROUND: &str =
        "de del la el los las sistema system mac general the of for my mis mi panel fi";
    if !words.iter().any(|w| has(SETTINGS, w)) {
        return None;
    }
    let mut about = words.iter();
    let about: Vec<_> = about
        .by_ref()
        .filter(|w| !has(SETTINGS, w) && !has(AROUND, w))
        .collect();
    if about.is_empty() {
        return Some("");
    }
    let named = |names: &str| about.iter().any(|w| has(names, w));
    let found = PANES.iter().find(|(names, _)| named(names));
    found.map(|(_, address)| *address)
}

/// A file or a folder of yours.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub about: Vec<String>,
    pub folder: bool,
}

/// «The file budget 2026», «the folder Photos».
pub fn wanted(words: &[String]) -> Option<Wanted> {
    use crate::arrange::has;
    const FILE: &str = "archivo archivos documento file document pdf excel foto imagen";
    const FOLDER: &str = "carpeta folder";
    const AROUND: &str =
        "el la los las de del que se llama llamado llamada the called named un una mi my";
    let at = words.iter().position(|w| !has(AROUND, w))?;
    let folder = has(FOLDER, &words[at]);
    if !folder && !has(FILE, &words[at]) {
        return None;
    }
    let about = words[at + 1..].iter().filter(|w| !has(AROUND, w));
    let about: Vec<_> = about.cloned().collect();
    (!about.is_empty()).then_some(Wanted { about, folder })
}

/// «Run the shortcut Lights».
pub fn shortcut(words: &[String]) -> Option<Vec<String>> {
    let at = words
        .iter()
        .position(|w| crate::arrange::has("atajo shortcut", w))?;
    let about = words[at + 1..].to_vec();
    (at <= 2 && !about.is_empty()).then_some(about)
}

/// Runs something, for a while at most.
fn run(program: &str, arguments: &[&str], most: Duration) -> Result<String, String> {
    let failed = || t!("orders.did_not_go").to_string();
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|_| failed())?;
    let out = child.stdout.take();
    let read = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(mut out) = out {
            let _ = std::io::Read::read_to_string(&mut out, &mut text);
        }
        text
    });
    let since = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return read.join().map_err(|_| failed()),
            Ok(None) if since.elapsed() < most => std::thread::sleep(Duration::from_millis(15)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(failed());
            }
            _ => return Err(failed()),
        }
    }
}

const SOON: Duration = Duration::from_secs(8);

/// Does one that is not keys, and says how it went.
pub fn does(deed: Deed) -> Result<String, String> {
    let done = || t!("orders.key_pressed").to_string();
    match deed {
        Deed::Run(["wifi", on]) | Deed::Asks(["wifi", on]) => {
            let ports = run("/usr/sbin/networksetup", &["-listallhardwareports"], SOON)?;
            let mut lines = ports.lines().skip_while(|l| !l.ends_with("Wi-Fi")).skip(1);
            let device = lines.next().and_then(|l| l.strip_prefix("Device: "));
            let device = device.ok_or_else(|| t!("orders.did_not_go"))?;
            run(
                "/usr/sbin/networksetup",
                &["-setairportpower", device, on],
                SOON,
            )
            .map(|_| done())
        }
        Deed::Run([SCRIPT, "-e", DARK, on]) => {
            run(SCRIPT, &["-e", &format!("{DARK}{on}")], SOON).map(|_| done())
        }
        Deed::Run([program, rest @ ..]) | Deed::Asks([program, rest @ ..]) => {
            run(program, rest, SOON).map(|_| done())
        }
        Deed::Run([]) | Deed::Asks([]) | Deed::Keys(..) => Ok(done()),
        Deed::Bright(up) => {
            // NX_KEYTYPE_BRIGHTNESS_UP and _DOWN; one press is a sixteenth.
            for _ in 0..3 {
                crate::media::press(if up { 2 } else { 3 });
            }
            Ok(done())
        }
        Deed::Folder(name) => {
            let folder = crate::folders::home().join(name);
            run("/usr/bin/open", &[&folder.to_string_lossy()], SOON).map(|_| done())
        }
        Deed::Tell(fact) => tell(fact),
    }
}

fn tell(fact: Fact) -> Result<String, String> {
    let now = chrono::Local::now();
    match fact {
        Fact::Time => Ok(now.format("%H:%M").to_string()),
        Fact::Date => {
            use chrono::Datelike;
            let days: Vec<&str> = t!("orders.days").split(' ').collect();
            let months: Vec<&str> = t!("orders.months").split(' ').collect();
            let day = days[now.weekday().num_days_from_monday() as usize];
            let month = months[now.month0() as usize];
            Ok(t!(
                "orders.date",
                day = day,
                number = now.day(),
                month = month,
                year = now.year()
            ))
        }
        Fact::Battery => {
            let text = run("/usr/bin/pmset", &["-g", "batt"], SOON)?;
            let level = text
                .split_whitespace()
                .find_map(|w| w.trim_end_matches(';').strip_suffix('%'));
            let level = level.ok_or_else(|| t!("orders.no_battery"))?;
            Ok(if text.contains("AC Power") {
                t!("orders.battery_plugged", level = level)
            } else {
                t!("orders.battery", level = level)
            })
        }
        Fact::Room => {
            let text = run("/bin/df", &["-k", "/System/Volumes/Data"], SOON)?;
            let line = text
                .lines()
                .nth(1)
                .and_then(|l| l.split_whitespace().nth(3));
            let free: Option<u64> = line.and_then(|n| n.parse().ok());
            let free = free.ok_or_else(|| t!("orders.did_not_go"))?;
            Ok(t!("orders.room", free = free * 1024 / 1_000_000_000))
        }
    }
}

pub fn open_settings(pane: &str) -> Result<(), String> {
    let address = format!("x-apple.systempreferences:{pane}");
    let address = if pane.is_empty() {
        "-bcom.apple.systempreferences"
    } else {
        &address
    };
    run("/usr/bin/open", &[address], SOON).map(drop)
}

/// Opening one of these would run it.
fn runs(path: &Path) -> bool {
    const RUNS: &str = "app command sh zsh bash tool terminal pkg mpkg dmg scpt scptd applescript \
        workflow shortcut action jar py rb pl js html htm webloc inetloc fileloc mobileconfig prefpane \
        saver kext";
    let kind = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    crate::arrange::has(RUNS, &kind.to_lowercase()) || is_program(path)
}

#[cfg(unix)]
fn is_program(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let meta = path.metadata();
    meta.is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_program(_path: &Path) -> bool {
    false
}

/// Opens the file or the folder with that name. One that runs is only shown in Finder.
pub fn open_file(wanted: &Wanted) -> Result<String, String> {
    let mut query = String::from(if wanted.folder {
        "kMDItemContentType == 'public.folder'"
    } else {
        "kMDItemContentType != 'public.folder'"
    });
    for word in &wanted.about {
        // Only letters and digits get here, so nothing in it can end the quotes.
        let plain: String = word.chars().filter(|c| c.is_alphanumeric()).collect();
        query.push_str(&format!(" && kMDItemFSName == '*{plain}*'cd"));
    }
    let home = crate::folders::home();
    let found = run(
        "/usr/bin/mdfind",
        &["-onlyin", &home.to_string_lossy(), &query],
        SOON,
    )?;
    let hidden = |p: &Path| {
        let inside = p.strip_prefix(&home).unwrap_or(p);
        inside.components().any(|c| {
            let name = c.as_os_str().to_string_lossy();
            name.starts_with('.') || ["Library", "node_modules", "target"].contains(&name.as_ref())
        })
    };
    let paths = found.lines().map(PathBuf::from).filter(|p| !hidden(p));
    // The closest name; between equals, the last one changed.
    let best = paths.min_by_key(|p| {
        let name = p.file_stem().unwrap_or_default().to_string_lossy();
        let extra = crate::arrange::words(&name).len();
        let changed = p.metadata().and_then(|m| m.modified()).ok();
        (extra, std::cmp::Reverse(changed))
    });
    let about = wanted.about.join(" ");
    let best = best.ok_or_else(|| t!("orders.no_file", about = about))?;
    let path = best.to_string_lossy();
    if runs(&best) {
        run("/usr/bin/open", &["-R", &path], SOON)?;
    } else {
        run("/usr/bin/open", &[&path], SOON)?;
    }
    Ok(t!("orders.opened", app = crate::agents::file_name(&best)))
}

/// The shortcuts of the Shortcuts app.
pub fn shortcuts() -> Vec<String> {
    let list = run("/usr/bin/shortcuts", &["list"], SOON).unwrap_or_default();
    list.lines().map(str::to_string).collect()
}

pub fn run_shortcut(about: &[String]) -> Result<String, String> {
    const LONG: Duration = Duration::from_secs(60);
    let all = shortcuts();
    let fits = |name: &&String| crate::tabs::fits(about, name) >= 0.75;
    let name = all.iter().filter(fits).min_by_key(|n| n.len());
    let name = name.ok_or_else(|| t!("orders.no_shortcut", about = about.join(" ")))?;
    let out = run("/usr/bin/shortcuts", &["run", name], LONG)?;
    let out = out.trim();
    Ok(if out.is_empty() {
        t!("orders.key_pressed").into()
    } else {
        out.to_string()
    })
}

/// A key with others held, as «cmd+shift+t».
pub fn chord(text: &str) -> Option<(String, Vec<Mod>)> {
    let text = text.to_lowercase();
    let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();
    let key = match parts.pop()? {
        "enter" => "return",
        "esc" => "escape",
        key => key,
    };
    let known = crate::keymap::KEYS.iter().any(|(name, _, _)| *name == key);
    let mods: Option<Vec<Mod>> = parts
        .iter()
        .map(|m| match *m {
            "cmd" | "command" => Some(Primary),
            "shift" => Some(Shift),
            "ctrl" | "control" => Some(Ctrl),
            "alt" | "option" => Some(Alt),
            _ => None,
        })
        .collect();
    known
        .then(|| (key.to_string(), mods.unwrap_or_default()))
        .filter(|(_, m)| m.len() == parts.len())
}

/// Keys that send, erase or quit.
pub fn is_serious(key: &str, mods: &[Mod]) -> bool {
    match key {
        "return" => !mods.contains(&Shift),
        "backspace" | "delete" => mods.contains(&Primary),
        "q" => mods.contains(&Primary),
        // It copies there, but in a terminal it stops what runs.
        "c" | "d" | "z" => mods.contains(&Ctrl),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrange::words;

    #[test]
    fn deeds_are_said_once_and_as_they_are_heard() {
        let mut seen = std::collections::BTreeSet::new();
        for (ways, deed) in DEEDS {
            for way in ways.split('|') {
                assert_eq!(words(way).join(" "), way, "accents or capitals");
                assert!(seen.insert(way), "«{way}» twice");
            }
            if let Deed::Keys(key, _) = deed {
                assert!(crate::keymap::to_key(key).is_some(), "{key}");
            }
        }
        // The longest one wins.
        let (at, count) = deed_at(&words("Pega sin formato")).expect("it is one");
        assert_eq!(
            (DEEDS[at].1, count),
            (Deed::Keys("v", &[Primary, Alt, Shift]), 3)
        );
    }

    #[test]
    fn settings_files_and_shortcuts() {
        let of = |text: &str| pane(&words(text));
        assert_eq!(
            of("los ajustes de sonido"),
            Some("com.apple.Sound-Settings.extension")
        );
        assert_eq!(
            of("la configuración del Wi-Fi"),
            Some("com.apple.wifi-settings-extension")
        );
        assert_eq!(of("los ajustes del sistema"), Some(""));
        assert_eq!(of("los ajustes de Slack"), None);
        assert_eq!(of("Slack"), None);
        let file = wanted(&words("el archivo que se llama presupuesto 2026"));
        assert_eq!(
            file,
            Some(Wanted {
                about: words("presupuesto 2026"),
                folder: false
            })
        );
        assert!(wanted(&words("la carpeta Fotos")).is_some_and(|w| w.folder));
        assert_eq!(wanted(&words("Spotify")), None);
        assert_eq!(shortcut(&words("el atajo Luces")), Some(words("luces")));
        assert!(runs(Path::new("/tmp/x.command")) && !runs(Path::new("/tmp/x.pdf")));
    }

    #[test]
    fn chords() {
        assert_eq!(
            chord("cmd+shift+t"),
            Some(("t".into(), vec![Primary, Shift]))
        );
        assert_eq!(chord("Enter"), Some(("return".into(), vec![])));
        assert_eq!(chord("hyper+t"), None);
        assert_eq!(chord("cmd+foo"), None);
        assert!(is_serious("return", &[]) && is_serious("q", &[Primary]));
        assert!(!is_serious("t", &[Primary]));
    }

    /// Only reads: `cargo test -- --ignored tells_facts --nocapture`.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "asks this Mac"]
    fn tells_facts() {
        for fact in [Fact::Battery, Fact::Time, Fact::Date, Fact::Room] {
            println!("{fact:?}: {:?}", tell(fact));
        }
        println!("{} shortcuts", shortcuts().len());
    }
}
