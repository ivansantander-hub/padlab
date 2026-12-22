//! PadLab in the menu bar: a pad icon with the main switches, so closing the window keeps the
//! controller running, and an «open at login» item (a LaunchAgent that opens PadLab in the background).

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use eframe::egui;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

/// What the user picked in the menu.
pub enum Command {
    Open,
    ToggleController,
    ToggleHud,
    ToggleHaptics,
    ToggleLogin,
    Quit,
}

pub struct Tray {
    _icon: TrayIcon,
    status: MenuItem,
    usage: MenuItem,
    controller: CheckMenuItem,
    hud: CheckMenuItem,
    haptics: CheckMenuItem,
    open: MenuItem,
    login: CheckMenuItem,
    quit: MenuItem,
    /// The interface language the fixed items were last labelled in.
    lang: Cell<crate::i18n::Lang>,
    ids: Vec<(tray_icon::menu::MenuId, fn() -> Command)>,
    events: Receiver<MenuEvent>,
}

impl Tray {
    /// Puts the icon in the menu bar. Menu clicks wake the app (the window may be hidden).
    pub fn new(ctx: &egui::Context) -> Option<Self> {
        let status = MenuItem::new("PadLab", false, None);
        let usage = MenuItem::new(t!("tray.usage_none"), false, None);
        let controller = CheckMenuItem::new(t!("tray.controller_mode"), true, false, None);
        let hud = CheckMenuItem::new(t!("tray.show_actions"), true, false, None);
        let haptics = CheckMenuItem::new(t!("tray.claude_haptics"), true, false, None);
        let open = MenuItem::new(t!("tray.open"), true, None);
        let login = CheckMenuItem::new(t!("tray.open_at_login"), true, login_enabled(), None);
        let quit = MenuItem::new(t!("tray.quit"), true, None);
        let menu = Menu::new();
        menu.append_items(&[
            &status,
            &usage,
            &PredefinedMenuItem::separator(),
            &controller,
            &hud,
            &haptics,
            &PredefinedMenuItem::separator(),
            &open,
            &login,
            &PredefinedMenuItem::separator(),
            &quit,
        ])
        .ok()?;
        let ids: Vec<(tray_icon::menu::MenuId, fn() -> Command)> = vec![
            (open.id().clone(), || Command::Open),
            (controller.id().clone(), || Command::ToggleController),
            (hud.id().clone(), || Command::ToggleHud),
            (haptics.id().clone(), || Command::ToggleHaptics),
            (login.id().clone(), || Command::ToggleLogin),
            (quit.id().clone(), || Command::Quit),
        ];
        let (tx, events) = channel();
        let waker = ctx.clone();
        MenuEvent::set_event_handler(Some(move |event| {
            let _ = tx.send(event);
            waker.request_repaint();
        }));
        let icon = TrayIconBuilder::new()
            .with_icon(pad_icon())
            .with_icon_as_template(true)
            .with_tooltip("PadLab")
            .with_menu(Box::new(menu))
            .build()
            .ok()?;
        Some(Self {
            _icon: icon,
            status,
            usage,
            controller,
            hud,
            haptics,
            open,
            login,
            quit,
            lang: Cell::new(crate::i18n::lang()),
            ids,
            events,
        })
    }

    /// Menu picks since the last frame.
    pub fn commands(&self) -> Vec<Command> {
        self.events
            .try_iter()
            .filter_map(|event| {
                self.ids
                    .iter()
                    .find(|(id, _)| *id == event.id)
                    .map(|(_, make)| make())
            })
            .collect()
    }

    /// Keeps the check marks, the status line and the language of the labels in step with the
    /// settings.
    pub fn sync(&self, config: &crate::controller::Config, pad: Option<&str>) {
        let lang = crate::i18n::lang();
        if self.lang.get() != lang {
            self.lang.set(lang);
            self.controller.set_text(t!("tray.controller_mode"));
            self.hud.set_text(t!("tray.show_actions"));
            self.haptics.set_text(t!("tray.claude_haptics"));
            self.open.set_text(t!("tray.open"));
            self.login.set_text(t!("tray.open_at_login"));
            self.quit.set_text(t!("tray.quit"));
        }
        let status = match (config.enabled, pad) {
            (true, Some(name)) => t!("tray.status_active", name = name),
            (true, None) => t!("tray.status_waiting").to_string(),
            (false, _) => t!("tray.status_off").to_string(),
        };
        if self.status.text() != status {
            self.status.set_text(status);
        }
        let usage =
            crate::activity::today_line().unwrap_or_else(|| t!("tray.usage_none").to_string());
        if self.usage.text() != usage {
            self.usage.set_text(usage);
        }
        for (item, on) in [
            (&self.controller, config.enabled),
            (&self.hud, config.hud),
            (&self.haptics, config.claude_haptics),
            (&self.login, login_enabled()),
        ] {
            if item.is_checked() != on {
                item.set_checked(on);
            }
        }
    }
}

/// A pad silhouette as a template image (black with alpha; macOS tints it for the menu bar).
fn pad_icon() -> Icon {
    const W: usize = 44;
    const H: usize = 36;
    const SAMPLES: usize = 4;
    let inside = |x: f32, y: f32| -> bool {
        let rounded = |cx: f32, cy: f32, hw: f32, hh: f32, r: f32| {
            let dx = ((x - cx).abs() - (hw - r)).max(0.0);
            let dy = ((y - cy).abs() - (hh - r)).max(0.0);
            dx * dx + dy * dy <= r * r
        };
        let circle = |cx: f32, cy: f32, r: f32| (x - cx).powi(2) + (y - cy).powi(2) <= r * r;
        let body = rounded(22.0, 15.0, 17.0, 9.0, 8.0)
            || circle(11.5, 23.0, 7.5)
            || circle(32.5, 23.0, 7.5);
        let dpad = rounded(12.5, 15.0, 5.5, 1.6, 0.8) || rounded(12.5, 15.0, 1.6, 5.5, 0.8);
        let buttons = circle(29.5, 12.5, 2.2)
            || circle(34.0, 16.5, 2.2)
            || circle(25.0, 16.5, 2.2)
            || circle(29.5, 20.5, 2.2);
        body && !dpad && !buttons
    };
    let mut rgba = vec![0_u8; W * H * 4];
    for py in 0..H {
        for px in 0..W {
            let mut hits = 0;
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let x = px as f32 + (sx as f32 + 0.5) / SAMPLES as f32;
                    let y = py as f32 + (sy as f32 + 0.5) / SAMPLES as f32;
                    hits += usize::from(inside(x, y));
                }
            }
            let alpha = (hits * 255 / (SAMPLES * SAMPLES)) as u8;
            rgba[(py * W + px) * 4 + 3] = alpha;
        }
    }
    // The size is constant and the buffer matches it, so this cannot fail.
    Icon::from_rgba(rgba, W as u32, H as u32).unwrap_or_else(|_| unreachable!())
}

const AGENT: &str = "local.padlab.login";

fn agent_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(format!("Library/LaunchAgents/{AGENT}.plist")))
}

/// The PadLab.app this process runs from.
fn bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors()
        .nth(3)
        .filter(|p| p.extension().is_some_and(|e| e == "app"))
        .map(std::path::Path::to_path_buf)
}

pub fn login_enabled() -> bool {
    agent_path().is_some_and(|p| p.exists())
}

/// Turns «open at login» on or off. On: a LaunchAgent that opens PadLab in the background (only
/// the menu bar icon) when you log in.
pub fn set_login(on: bool) -> Result<(), String> {
    let path = agent_path().ok_or_else(|| t!("tray.home_not_found"))?;
    if !on {
        let _ = std::fs::remove_file(&path);
        return Ok(());
    }
    let app = bundle().ok_or_else(|| t!("tray.login_needs_bundle"))?;
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{AGENT}</string>
    <key>ProgramArguments</key>
    <array>
        <string>/usr/bin/open</string>
        <string>-g</string>
        <string>-a</string>
        <string>{}</string>
        <string>--args</string>
        <string>--background</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
</dict>
</plist>
"#,
        app.display()
    );
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, plist).map_err(|e| e.to_string())
}

/// With the window hidden PadLab lives only in the menu bar (no Dock icon); shown, it is a normal
/// app again.
pub fn set_dock_icon(visible: bool) {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    // SAFETY: NSApplication calls on the main thread (eframe's update runs there).
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if app.is_null() {
            return;
        }
        // NSApplicationActivationPolicyRegular = 0, Accessory = 1.
        let policy: isize = if visible { 0 } else { 1 };
        let _: bool = msg_send![app, setActivationPolicy: policy];
        if visible {
            let _: () = msg_send![app, activateIgnoringOtherApps: true];
        }
    }
}

/// Makes the main window opaque again. It is created transparent only so the shared GL surface has
/// an alpha channel for the overlays, but that left its title bar see-through.
pub fn opaque_window(cc: &eframe::CreationContext<'_>, color: egui::Color32) {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = cc.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return;
    };
    let view = appkit.ns_view.as_ptr().cast::<AnyObject>();
    let [r, g, b, _] = color.to_normalized_gamma_f32();
    // SAFETY: the view is eframe's live NSView, used on the main thread during app creation.
    unsafe {
        let window: *mut AnyObject = msg_send![view, window];
        if window.is_null() {
            return;
        }
        let background: *mut AnyObject = msg_send![
            class!(NSColor),
            colorWithSRGBRed: f64::from(r),
            green: f64::from(g),
            blue: f64::from(b),
            alpha: 1.0_f64
        ];
        let _: () = msg_send![window, setBackgroundColor: background];
        let _: () = msg_send![window, setOpaque: true];
    }
}
