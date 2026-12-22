//! The «Controller» tab: turn the pad into keyboard and mouse, pick a profile, see and edit every
//! binding (click a row to change it, «+ Añadir botón» to bind a free button).

use std::time::Duration;

use eframe::egui::{self, Align2, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

use super::{GUTTER, TesterApp, place};
use crate::controller::{accessibility_granted, open_accessibility_settings};
use crate::input::Control;
use crate::keymap::{self, Act, Binding, KEYS, KINDS, Mod, Profile, RESERVED};
use crate::ui::theme::{
    self, ACCENT, AMBER, BORDER, CYAN, FAINT, GREEN, MUTED, PANEL_HI, RED, TEXT, WELL,
};
use crate::ui::widgets;

/// Reopens the app (macOS only applies a new Accessibility grant to a fresh process).
fn relaunch() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    // …/PadLab.app/Contents/MacOS/padlab → …/PadLab.app; outside a bundle, rerun the binary.
    let bundle = exe
        .ancestors()
        .nth(3)
        .filter(|p| p.extension().is_some_and(|e| e == "app"));
    let target = bundle.map_or_else(|| exe.clone(), std::path::Path::to_path_buf);
    let command = if bundle.is_some() {
        format!("sleep 0.6; open {:?}", target)
    } else {
        format!("sleep 0.6; {:?} &", target)
    };
    if std::process::Command::new("sh")
        .arg("-c")
        .arg(command)
        .spawn()
        .is_ok()
    {
        std::process::exit(0);
    }
}

/// The binding being edited in the dialog.
pub(super) struct MapEdit {
    layer: bool,
    control: Control,
    /// A button that had no binding in this layer yet (the dialog lets you pick which).
    is_new: bool,
    label: String,
    /// The label was typed in this dialog; otherwise it follows the action (or keeps the saved
    /// label while the action is unchanged).
    label_touched: bool,
    act: Act,
    /// What the button had when the dialog opened.
    original: Option<(String, Act)>,
    /// Waiting for a key (or shortcut) on the keyboard.
    capturing: bool,
}

impl MapEdit {
    fn open(profile: &Profile, layer: bool, control: Control) -> Self {
        let list = if layer { &profile.layer } else { &profile.base };
        match list.iter().find(|b| b.control == control) {
            Some(b) => Self {
                layer,
                control,
                is_new: false,
                label: b.label.clone(),
                label_touched: false,
                act: b.act.clone(),
                original: Some((b.label.clone(), b.act.clone())),
                capturing: false,
            },
            None => {
                let act = Act::of_kind("key");
                Self {
                    layer,
                    control,
                    is_new: true,
                    label: act.describe(),
                    label_touched: false,
                    act,
                    original: None,
                    capturing: false,
                }
            }
        }
    }
}

/// Buttons a layer can still take (not bound there yet, and not reserved).
fn free_controls(profile: &Profile, layer: bool) -> Vec<Control> {
    let list = if layer { &profile.layer } else { &profile.base };
    Control::ALL
        .into_iter()
        .filter(|c| !RESERVED.contains(c) && !list.iter().any(|b| b.control == *c))
        .collect()
}

/// The stored key name for a key pressed on the keyboard.
fn key_name(key: egui::Key) -> Option<&'static str> {
    use egui::Key as K;
    Some(match key {
        K::Enter => "return",
        K::Escape => "escape",
        K::Space => "space",
        K::Tab => "tab",
        K::Backspace => "backspace",
        K::Delete => "delete",
        K::ArrowUp => "up",
        K::ArrowDown => "down",
        K::ArrowLeft => "left",
        K::ArrowRight => "right",
        K::PageUp => "page_up",
        K::PageDown => "page_down",
        K::Home => "home",
        K::End => "end",
        K::Minus => "-",
        K::Equals | K::Plus => "=",
        K::OpenBracket => "[",
        K::CloseBracket => "]",
        K::Backslash => "\\",
        K::Semicolon => ";",
        K::Quote => "'",
        K::Comma => ",",
        K::Period => ".",
        K::Slash => "/",
        K::Backtick => "`",
        K::F1 => "f1",
        K::F2 => "f2",
        K::F3 => "f3",
        K::F4 => "f4",
        K::F5 => "f5",
        K::F6 => "f6",
        K::F7 => "f7",
        K::F8 => "f8",
        K::F9 => "f9",
        K::F10 => "f10",
        K::F11 => "f11",
        K::F12 => "f12",
        other => {
            let name = other.name();
            return KEYS
                .iter()
                .find(|(n, _, _)| n.len() == 1 && n.eq_ignore_ascii_case(name))
                .map(|(n, _, _)| *n);
        }
    })
}

fn mods_of(m: egui::Modifiers) -> Vec<Mod> {
    let mut mods = Vec::new();
    if m.mac_cmd || (!cfg!(target_os = "macos") && m.command) {
        mods.push(Mod::Primary);
    }
    if m.ctrl && cfg!(target_os = "macos") {
        mods.push(Mod::Ctrl);
    }
    if m.alt {
        mods.push(Mod::Alt);
    }
    if m.shift {
        mods.push(Mod::Shift);
    }
    mods
}

/// The first key (with its modifiers) pressed this frame. ⌘C/⌘X/⌘V arrive as clipboard events.
fn captured(ctx: &egui::Context) -> Option<(String, Vec<Mod>)> {
    ctx.input(|i| {
        i.events.iter().find_map(|event| match event {
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => key_name(*key).map(|name| (name.to_string(), mods_of(*modifiers))),
            egui::Event::Copy => Some(("c".into(), vec![Mod::Primary])),
            egui::Event::Cut => Some(("x".into(), vec![Mod::Primary])),
            egui::Event::Paste(_) => Some(("v".into(), vec![Mod::Primary])),
            _ => None,
        })
    })
}

/// A key drawn as a keycap.
fn keycap(ui: &mut Ui, text: &str) -> egui::Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), theme::semibold(13.0), TEXT);
    let size = Vec2::new((galley.size().x + 18.0).max(30.0), 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let fill = if response.hovered() {
        RED.gamma_multiply(0.4)
    } else {
        PANEL_HI
    };
    ui.painter().rect_filled(rect, 7.0, fill);
    ui.painter()
        .rect_stroke(rect, 7.0, Stroke::new(1.0_f32, BORDER), StrokeKind::Inside);
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, TEXT);
    response
}

/// A dropdown of every key; returns the one picked this frame.
fn key_menu(ui: &mut Ui, id: &str, shown: &str) -> Option<String> {
    let mut picked = None;
    egui::ComboBox::from_id_salt(id)
        .width(150.0)
        .selected_text(shown)
        .height(320.0)
        .show_ui(ui, |ui| {
            for (name, label, _) in KEYS {
                if ui.selectable_label(false, *label).clicked() {
                    picked = Some((*name).to_string());
                }
            }
        });
    picked
}

fn elide(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let cut: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

/// What the dialog decided this frame.
enum Outcome {
    Keep,
    Save,
    Remove,
    Cancel,
}

fn act_hint(act: &Act) -> &'static str {
    match act {
        Act::Click { .. } => "Se mantiene mientras mantienes el botón, así puedes arrastrar.",
        Act::VoiceToggle => {
            "Un toque empieza a mantener Espacio (la voz de Claude Code escucha) y otro lo suelta."
        }
        Act::Dictation => "Pulsa el atajo del Dictado de macOS (Ctrl+Opt+D).",
        Act::VoiceControl => "Activa o apaga el Control por voz de macOS (Opt+Cmd+F5).",
        Act::JumpMode => "La cruceta salta entre botones y enlaces; A hace clic y B sale.",
        Act::AppSwitch => "Un toque vuelve a la app anterior.",
        Act::WindowCycle => "Pasa a la siguiente ventana de la misma app.",
        _ => "",
    }
}

/// The edit dialog. Returns what to do with the binding.
fn edit_dialog(ctx: &egui::Context, edit: &mut MapEdit, free: &[Control]) -> Outcome {
    if edit.capturing
        && let Some((key, mods)) = captured(ctx)
    {
        match &mut edit.act {
            Act::Key { key: k, mods: m } => {
                *k = key;
                *m = mods;
            }
            Act::Seq { keys } => keys.push(key),
            _ => {}
        }
        edit.capturing = false;
    }
    let mut outcome = Outcome::Keep;
    let modal = egui::Modal::new(egui::Id::new("map-edit")).show(ctx, |ui| {
        ui.set_width(470.0);
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
        let layer = if edit.layer {
            "Manteniendo LT"
        } else {
            "Normal"
        };
        let title = if edit.is_new {
            "Añadir botón".to_string()
        } else {
            format!("Botón {} · {layer}", edit.control.label())
        };
        ui.label(RichText::new(title).font(theme::heavy(19.0)));
        if edit.is_new {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Botón").color(MUTED));
                egui::ComboBox::from_id_salt("map-edit-control")
                    .selected_text(edit.control.label())
                    .show_ui(ui, |ui| {
                        for control in free {
                            ui.selectable_value(&mut edit.control, *control, control.label());
                        }
                    });
                ui.label(RichText::new(format!("· {layer}")).color(MUTED));
            });
        }
        match edit.control {
            Control::Lb => widgets::faint_text(
                ui,
                "Esto es lo que hace un toque. Mantener LB sigue abriendo el selector de apps.",
            ),
            Control::View | Control::Menu => widgets::faint_text(
                ui,
                "Vista + Menú a la vez siguen activando o apagando el modo; solos hacen esto.",
            ),
            _ => {}
        }

        ui.add_space(4.0);
        ui.label(
            RichText::new("Acción")
                .font(theme::semibold(13.0))
                .color(MUTED),
        );
        let kind = edit.act.kind();
        let kind_label = KINDS
            .iter()
            .find(|(k, _)| *k == kind)
            .map_or("", |(_, label)| label);
        egui::ComboBox::from_id_salt("map-edit-kind")
            .width(320.0)
            .selected_text(kind_label)
            .show_ui(ui, |ui| {
                for (k, label) in KINDS {
                    if ui.selectable_label(k == kind, label).clicked() && k != kind {
                        edit.act = Act::of_kind(k);
                        edit.capturing = false;
                    }
                }
            });

        match &mut edit.act {
            Act::Key { key, mods } => {
                ui.horizontal(|ui| {
                    for m in Mod::ALL {
                        let on = mods.contains(&m);
                        let text = RichText::new(m.symbol()).font(theme::semibold(14.0));
                        if ui
                            .selectable_label(on, text)
                            .on_hover_text("Modificador")
                            .clicked()
                        {
                            if on {
                                mods.retain(|x| *x != m);
                            } else {
                                mods.push(m);
                            }
                        }
                    }
                    ui.label(RichText::new("+").color(MUTED));
                    if let Some(picked) = key_menu(ui, "map-edit-key", &keymap::key_label(key)) {
                        *key = picked;
                    }
                });
            }
            Act::Seq { keys } => {
                ui.horizontal_wrapped(|ui| {
                    let mut remove = None;
                    for (i, k) in keys.iter().enumerate() {
                        if keycap(ui, &keymap::key_label(k))
                            .on_hover_text("Clic para quitarla")
                            .clicked()
                        {
                            remove = Some(i);
                        }
                    }
                    if let Some(i) = remove {
                        keys.remove(i);
                    }
                    if keys.is_empty() {
                        widgets::faint_text(ui, "Sin teclas todavía.");
                    }
                });
                if let Some(picked) = key_menu(ui, "map-edit-seq", "Añadir tecla…") {
                    keys.push(picked);
                }
            }
            Act::Text { text, enter } => {
                ui.add(
                    egui::TextEdit::singleline(text)
                        .hint_text("Por ejemplo /compact")
                        .desired_width(f32::INFINITY),
                );
                ui.checkbox(enter, "Pulsar Enter al final");
            }
            other => {
                let hint = act_hint(other);
                if !hint.is_empty() {
                    widgets::faint_text(ui, hint);
                }
            }
        }
        if matches!(edit.act, Act::Key { .. } | Act::Seq { .. }) {
            ui.horizontal(|ui| {
                if edit.capturing {
                    ui.label(
                        RichText::new("Pulsa la tecla o el atajo en el teclado…")
                            .font(theme::semibold(13.5))
                            .color(CYAN),
                    );
                    if ui.button("Cancelar").clicked() {
                        edit.capturing = false;
                    }
                } else if widgets::ghost_button(ui, "Capturar del teclado", Vec2::new(190.0, 32.0))
                    .clicked()
                {
                    edit.capturing = true;
                }
            });
            if !edit.capturing {
                widgets::faint_text(
                    ui,
                    "Algunos atajos los toma macOS antes que PadLab (Cmd+Tab, Cmd+Espacio): elígelos con los selectores.",
                );
            }
        }

        if !edit.label_touched {
            edit.label = match &edit.original {
                Some((label, act)) if *act == edit.act => label.clone(),
                _ => edit.act.describe(),
            };
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new("Texto que se muestra")
                .font(theme::semibold(13.0))
                .color(MUTED),
        );
        if ui
            .add(egui::TextEdit::singleline(&mut edit.label).desired_width(f32::INFINITY))
            .changed()
        {
            edit.label_touched = !edit.label.trim().is_empty();
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let filled = match &edit.act {
                Act::Seq { keys } => !keys.is_empty(),
                Act::Text { text, enter } => !text.is_empty() || *enter,
                _ => true,
            };
            let valid = filled && !(edit.is_new && free.is_empty());
            ui.add_enabled_ui(valid, |ui| {
                if widgets::primary_button(ui, "Guardar", Vec2::new(120.0, 36.0), ACCENT).clicked()
                {
                    outcome = Outcome::Save;
                }
            });
            if widgets::ghost_button(ui, "Cancelar", Vec2::new(110.0, 36.0)).clicked() {
                outcome = Outcome::Cancel;
            }
            if !edit.is_new
                && widgets::ghost_button(ui, "Quitar del mapa", Vec2::new(150.0, 36.0)).clicked()
            {
                outcome = Outcome::Remove;
            }
        });
    });
    // Escape is a key you may want to capture, so it only closes the dialog when not capturing.
    if modal.should_close() && !edit.capturing && matches!(outcome, Outcome::Keep) {
        outcome = Outcome::Cancel;
    }
    outcome
}

impl TesterApp {
    /// Hook status, read from disk at most every few seconds.
    fn hooks_status(&mut self) -> (usize, usize) {
        match self.hooks_checked {
            Some((at, status)) if at.elapsed() < Duration::from_secs(5) => status,
            _ => {
                let status = crate::claude_hooks::status();
                self.hooks_checked = Some((std::time::Instant::now(), status));
                status
            }
        }
    }

    pub(super) fn controller_view(&mut self, ui: &mut Ui, area: Rect) {
        let Ok(mut config) = self.controller.config.lock().map(|c| c.clone()) else {
            return;
        };
        let status = self
            .controller
            .status
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default();
        let before = config.clone();
        let granted = accessibility_granted();
        let mut profiles: Vec<Profile> = self.controller.profiles().as_ref().clone();
        let profiles_before = profiles.clone();
        config.profile = config.profile.min(profiles.len().saturating_sub(1));

        let side_w = 430.0;
        let side = Rect::from_min_size(area.min, Vec2::new(side_w, area.height()));
        place(ui, side, |ui| {
            widgets::card(ui, side.size(), "Modo mando", |ui| {
                ui.label(RichText::new("Maneja tu Mac con el control").font(theme::heavy(22.0)));
                ui.label(
                    RichText::new("Los botones se vuelven teclas, el stick derecho mueve el mouse y el izquierdo hace scroll. Funciona aunque esta ventana no esté al frente.")
                        .font(theme::regular(13.5))
                        .color(MUTED),
                );
                ui.add_space(10.0);
                let label = if config.enabled { "Activo" } else { "Apagado" };
                widgets::toggle(ui, &mut config.enabled, label);
                widgets::faint_text(
                    ui,
                    "Vista + Menú a la vez lo activa o lo apaga desde el control.",
                );
                ui.add_space(6.0);
                if granted {
                    widgets::pill(ui, GREEN, "Permiso de Accesibilidad concedido");
                } else {
                    widgets::pill(ui, AMBER, "Falta el permiso de Accesibilidad");
                    ui.add_space(4.0);
                    widgets::faint_text(
                        ui,
                        "macOS lo exige para que una app pulse teclas y mueva el mouse. Activa «PadLab» en la lista y luego reinicia PadLab: macOS solo aplica el permiso al reabrir la app.",
                    );
                    ui.horizontal(|ui| {
                        if widgets::primary_button(
                            ui,
                            "Dar permiso",
                            Vec2::new(150.0, 38.0),
                            ACCENT,
                        )
                        .clicked()
                        {
                            open_accessibility_settings();
                        }
                        if widgets::ghost_button(ui, "Reiniciar PadLab", Vec2::new(170.0, 38.0))
                            .clicked()
                        {
                            relaunch();
                        }
                    });
                }
                ui.add_space(10.0);
                ui.label(
                    RichText::new("Perfil")
                        .font(theme::semibold(13.0))
                        .color(MUTED),
                );
                let names: Vec<&str> = profiles.iter().map(|p| p.name.as_str()).collect();
                if let Some(i) =
                    widgets::segmented(ui, &names, config.profile, ui.available_width())
                {
                    config.profile = i;
                }
                if let Some(profile) = profiles.get(config.profile) {
                    widgets::faint_text(ui, &profile.description);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Mouse")
                            .font(theme::semibold(13.0))
                            .color(MUTED),
                    );
                    ui.add(
                        egui::Slider::new(&mut config.mouse_speed, 300.0..=3000.0)
                            .custom_formatter(|v, _| format!("{v:.0} px/s")),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Scroll")
                            .font(theme::semibold(13.0))
                            .color(MUTED),
                    );
                    ui.add(
                        egui::Slider::new(&mut config.scroll_speed, 4.0..=60.0)
                            .custom_formatter(|v, _| format!("{v:.0} líneas/s")),
                    );
                });
                ui.add_space(6.0);
                widgets::toggle(ui, &mut config.hud, "Mostrar cada acción en pantalla");
                widgets::toggle(
                    ui,
                    &mut config.pause_media,
                    "Pausar la música mientras hablas con Y",
                );
                widgets::toggle(
                    ui,
                    &mut config.claude_haptics,
                    "Vibrar cuando Claude termina o te necesita",
                );
                if config.claude_haptics {
                    let (ready, total) = self.hooks_status();
                    if total > 0 && ready == total {
                        widgets::faint_text(
                            ui,
                            "Conectado a Claude Code: dos toques al terminar, tres cuando te pide algo.",
                        );
                    } else if widgets::ghost_button(
                        ui,
                        "Conectar con Claude Code",
                        Vec2::new(220.0, 34.0),
                    )
                    .on_hover_text(
                        "Añade los hooks Stop y Notification a tu configuración de Claude Code",
                    )
                    .clicked()
                    {
                        match crate::claude_hooks::install() {
                            Ok(_) => self.toast(
                                "Listo: abre una sesión nueva de Claude Code para que lo tome."
                                    .into(),
                                true,
                            ),
                            Err(error) => self.toast(error, false),
                        }
                        self.hooks_checked = None;
                    }
                }
                ui.add_space(10.0);
                let (text, color) = match (&status.error, &status.last) {
                    (Some(error), _) => (error.clone(), RED),
                    _ if config.enabled && status.game => (
                        "En pausa: hay un juego al frente y el control es suyo.".to_string(),
                        MUTED,
                    ),
                    (None, Some((label, at))) if at.elapsed() < Duration::from_secs(4) => {
                        (format!("Último: {label}"), CYAN)
                    }
                    _ if config.enabled => ("Esperando el control…".to_string(), MUTED),
                    _ => ("Apagado: el control no envía teclas.".to_string(), FAINT),
                };
                ui.label(RichText::new(text).font(theme::semibold(13.5)).color(color));
                if status.voice && config.enabled {
                    widgets::pill(ui, RED, "Micrófono de Claude escuchando · Y para parar");
                }
                if status.layer && config.enabled {
                    widgets::pill(ui, ACCENT, "Capa LT activa");
                }
            });
        });

        let map = Rect::from_min_max(Pos2::new(side.right() + GUTTER, area.top()), area.max);
        let layer_active = status.layer && config.enabled;
        let index = config.profile;
        let mut open_edit: Option<(bool, Option<Control>)> = None;
        let mut action: Option<&'static str> = None;
        let pressed = &self.state.pressed;
        place(ui, map, |ui| {
            widgets::card(ui, map.size(), "Mapa de botones", |ui| {
                let can_delete = profiles.len() > 1;
                let Some(profile) = profiles.get_mut(index) else {
                    return;
                };
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut profile.name)
                            .font(theme::semibold(15.0))
                            .desired_width(220.0),
                    )
                    .on_hover_text("Nombre del perfil");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let buttons: [(&str, &str, f32); 4] = [
                            ("json", "Abrir JSON", 104.0),
                            ("reset", "Restablecer", 112.0),
                            ("delete", "Eliminar", 90.0),
                            ("duplicate", "Duplicar", 92.0),
                        ];
                        for (id, text, w) in buttons {
                            let enabled = id != "delete" || can_delete;
                            ui.add_enabled_ui(enabled, |ui| {
                                if widgets::ghost_button(ui, text, Vec2::new(w, 30.0)).clicked() {
                                    action = Some(id);
                                }
                            });
                        }
                    });
                });
                widgets::faint_text(
                    ui,
                    "Clic en un botón para cambiar lo que hace; «+ Añadir botón» para uno libre.",
                );
                ui.add_space(6.0);
                let column_w = (ui.available_width() - GUTTER - 10.0) / 2.0;
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    for (title, layer, active) in [
                        ("Normal", false, !layer_active),
                        ("Manteniendo LT", true, layer_active),
                    ] {
                        let bindings: &Vec<Binding> =
                            if layer { &profile.layer } else { &profile.base };
                        ui.allocate_ui_with_layout(
                            Vec2::new(column_w, 0.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.label(
                                    RichText::new(title)
                                        .font(theme::semibold(14.0))
                                        .color(if active { TEXT } else { MUTED }),
                                );
                                ui.add_space(4.0);
                                if bindings.is_empty() {
                                    widgets::faint_text(ui, "Sin capa en este perfil.");
                                }
                                for binding in bindings {
                                    if binding_row(ui, binding, column_w, active && pressed.contains(&binding.control)) {
                                        open_edit = Some((layer, Some(binding.control)));
                                    }
                                }
                                ui.add_space(4.0);
                                if !free_controls(profile, layer).is_empty()
                                    && ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new("+ Añadir botón")
                                                    .font(theme::semibold(13.0))
                                                    .color(CYAN),
                                            )
                                            .sense(Sense::click()),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                {
                                    open_edit = Some((layer, None));
                                }
                                if layer {
                                    ui.add_space(10.0);
                                    widgets::faint_text(ui, "Siempre: stick derecho = mouse · stick izquierdo = scroll · LT = capa · mantener LB = selector · Vista + Menú = activar o apagar.");
                                }
                            },
                        );
                    }
                });
                    });
            });
        });

        match action {
            Some("duplicate") => {
                if let Some(mut copy) = profiles.get(index).cloned() {
                    copy.name = format!("{} (copia)", copy.name);
                    profiles.push(copy);
                    config.profile = profiles.len() - 1;
                }
            }
            Some("delete") if profiles.len() > 1 => {
                profiles.remove(index);
                config.profile = index.saturating_sub(1);
            }
            Some("reset") => {
                let name = profiles.get(index).map(|p| p.name.clone());
                let default = keymap::default_profiles()
                    .into_iter()
                    .find(|d| Some(&d.name) == name.as_ref());
                match default {
                    Some(default) => {
                        profiles[index] = default;
                        self.toast("Perfil restablecido".into(), true);
                    }
                    None => self.toast(
                        "Este perfil es tuyo: no tiene valores de fábrica.".into(),
                        false,
                    ),
                }
            }
            Some("json") => {
                keymap::save(&profiles);
                if let Some(path) = keymap::file() {
                    let _ = std::process::Command::new("open")
                        .arg("-t")
                        .arg(path)
                        .spawn();
                }
                self.toast("Guarda el archivo y PadLab lo aplica solo.".into(), true);
            }
            _ => {}
        }
        if let Some((layer, control)) = open_edit
            && let Some(profile) = profiles.get(index)
        {
            let control = control.or_else(|| free_controls(profile, layer).first().copied());
            if let Some(control) = control {
                self.map_edit = Some(MapEdit::open(profile, layer, control));
            }
        }
        if let Some(mut edit) = self.map_edit.take() {
            let free = profiles
                .get(index)
                .map(|p| free_controls(p, edit.layer))
                .unwrap_or_default();
            match edit_dialog(ui.ctx(), &mut edit, &free) {
                Outcome::Keep => self.map_edit = Some(edit),
                Outcome::Cancel => {}
                Outcome::Save => {
                    if let Some(profile) = profiles.get_mut(index) {
                        let label = if edit.label.trim().is_empty() {
                            edit.act.describe()
                        } else {
                            edit.label.trim().to_string()
                        };
                        profile.set(
                            edit.layer,
                            Binding {
                                control: edit.control,
                                label,
                                act: edit.act,
                            },
                        );
                        self.toast("Botón guardado".into(), true);
                    }
                }
                Outcome::Remove => {
                    if let Some(profile) = profiles.get_mut(index) {
                        profile.remove(edit.layer, edit.control);
                        self.toast("Botón quitado del mapa".into(), true);
                    }
                }
            }
        }

        if profiles != profiles_before && !profiles.is_empty() {
            self.controller.set_profiles(profiles);
        }
        if config.enabled != before.enabled
            || config.profile != before.profile
            || config.hud != before.hud
            || config.pause_media != before.pause_media
            || config.claude_haptics != before.claude_haptics
            || (config.mouse_speed - before.mouse_speed).abs() > f32::EPSILON
            || (config.scroll_speed - before.scroll_speed).abs() > f32::EPSILON
        {
            if config.enabled != before.enabled {
                let text = if config.enabled {
                    "Modo mando activo"
                } else {
                    "Modo mando apagado"
                };
                self.toast(text.into(), true);
            }
            config.save();
            if let Ok(mut shared) = self.controller.config.lock() {
                *shared = config;
            }
        }
    }
}

/// One row of the map; returns whether it was clicked (to edit it).
fn binding_row(ui: &mut Ui, binding: &Binding, width: f32, live: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::click());
    let hovered = response.hovered();
    let fill = if live {
        ACCENT.gamma_multiply(0.25)
    } else if hovered {
        PANEL_HI
    } else {
        WELL
    };
    ui.painter().rect_filled(rect, 8.0, fill);
    let key = Rect::from_min_size(rect.min + Vec2::new(5.0, 4.0), Vec2::new(58.0, 22.0));
    ui.painter()
        .rect_filled(key, 6.0, if live { ACCENT } else { PANEL_HI });
    ui.painter()
        .rect_stroke(key, 6.0, Stroke::new(1.0_f32, BORDER), StrokeKind::Inside);
    ui.painter().text(
        key.center(),
        Align2::CENTER_CENTER,
        binding.control.label(),
        theme::semibold(12.0),
        TEXT,
    );
    let max_chars = ((width - 100.0) / 7.0) as usize;
    ui.painter().text(
        Pos2::new(key.right() + 12.0, rect.center().y),
        Align2::LEFT_CENTER,
        elide(&binding.label, max_chars),
        theme::regular(13.0),
        if live || hovered { TEXT } else { MUTED },
    );
    if hovered {
        ui.painter().text(
            Pos2::new(rect.right() - 10.0, rect.center().y),
            Align2::RIGHT_CENTER,
            "Editar",
            theme::semibold(12.0),
            CYAN,
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(binding.act.describe())
        .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_keys_map_to_stored_names() {
        assert_eq!(key_name(egui::Key::A), Some("a"));
        assert_eq!(key_name(egui::Key::Num7), Some("7"));
        assert_eq!(key_name(egui::Key::Enter), Some("return"));
        assert_eq!(key_name(egui::Key::CloseBracket), Some("]"));
        assert_eq!(key_name(egui::Key::F5), Some("f5"));
        for key in [
            egui::Key::A,
            egui::Key::Z,
            egui::Key::Num0,
            egui::Key::Slash,
        ] {
            let name = key_name(key).unwrap_or_default();
            assert!(keymap::to_key(name).is_some(), "{key:?}");
        }
    }

    #[test]
    fn free_controls_skip_bound_and_reserved_ones() {
        let profile = &keymap::default_profiles()[1];
        let free = free_controls(profile, false);
        assert!(!free.contains(&Control::A));
        assert!(!free.contains(&Control::Lt));
        assert!(free.contains(&Control::Lb));
        assert_eq!(free_controls(profile, true).len(), Control::ALL.len() - 1);
    }

    #[test]
    fn modifiers_follow_the_platform() {
        let m = egui::Modifiers {
            shift: true,
            mac_cmd: cfg!(target_os = "macos"),
            command: true,
            ..egui::Modifiers::default()
        };
        let mods = mods_of(m);
        assert!(mods.contains(&Mod::Primary));
        assert!(mods.contains(&Mod::Shift));
    }
}
