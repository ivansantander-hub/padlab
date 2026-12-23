//! The Buttons view: which pad is in the hand, how its buttons look and how to reach the ones it
//! lacks. Another pad can be simulated with it.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Ui, Vec2};

use super::{GUTTER, TesterApp, place};
use crate::input::Control;
use crate::pads::{self, Face, MODELS, Own, Prefs, Route};
use crate::ui::theme::{self, AMBER, CYAN, MUTED, PANEL_HI, TEXT, accent};
use crate::ui::{draw, glyphs, widgets};

/// What a file being chosen is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Want {
    Image(Control),
    Import,
}

#[derive(Default)]
pub(super) struct PadEdit {
    choosing: Option<(Want, Receiver<PathBuf>)>,
    /// The button a picture dropped on the window goes to.
    row: Option<Control>,
}

const ROW: f32 = 38.0;

/// The color PadLab gives each button in its legends.
fn usual(control: Control) -> Color32 {
    match control {
        Control::A => theme::GREEN,
        Control::B => theme::RED,
        Control::X => theme::BLUE,
        Control::Y => theme::AMBER,
        _ => MUTED,
    }
}

/// Asks for a file with the system's own window, without stopping this one.
fn choose(want: Want) -> Option<Receiver<PathBuf>> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let kind = match want {
        Want::Image(_) => "public.image",
        Want::Import => "public.json",
    };
    let (send, receive) = channel();
    std::thread::spawn(move || {
        let script = format!("POSIX path of (choose file of type {{\"{kind}\"}})");
        let out = std::process::Command::new("osascript")
            .args(["-e", &script])
            .output();
        let path = out.ok().filter(|o| o.status.success());
        let path = path.and_then(|o| String::from_utf8(o.stdout).ok());
        if let Some(path) = path.map(|p| p.trim().to_string()).filter(|p| !p.is_empty()) {
            let _ = send.send(path.into());
        }
    });
    Some(receive)
}

/// Where an export goes: Downloads, never over another file.
fn export_to(name: &str) -> Option<PathBuf> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    let folder = PathBuf::from(home).join("Downloads");
    let free = |at: usize| {
        let number = if at == 0 {
            String::new()
        } else {
            format!("-{at}")
        };
        folder.join(format!("padlab-{name}{number}.json"))
    };
    (0..100).map(free).find(|p| !p.exists())
}

/// How to do what a button this pad lacks does.
fn instead(face: &Face, control: Control) -> String {
    match face.route(control) {
        Route::Held(_) => t!("pad_view.hold", button = face.spell(control)),
        Route::None => t!("pad_view.no_way").into(),
        Route::Direct | Route::Chord(..) => face.spell(control),
    }
}

impl TesterApp {
    /// Puts a file where it was wanted, and says how it went.
    fn take_file(&mut self, want: Want, path: &Path, prefs: &mut Prefs) {
        let (text, ok) = match want {
            Want::Image(control) => match pads::image_from(path) {
                Some(image) => {
                    prefs.buttons.entry(control).or_default().image = Some(image);
                    (t!("pad_view.image_set"), true)
                }
                None => (t!("pad_view.image_failed"), false),
            },
            Want::Import => match pads::read_prefs(path) {
                Some(read) => {
                    *prefs = read;
                    (t!("pad_view.imported"), true)
                }
                None => (t!("pad_view.import_failed"), false),
            },
        };
        self.toast(text.into(), ok);
    }

    /// Files dropped on the window, and the one chosen in the system's.
    fn pad_files(&mut self, ctx: &egui::Context, prefs: &mut Prefs) {
        let chosen = self
            .pad_edit
            .choosing
            .as_ref()
            .map(|(w, r)| (*w, r.try_recv()));
        match chosen {
            Some((want, Ok(path))) => {
                self.pad_edit.choosing = None;
                self.take_file(want, &path, prefs);
            }
            Some((_, Err(std::sync::mpsc::TryRecvError::Disconnected))) => {
                self.pad_edit.choosing = None;
            }
            _ => {}
        }
        let dropped: Option<PathBuf> =
            ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().into()));
        let Some(path) = dropped else { return };
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
            self.take_file(Want::Import, &path, prefs);
        } else if let Some(control) = self.pad_edit.row {
            self.take_file(Want::Image(control), &path, prefs);
        } else {
            self.toast(t!("pad_view.choose_first").into(), false);
        }
    }

    fn ask(&mut self, want: Want) {
        match choose(want) {
            Some(receiver) => self.pad_edit.choosing = Some((want, receiver)),
            None => self.toast(t!("pad_view.drop_it").into(), true),
        }
    }

    pub(super) fn pad_view(&mut self, ui: &mut Ui, area: Rect) {
        let face = pads::active();
        let before = pads::prefs();
        let mut prefs = before.clone();
        let simulated = pads::simulated();
        let mut simulate = simulated.clone();
        self.pad_files(ui.ctx(), &mut prefs);

        let side = Rect::from_min_size(area.min, Vec2::new(500.0, area.height()));
        place(ui, side, |ui| {
            widgets::card(ui, side.size(), t!("pad_view.your_pad"), |ui| {
                self.pad_choice(ui, &face, &mut prefs, &mut simulate);
            });
        });
        let list = Rect::from_min_max(Pos2::new(side.right() + GUTTER, area.top()), area.max);
        place(ui, list, |ui| {
            widgets::card(ui, list.size(), t!("pad_view.buttons"), |ui| {
                widgets::faint_text(ui, t!("pad_view.buttons_note"));
                ui.add_space(4.0);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.pad_buttons(ui, &face, &mut prefs));
            });
        });
        if prefs != before {
            pads::set_prefs(prefs);
        }
        if simulate != simulated {
            pads::simulate(simulate.as_deref());
            self.state.reset_measurements();
        }
    }

    /// The drawing, which pad it is and what to do with its settings.
    fn pad_choice(
        &mut self,
        ui: &mut Ui,
        face: &Face,
        prefs: &mut Prefs,
        simulate: &mut Option<String>,
    ) {
        let width = ui.available_width();
        let (art, _) = ui.allocate_exact_size(Vec2::new(width, 270.0), Sense::hover());
        let now = std::time::Instant::now();
        draw::controller(ui.painter(), art, &self.state, None, now);
        ui.add_space(4.0);
        let heading = |ui: &mut Ui, text: &str| {
            ui.label(RichText::new(text).font(theme::semibold(13.0)).color(MUTED));
        };
        heading(ui, t!("pad_view.shown_as"));
        let automatic = t!("pad_view.automatic", name = pads::detected().name);
        ui.add_enabled_ui(simulate.is_none(), |ui| {
            menu(ui, "pad-model", &automatic, &mut prefs.model, width);
        });
        ui.add_space(4.0);
        heading(ui, t!("pad_view.simulate"));
        menu(
            ui,
            "pad-simulate",
            t!("pad_view.no_simulation"),
            simulate,
            width,
        );
        if face.simulated {
            let note = RichText::new(t!("pad_view.simulating", name = face.model.name));
            ui.label(note.font(theme::regular(12.5)).color(AMBER));
        } else {
            widgets::faint_text(ui, t!("pad_view.simulate_note"));
        }
        if face.model.letters_cross() {
            ui.add_space(4.0);
            widgets::toggle(ui, &mut prefs.by_letter, t!("pad_view.by_letter"));
            widgets::faint_text(ui, t!("pad_view.by_letter_note"));
        }
        let lacks: Vec<Control> = Control::ALL
            .into_iter()
            .filter(|c| !face.has(*c) && *c != Control::Home && !pads::ARROWS.contains(c))
            .collect();
        if !lacks.is_empty() || face.sticks() < 2 {
            ui.add_space(6.0);
            heading(ui, t!("pad_view.lacks"));
            let half = width / 2.0 - 8.0;
            egui::Grid::new("pad-lacks")
                .spacing([8.0, 3.0])
                .show(ui, |ui| {
                    for (i, control) in lacks.iter().enumerate() {
                        let text = format!("{}  →  {}", control.word(), instead(face, *control));
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::new(half, 19.0), Sense::hover());
                        let left = Pos2::new(rect.left(), rect.center().y);
                        let font = theme::regular(13.0);
                        ui.painter()
                            .text(left, egui::Align2::LEFT_CENTER, text, font, TEXT);
                        if i % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
            if !face.has_arrows() {
                widgets::faint_text(ui, t!("pad_view.stick_is_cross"));
            }
            if face.sticks() < 2 {
                widgets::faint_text(ui, t!("pad_view.no_pointer"));
            }
        }
        let foot = ui.max_rect();
        let bar = Rect::from_min_max(Pos2::new(foot.left(), foot.bottom() - 36.0), foot.max);
        place(ui, bar, |ui| {
            ui.horizontal(|ui| {
                let size = Vec2::new((width - 16.0) / 3.0, 34.0);
                if widgets::ghost_button(ui, t!("pad_view.export"), size).clicked() {
                    self.pad_export(face, prefs);
                }
                if widgets::ghost_button(ui, t!("pad_view.import"), size).clicked() {
                    self.ask(Want::Import);
                }
                if widgets::ghost_button(ui, t!("pad_view.reset"), size).clicked() {
                    *prefs = Prefs::default();
                    self.toast(t!("pad_view.was_reset").into(), true);
                }
            });
        });
    }

    fn pad_export(&mut self, face: &Face, prefs: &Prefs) {
        // Whoever imports it sees the same pad.
        let shared = Prefs {
            model: Some(face.model.id.into()),
            ..prefs.clone()
        };
        let path = export_to(face.model.id);
        let text = serde_json::to_string_pretty(&shared).unwrap_or_default();
        let saved = path.filter(|p| std::fs::write(p, text).is_ok());
        let (text, ok) = match saved {
            Some(path) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                (t!("pad_view.exported", file = name), true)
            }
            None => (t!("pad_view.export_failed").to_string(), false),
        };
        self.toast(text, ok);
    }

    /// One row for each button: how it looks, its name, its color and its picture.
    fn pad_buttons(&mut self, ui: &mut Ui, face: &Face, prefs: &mut Prefs) {
        for position in face.controls() {
            if pads::ARROWS.contains(&position) {
                continue;
            }
            let mut own = prefs.buttons.get(&position).cloned().unwrap_or_default();
            let start = own.clone();
            let size = Vec2::new(ui.available_width(), ROW);
            let (row, response) = ui.allocate_exact_size(size, Sense::click());
            if response.clicked() {
                self.pad_edit.row = Some(position);
            }
            let pressed = self.state.pressed.contains(&position);
            if pressed {
                ui.painter()
                    .rect_filled(row, 8.0, accent().gamma_multiply(0.3));
            } else if self.pad_edit.row == Some(position) {
                ui.painter().rect_filled(row, 8.0, PANEL_HI);
            }
            let inside = row.shrink2(Vec2::new(10.0, 4.0));
            let control = face.cross(position);
            let left = Pos2::new(inside.left(), inside.center().y);
            glyphs::cap(ui.painter(), face, left, control, usual(control));
            let words = t!("pad_view.does", control = control.word());
            ui.painter().text(
                Pos2::new(inside.left() + 96.0, inside.center().y),
                egui::Align2::LEFT_CENTER,
                words,
                theme::regular(12.5),
                MUTED,
            );
            let tools =
                Rect::from_min_max(Pos2::new(inside.left() + 210.0, inside.top()), inside.max);
            let builder = egui::UiBuilder::new()
                .max_rect(tools)
                .layout(egui::Layout::left_to_right(egui::Align::Center));
            ui.scope_builder(builder, |ui| {
                let field = egui::TextEdit::singleline(&mut own.name)
                    .hint_text(face.maker(position))
                    .char_limit(12)
                    .desired_width(120.0);
                if ui.add(field).has_focus() {
                    self.pad_edit.row = Some(position);
                }
                let shown = glyphs::face_color(face, position, usual(position));
                let mut color = own.color.unwrap_or([shown.r(), shown.g(), shown.b()]);
                if ui.color_edit_button_srgb(&mut color).changed() {
                    own.color = Some(color);
                }
                let picture = if own.image.is_some() {
                    t!("pad_view.other_image")
                } else {
                    t!("pad_view.image")
                };
                if ui.button(picture).clicked() {
                    self.pad_edit.row = Some(position);
                    self.ask(Want::Image(position));
                }
                if own != Own::default() {
                    let undo = RichText::new(t!("pad_view.as_it_was")).color(CYAN);
                    if ui.add(egui::Button::new(undo).frame(false)).clicked() {
                        own = Own::default();
                    }
                }
            });
            if own != start {
                prefs.buttons.insert(position, own);
            }
        }
    }
}

/// A list of pads; the first entry is none of them.
fn menu(ui: &mut Ui, id: &str, none: &str, chosen: &mut Option<String>, width: f32) {
    let model = chosen.as_deref().and_then(pads::model);
    egui::ComboBox::from_id_salt(id)
        .width(width)
        .height(420.0)
        .selected_text(model.map_or(none, |m| m.name))
        .show_ui(ui, |ui| {
            if ui.selectable_label(model.is_none(), none).clicked() {
                *chosen = None;
            }
            for other in &MODELS {
                let on = model.is_some_and(|m| m.id == other.id);
                if ui.selectable_label(on, other.name).clicked() {
                    *chosen = Some(other.id.into());
                }
            }
        });
}
