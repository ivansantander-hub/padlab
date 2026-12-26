//! What the window in front holds — its buttons, links and fields, by their name — and using it.
//! It is read from the Accessibility tree, as in jump mode.

// It feeds the macOS backend; elsewhere it only builds.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

/// Between a menu and its command: «File › Save».
pub const MENU: &str = " › ";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Button,
    Link,
    Field,
    /// A password: nothing is ever written there.
    Secret,
    Check,
    Choice,
    Text,
}

/// Something in the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thing {
    pub kind: Kind,
    pub label: String,
    /// What a field has, or whether it is checked.
    pub value: String,
    /// A link that is a title: a video, a result.
    pub title: bool,
}

impl Thing {
    pub const fn can_be_pressed(&self) -> bool {
        !matches!(self.kind, Kind::Text)
    }

    /// Pressing it sends, pays, publishes or erases.
    pub fn is_serious(&self) -> bool {
        const SERIOUS: &str = "enviar envia envie send submit publicar publica publish post postear \
            comprar compra buy purchase pagar paga pay checkout pedido order borrar borra eliminar \
            elimina delete remove erase transferir transfer confirmar confirm firmar sign \
            desactivar deactivate merge fusionar reservar book solicitar registrarme desinstalar \
            uninstall apagar reiniciar restart shut vaciar empty salir quit logout restablecer \
            reset format";
        // Of a menu, only the command.
        let name = self.label.rsplit(MENU).next().unwrap_or_default();
        let words = crate::arrange::words(name);
        // A long text is the title of something, not what a button does.
        matches!(self.kind, Kind::Button | Kind::Link)
            && words.len() <= 6
            && words.iter().any(|w| crate::arrange::has(SERIOUS, w))
    }

    /// It sends or publishes, and does nothing else that is serious.
    pub fn only_sends(&self) -> bool {
        const SENDS: &str = "enviar envia envie send submit publicar publica publish post postear";
        let name = self.label.rsplit(MENU).next().unwrap_or_default();
        let words = crate::arrange::words(name);
        let sends = |w: &String| crate::arrange::has(SENDS, w);
        let rest = words.iter().filter(|w| !sends(w)).cloned();
        let rest = Self {
            label: rest.collect::<Vec<_>>().join(" "),
            ..self.clone()
        };
        self.is_serious() && words.iter().any(sends) && !rest.is_serious()
    }

    /// The search field of a page, and not the browser's own.
    pub fn is_page_search(&self) -> bool {
        let words = crate::arrange::words(&self.label);
        let own = "direccion direcciones address url pestanas tabs favoritos";
        self.is_search() && !words.iter().any(|w| crate::arrange::has(own, w))
    }

    pub fn is_search(&self) -> bool {
        const SEARCH: &str = "busca buscar busqueda buscador search direccion address url";
        let words = crate::arrange::words(&self.label);
        self.kind == Kind::Field && words.iter().any(|w| crate::arrange::has(SEARCH, w))
    }
}

/// The thing that a few words name best; between equals, the one with the shortest name.
pub fn best(about: &[String], things: &[Thing]) -> Option<usize> {
    const ENOUGH: f32 = 0.75;
    let score = |thing: &Thing| {
        let extra = crate::arrange::words(&thing.label).len() as f32;
        (crate::tabs::fits(about, &thing.label), extra)
    };
    let mut best: Option<(usize, f32, f32)> = None;
    for (at, thing) in things.iter().enumerate() {
        if !thing.can_be_pressed() || thing.label.is_empty() {
            continue;
        }
        let (fit, extra) = score(thing);
        let better = best.is_none_or(|(_, top, long)| {
            fit > top + 0.01 || ((fit - top).abs() <= 0.01 && extra < long)
        });
        if fit >= ENOUGH && better {
            best = Some((at, fit, extra));
        }
    }
    best.map(|(at, _, _)| at)
}

/// The button, link or command that is called exactly so: a whole phrase can be just its name.
pub fn exact(said: &[String], things: &[Thing]) -> Option<usize> {
    let bare = |words: Vec<String>| {
        let mut words = words;
        words.retain(|w| !crate::arrange::has("el la los las the un una a al", w));
        words
    };
    let said = bare(said.to_vec());
    let is = |t: &Thing| {
        let name = t.label.rsplit(MENU).next().unwrap_or_default();
        matches!(t.kind, Kind::Button | Kind::Link | Kind::Check)
            && bare(crate::arrange::words(name)) == said
    };
    (!said.is_empty()).then(|| things.iter().position(is))?
}

/// The titles in a page, in order: «the second video».
pub fn titled(things: &[Thing], count: usize) -> Option<usize> {
    let titles = things.iter().enumerate().filter(|(_, t)| t.title);
    titles.map(|(at, _)| at).nth(count.checked_sub(1)?)
}

#[cfg(target_os = "macos")]
pub(crate) use crate::jump::mac::{Page, read_menus, read_page};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrange::words;

    fn thing(kind: Kind, label: &str) -> Thing {
        Thing {
            kind,
            label: label.into(),
            value: String::new(),
            title: label.contains("vídeo"),
        }
    }

    #[test]
    fn finds_what_is_named() {
        let page = [
            thing(Kind::Text, "Suscribirme"),
            thing(Kind::Link, "Cómo suscribirme a un canal"),
            thing(Kind::Button, "Suscribirme"),
            thing(Kind::Button, "Botón de reproducción (k)"),
            thing(Kind::Link, "Un vídeo"),
            thing(Kind::Link, "Otro vídeo"),
            thing(Kind::Field, "Buscar"),
        ];
        let find = |text: &str| best(&words(text), &page);
        assert_eq!(find("suscribirme"), Some(2));
        assert_eq!(find("play"), Some(3));
        assert_eq!(find("carrito"), None);
        assert_eq!(titled(&page, 2), Some(5));
        assert_eq!(titled(&page, 3), None);
        let menus = [
            thing(Kind::Button, "Archivo › Exportar como PDF…"),
            thing(Kind::Button, "Edición › Eliminar"),
        ];
        assert_eq!(exact(&words("exporta como pdf"), &menus), None);
        assert_eq!(exact(&words("exportar como pdf"), &menus), Some(0));
        assert!(menus[1].is_serious() && !menus[0].is_serious());
    }

    #[test]
    fn what_cannot_be_undone_is_serious() {
        for (label, serious) in [
            ("Enviar", true),
            ("Pagar ahora", true),
            ("Delete account", true),
            ("Siguiente", false),
            (
                "Cómo enviar un paquete a otra ciudad sin pagar de más",
                false,
            ),
        ] {
            assert_eq!(thing(Kind::Button, label).is_serious(), serious, "{label}");
        }
    }

    /// Reads the window of an app that stays behind, and presses there without the mouse:
    /// `PADLAB_FRONT=<pid> PADLAB_PRESS="play" cargo test -- --ignored reads_a_window --nocapture`.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "reads a real window"]
    fn reads_a_window() {
        let _ = read_page(true);
        std::thread::sleep(std::time::Duration::from_millis(900));
        let since = std::time::Instant::now();
        let page = read_page(true).expect("it has a window");
        println!(
            "{} things in {:?}: {}",
            page.things.len(),
            since.elapsed(),
            page.title
        );
        for (at, thing) in page.things.iter().enumerate().take(60) {
            println!("  {at} {thing:?}");
        }
        let since = std::time::Instant::now();
        let menus = read_menus().expect("it has menus");
        println!("{} commands in {:?}", menus.things.len(), since.elapsed());
        for thing in menus.things.iter().take(12) {
            println!("  {}", thing.label);
        }
        let about = std::env::var("PADLAB_PRESS").unwrap_or_default();
        if let Some(at) = best(&words(&about), &page.things) {
            println!("press {at}: {}", page.press(at));
        }
    }

    #[test]
    fn sending_is_not_paying_nor_erasing() {
        let button = |label: &str| Thing {
            kind: Kind::Button,
            label: label.into(),
            value: String::new(),
            title: false,
        };
        assert!(button("Enviar mensaje").only_sends());
        for other in ["Enviar pago ahora paga", "Submit order", "Eliminar", "Hola"] {
            assert!(!button(other).only_sends(), "{other}");
        }
    }

    #[test]
    fn the_search_of_a_page_is_not_the_address_bar() {
        let field = |label: &str| Thing {
            kind: Kind::Field,
            label: label.into(),
            value: String::new(),
            title: false,
        };
        assert!(field("Buscar en la tienda").is_page_search());
        assert!(!field("Barra de direcciones y de búsqueda").is_page_search());
        assert!(!field("Nombre").is_page_search());
    }
}
