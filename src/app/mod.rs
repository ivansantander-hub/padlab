//! The window: sidebar, toolbar (section, pad, health), and the Live, Precision and Rumble views.

use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2,
};
use gilrs::Gilrs;

use crate::input::{Control, Demo, EventKind, InputState, poll_gilrs, raw_gilrs};
use crate::rumble::{Capabilities, Motor, Rumble, Segment, pattern_length};
use crate::ui::symbols::symbol;
use crate::ui::theme::{
    self, AMBER, BG, BORDER, CYAN, FAINT, GREEN, MUTED, PANEL_HI, RED, TEXT, WELL, accent,
};
use crate::ui::{draw, widgets};

const GUTTER: f32 = 16.0;

mod activity_view;
mod brain_view;
mod chat_view;
mod controller_view;
mod glass;
mod guided;
mod pad_view;
mod panel_view;
mod pictures;
mod report;
#[cfg(target_os = "macos")]
mod spaces;
mod switcher_view;
#[cfg(target_os = "macos")]
mod tray;
mod tv_view;
mod voice_view;
mod writing_view;

use guided::Guided;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Live,
    Precision,
    Rumble,
    Guided,
    Buttons,
    Controller,
    Usage,
    Tv,
    Brain,
}

/// The main window's measures, those of the system's own apps.
const SIDEBAR: f32 = 212.0;
const SIDEBAR_PAD: f32 = 10.0;
const SIDEBAR_ROW: f32 = 30.0;
const TOOLBAR: f32 = 52.0;
const MARGIN: f32 = 20.0;
/// The height of the triggers' card in the live view.
const TRIGGERS: f32 = 162.0;
/// On macOS the sidebar shows the system's material, which is under the drawing.
const SIDEBAR_FILL: Color32 = if cfg!(target_os = "macos") {
    Color32::TRANSPARENT
} else {
    theme::PANEL
};

/// The tabs, in sidebar order (keys 1–9 follow it).
const TABS: [Tab; 9] = [
    Tab::Live,
    Tab::Precision,
    Tab::Rumble,
    Tab::Guided,
    Tab::Buttons,
    Tab::Controller,
    Tab::Usage,
    Tab::Tv,
    Tab::Brain,
];

impl Tab {
    /// The tab's name in the current language.
    fn label(self) -> &'static str {
        match self {
            Self::Live => t!("app.tab_live"),
            Self::Precision => t!("app.tab_precision"),
            Self::Rumble => t!("app.tab_rumble"),
            Self::Guided => t!("app.tab_guided"),
            Self::Buttons => t!("app.tab_buttons"),
            Self::Controller => t!("app.tab_controller"),
            Self::Usage => t!("app.tab_usage"),
            Self::Tv => t!("app.tab_tv"),
            Self::Brain => t!("app.tab_voice"),
        }
    }

    /// Its icon in the sidebar (an SF Symbol).
    fn symbol(self) -> &'static str {
        match self {
            Self::Live => "gamecontroller",
            Self::Precision => "scope",
            Self::Rumble => "waveform",
            Self::Guided => "stethoscope",
            Self::Buttons => "button.programmable",
            Self::Controller => "keyboard",
            Self::Usage => "chart.bar",
            Self::Tv => "tv",
            Self::Brain => "brain",
        }
    }
}

/// A short notice. Its text is translated when it is raised (it lasts about three seconds).
struct Toast {
    text: String,
    ok: bool,
    at: Instant,
}

/// What the rumble views say about the last pattern played; translated when drawn.
enum RumbleStatus {
    /// Demo mode: nothing to vibrate, only the wave is shown.
    DemoOnly,
    Stopped,
    Playing {
        preset: usize,
        motor: Motor,
        strength: f32,
    },
    /// The error the rumble backend returned.
    Failed(String),
}

fn motor_name(motor: Motor) -> &'static str {
    match motor {
        Motor::Both => t!("app.motor_both_lower"),
        Motor::Left => t!("app.motor_left_lower"),
        Motor::Right => t!("app.motor_right_lower"),
    }
}

impl RumbleStatus {
    /// The line to show and whether it is good news.
    fn line(&self) -> (String, bool) {
        match self {
            Self::DemoOnly => (t!("app.rumble_demo_only").to_string(), true),
            Self::Stopped => (t!("app.rumble_stopped").to_string(), true),
            Self::Playing {
                preset,
                motor,
                strength,
            } => (
                format!(
                    "{} · {} · {} %",
                    (PRESETS[*preset].name)(),
                    motor_name(*motor),
                    (strength * 100.0).round()
                ),
                true,
            ),
            Self::Failed(error) => (error.clone(), false),
        }
    }
}

/// A rumble pattern. `id` is a stable English id; name and description are looked up when drawn.
struct Preset {
    id: &'static str,
    name: fn() -> &'static str,
    description: fn() -> &'static str,
    segments: &'static [Segment],
}

const fn seg(start: f32, seconds: f32, intensity: f32, ramp: bool) -> Segment {
    Segment {
        start,
        seconds,
        intensity,
        ramp,
    }
}

const PRESETS: [Preset; 8] = [
    Preset {
        id: "tap",
        name: || t!("app.preset_tap"),
        description: || t!("app.preset_tap_description"),
        segments: &[seg(0.0, 0.08, 1.0, false)],
    },
    Preset {
        id: "pulse",
        name: || t!("app.preset_pulse"),
        description: || t!("app.preset_pulse_description"),
        segments: &[seg(0.0, 0.7, 0.9, false)],
    },
    Preset {
        id: "double",
        name: || t!("app.preset_double"),
        description: || t!("app.preset_double_description"),
        segments: &[seg(0.0, 0.14, 1.0, false), seg(0.28, 0.14, 1.0, false)],
    },
    Preset {
        id: "heartbeat",
        name: || t!("app.preset_heartbeat"),
        description: || t!("app.preset_heartbeat_description"),
        segments: &[
            seg(0.0, 0.12, 1.0, false),
            seg(0.22, 0.18, 0.6, false),
            seg(1.0, 0.12, 1.0, false),
            seg(1.22, 0.18, 0.6, false),
        ],
    },
    Preset {
        id: "ramp",
        name: || t!("app.preset_ramp"),
        description: || t!("app.preset_ramp_description"),
        segments: &[seg(0.0, 1.2, 1.0, true)],
    },
    Preset {
        id: "engine",
        name: || t!("app.preset_engine"),
        description: || t!("app.preset_engine_description"),
        segments: &[
            seg(0.0, 0.06, 0.8, false),
            seg(0.1, 0.06, 0.8, false),
            seg(0.2, 0.06, 0.8, false),
            seg(0.3, 0.06, 0.8, false),
            seg(0.4, 0.06, 0.8, false),
            seg(0.5, 0.06, 0.8, false),
            seg(0.6, 0.06, 0.8, false),
            seg(0.7, 0.06, 0.8, false),
        ],
    },
    Preset {
        id: "impact",
        name: || t!("app.preset_impact"),
        description: || t!("app.preset_impact_description"),
        segments: &[seg(0.0, 0.06, 1.0, false), seg(0.06, 0.5, 0.35, false)],
    },
    Preset {
        id: "alarm",
        name: || t!("app.preset_alarm"),
        description: || t!("app.preset_alarm_description"),
        segments: &[
            seg(0.0, 0.25, 1.0, false),
            seg(0.5, 0.25, 1.0, false),
            seg(1.0, 0.25, 1.0, false),
        ],
    },
];

struct TesterApp {
    gilrs: Gilrs,
    demo: Option<Demo>,
    /// The TV's code, as it is typed.
    tv_code: String,
    desk: brain_view::Desk,
    state: InputState,
    rumble: Rumble,
    capabilities: Capabilities,
    capabilities_checked: Option<Instant>,
    tab: Tab,
    motor: Motor,
    strength: f32,
    preset: usize,
    playing: Option<(Instant, f32)>,
    trigger_drive: bool,
    rumble_status: Option<RumbleStatus>,
    declared_hz: Option<f32>,
    guided: Guided,
    toasts: Vec<Toast>,
    last_pad: Option<String>,
    controller: crate::controller::Controller,
    /// The binding open in the map editor.
    map_edit: Option<controller_view::MapEdit>,
    /// The shortcut that is listened to, and whether macOS gave it.
    shortcut: Option<(crate::typing::Shortcut, bool)>,
    /// The next keys are the new one.
    choosing_shortcut: bool,
    pad_edit: pad_view::PadEdit,
    /// The Usage tab's period: today, week, month.
    usage_period: usize,
    /// App names by bundle id, for the Usage tab.
    app_names: std::collections::HashMap<String, String>,
    /// Claude Code hook status (configurations ready, total) and when it was read.
    hooks_checked: Option<(Instant, (usize, usize))>,
    /// The menu bar icon; while it exists, closing the window hides it and the controller mode keeps going.
    #[cfg(target_os = "macos")]
    tray: Option<tray::Tray>,
    #[cfg(target_os = "macos")]
    spaces: spaces::Spaces,
    #[cfg(target_os = "macos")]
    _no_app_nap:
        objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2_foundation::NSObjectProtocol>>,
    pace: crate::pace::Pace,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Check {
    Pass,
    Fail,
    Pending,
}

/// 0–1 score over what has been measured so far, plus the checklist (label, state, hint).
fn health(state: &InputState) -> (f32, Vec<(&'static str, Check, &'static str)>) {
    let face = crate::pads::active();
    let buttons = state.seen.len() as f32 / face.controls().len() as f32;
    let travel = |full: bool| if full { Check::Pass } else { Check::Pending };
    let rim = |weak: Option<usize>| match weak {
        None => Check::Pending,
        Some(0) => Check::Pass,
        Some(_) => Check::Fail,
    };
    let drift = |offset: Option<f32>| match offset {
        None => Check::Pending,
        Some(o) if o < 0.12 => Check::Pass,
        Some(_) => Check::Fail,
    };
    let mut checks = vec![
        (
            t!("app.check_all_buttons"),
            if buttons >= 1.0 {
                Check::Pass
            } else {
                Check::Pending
            },
            t!("app.hint_press_each_button"),
        ),
        (
            t!("app.check_full_travel_lt"),
            travel(state.lt.full_travel),
            t!("app.hint_press_lt_fully"),
        ),
        (
            t!("app.check_full_travel_rt"),
            travel(state.rt.full_travel),
            t!("app.hint_press_rt_fully"),
        ),
        (
            t!("app.check_full_rim_left"),
            rim(state.left.weak_sectors()),
            t!("app.hint_rotate_along_rim"),
        ),
        (
            t!("app.check_full_rim_right"),
            rim(state.right.weak_sectors()),
            t!("app.hint_rotate_along_rim"),
        ),
        (
            t!("app.check_no_drift_left"),
            drift(state.left.rest_offset),
            t!("app.hint_release_two_seconds"),
        ),
        (
            t!("app.check_no_drift_right"),
            drift(state.right.rest_offset),
            t!("app.hint_release_two_seconds"),
        ),
    ];
    // What the pad does not have is not measured.
    let measures = [
        true,
        face.has(Control::Lt),
        face.has(Control::Rt),
        face.sticks() > 0,
        face.sticks() > 1,
        face.sticks() > 0,
        face.sticks() > 1,
    ];
    let mut kept = measures.into_iter();
    checks.retain(|_| kept.next().unwrap_or(true));
    // Buttons always count (by share pressed); the rest only once measured.
    let weight = 0.56 / 6.0;
    let measured = checks[1..]
        .iter()
        .filter(|(_, c, _)| *c != Check::Pending)
        .count() as f32;
    let passed = checks[1..]
        .iter()
        .filter(|(_, c, _)| *c == Check::Pass)
        .count() as f32;
    let score = (0.44 * buttons + passed * weight) / (0.44 + measured * weight);
    (score, checks)
}

fn health_color(score: f32) -> Color32 {
    if score >= 0.85 {
        GREEN
    } else if score >= 0.45 {
        AMBER
    } else {
        accent()
    }
}

fn place(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui)) {
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
        add,
    );
}

impl TesterApp {
    fn new(cc: &eframe::CreationContext<'_>, demo: bool, tab: Tab) -> Self {
        #[cfg(target_os = "macos")]
        if let Some(color) = glass::accent() {
            theme::set_accent(color);
        }
        theme::install(&cc.egui_ctx);
        let mut state = InputState::new();
        let gilrs = raw_gilrs();
        if cfg!(target_os = "macos") && !demo {
            match crate::wake::wake_all() {
                Ok(0) => {}
                Ok(count) => state.push_log(
                    EventKind::System,
                    crate::i18n::plural("app.log_usb_woken", count),
                ),
                Err(error) => state.push_log(
                    EventKind::System,
                    t!("app.log_usb_wake_failed", error = error),
                ),
            }
        }
        let names: Vec<String> = gilrs
            .gamepads()
            .map(|(_, pad)| pad.name().to_string())
            .collect();
        for name in names {
            state.push_log(EventKind::System, t!("app.connected", name = name));
            state.pad_name = Some(name);
        }
        let declared_hz = if demo {
            None
        } else {
            crate::wake::declared_poll_hz().first().copied()
        };
        if demo {
            crate::tv::sample();
            crate::orders::sample(None);
            crate::brain::sample("panel");
        }
        let part = std::env::args().find_map(|a| a.strip_prefix("--brain=").map(str::to_string));
        let desk = brain_view::Desk::at(part.as_deref().unwrap_or_default());
        let demo = demo.then(|| Demo::new(&mut state));
        Self {
            gilrs,
            demo,
            state,
            rumble: {
                crate::leave::listen(&cc.egui_ctx);
                Rumble::new()
            },
            capabilities: Capabilities::default(),
            capabilities_checked: None,
            tab,
            motor: Motor::Both,
            strength: 1.0,
            preset: 1,
            playing: None,
            trigger_drive: false,
            rumble_status: None,
            declared_hz,
            guided: Guided::default(),
            toasts: Vec::new(),
            last_pad: None,
            controller: {
                let controller = crate::controller::Controller::start();
                if std::env::args().any(|a| {
                    matches!(
                        a.as_str(),
                        "--picker" | "--picker-open" | "--picker-letters"
                    )
                }) {
                    controller.preview_picker();
                }
                // The panel as while the pad is for what is behind it.
                if std::env::args().any(|a| a == "--aside") {
                    crate::floating::light(false);
                }
                if let Some(flag) = std::env::args().find(|a| a.starts_with("--panel")) {
                    controller.preview_panel(&flag);
                }
                if std::env::args().any(|a| a == "--hud") {
                    controller.preview_hud();
                }
                if std::env::args().any(|a| a == "--capture" || a == "--layer") {
                    controller.preview_capture(std::env::args().any(|a| a == "--capture"));
                }
                if std::env::args().any(|a| a == "--dictation") {
                    controller.preview_dictation();
                }
                if let Some(bar) = std::env::args().find_map(|a| {
                    let bar = a.strip_prefix("--order=");
                    bar.map(str::to_string)
                }) {
                    controller.preview_order(&bar);
                }
                if std::env::args().any(|a| a == "--jump") {
                    controller.preview_jump();
                }
                controller
            },
            pace: {
                crate::pace::start(&cc.egui_ctx);
                crate::pace::Pace::default()
            },
            map_edit: None,
            shortcut: None,
            choosing_shortcut: false,
            pad_edit: pad_view::PadEdit::default(),
            usage_period: 0,
            tv_code: String::new(),
            desk,
            app_names: std::collections::HashMap::new(),
            hooks_checked: None,
            #[cfg(target_os = "macos")]
            spaces: spaces::Spaces::default(),
            #[cfg(target_os = "macos")]
            tray: {
                glass::main_window(cc);
                let tray = tray::Tray::new(&cc.egui_ctx);
                if tray.is_some() && std::env::args().any(|a| a == "--background") {
                    tray::set_dock_icon(false);
                }
                tray
            },
            #[cfg(target_os = "macos")]
            _no_app_nap: {
                use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
                // Keep the controller mode thread at full speed while the window is in the background.
                NSProcessInfo::processInfo().beginActivityWithOptions_reason(
                    NSActivityOptions::UserInitiated | NSActivityOptions::LatencyCritical,
                    &NSString::from_str("The controller drives the keyboard and mouse"),
                )
            },
        }
    }

    fn update_input(&mut self) {
        let now = Instant::now();
        match &mut self.demo {
            Some(demo) => demo.step(&mut self.state),
            None => poll_gilrs(&mut self.gilrs, &mut self.state),
        }
        self.state.tick(now);
        let face = crate::pads::active();
        self.state.seen.retain(|c| face.has(*c));
        if self.trigger_drive && self.demo.is_none() {
            self.rumble
                .set_level(&mut self.gilrs, Motor::Left, self.state.lt.value);
            self.rumble
                .set_level(&mut self.gilrs, Motor::Right, self.state.rt.value);
        }
        self.rumble.tick(&mut self.gilrs);
        if self
            .playing
            .is_some_and(|(start, length)| now.duration_since(start).as_secs_f32() > length + 0.15)
        {
            self.playing = None;
        }
        if self
            .capabilities_checked
            .is_none_or(|t| now.duration_since(t) > Duration::from_secs(1))
        {
            let had = self.capabilities.motors;
            self.capabilities = self.rumble.capabilities(&self.gilrs);
            if had == 0 && self.capabilities.motors > 0 {
                self.rumble.quiet();
            }
            self.capabilities_checked = Some(now);
        }
    }

    /// The rumble status line in the current language, and whether it is good news.
    fn rumble_line(&self) -> Option<(String, bool)> {
        self.rumble_status.as_ref().map(RumbleStatus::line)
    }

    fn toast(&mut self, text: String, ok: bool) {
        self.toasts.push(Toast {
            text,
            ok,
            at: Instant::now(),
        });
    }

    fn set_demo(&mut self, on: bool) {
        if on && self.demo.is_none() {
            self.state.reset_measurements();
            self.demo = Some(Demo::new(&mut self.state));
            self.toast(t!("app.toast_demo_on").into(), true);
        } else if !on && self.demo.is_some() {
            self.demo = None;
            self.state.reset_measurements();
            self.state.pressed.clear();
            self.state.pad_name = self
                .gilrs
                .gamepads()
                .next()
                .map(|(_, pad)| pad.name().to_string());
            self.toast(t!("app.toast_demo_off").into(), true);
        }
    }

    /// Listens to the shortcut that is in the settings; to none while another one is chosen.
    fn listen_to_shortcut(&mut self) {
        if crate::controller::Controller::still() {
            return;
        }
        crate::typing::escape(crate::typing::wants_escape());
        let wanted = self.controller.config.lock().map(|c| c.shortcut.clone());
        let wanted = wanted.ok().filter(|_| !self.choosing_shortcut);
        if wanted.as_ref() != self.shortcut.as_ref().map(|(s, _)| s) {
            let given = crate::typing::listen(wanted.as_ref());
            self.shortcut = wanted.map(|s| (s, given));
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::Key;
        // Typing in a field or editing a button must not trigger the app's own shortcuts.
        if self.map_edit.is_some() || self.choosing_shortcut || ctx.egui_wants_keyboard_input() {
            return;
        }
        let pressed = |key: Key| ctx.input(|i| i.key_pressed(key));
        for (key, tab) in [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ]
        .into_iter()
        .zip(TABS)
        {
            if pressed(key) {
                self.tab = tab;
            }
        }
        if pressed(Key::R) {
            self.state.reset_measurements();
            self.toast(t!("app.toast_measurements_reset").into(), true);
        }
        if pressed(Key::Space) && self.tab == Tab::Rumble {
            self.play_preset();
        }
        if pressed(Key::D) {
            self.set_demo(self.demo.is_none());
        }
        if pressed(Key::L) {
            let next = match crate::i18n::lang() {
                crate::i18n::Lang::Es => crate::i18n::Lang::En,
                crate::i18n::Lang::En => crate::i18n::Lang::Es,
            };
            crate::i18n::set_lang(next);
        }
        if pressed(Key::E) {
            self.export_report();
        }
    }

    /// The window's sidebar: where to go, and at the bottom the keys, the version and the language.
    fn sidebar(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let painter = ui.painter().clone();
        let left = rect.left() + SIDEBAR_PAD;
        let mut y = rect.top() + TOOLBAR + 6.0;
        for (i, tab) in TABS.into_iter().enumerate() {
            if let Some(heading) = match i {
                0 => Some(t!("app.sidebar_pad")),
                5 => Some(t!("app.sidebar_mac")),
                _ => None,
            } {
                if i > 0 {
                    y += 14.0;
                }
                painter.text(
                    Pos2::new(left + 8.0, y + 10.0),
                    Align2::LEFT_CENTER,
                    heading,
                    theme::semibold(11.0),
                    FAINT,
                );
                y += 24.0;
            }
            let row = Rect::from_min_max(
                Pos2::new(left, y),
                Pos2::new(rect.right() - SIDEBAR_PAD, y + SIDEBAR_ROW),
            );
            let response = ui.interact(row, egui::Id::unique(("sidebar", i)), Sense::click());
            let on = self.tab == tab;
            if on {
                painter.rect_filled(row, 8.0, PANEL_HI);
            }
            let icon = Pos2::new(row.left() + 20.0, row.center().y);
            let drawn = symbol(&painter, tab.symbol(), icon, 14.0, accent());
            painter.text(
                Pos2::new(row.left() + if drawn { 38.0 } else { 12.0 }, row.center().y),
                Align2::LEFT_CENTER,
                tab.label(),
                theme::regular(13.5),
                TEXT,
            );
            if response.clicked() {
                self.tab = tab;
            }
            y = row.bottom() + 2.0;
        }

        let foot = Pos2::new(left + 8.0, rect.bottom() - 22.0);
        let mode = if self.demo.is_some() {
            t!("app.sidebar_demo_mode")
        } else {
            t!("app.sidebar_raw_input")
        };
        painter.text(
            foot,
            Align2::LEFT_CENTER,
            format!("v{} · {mode}", env!("CARGO_PKG_VERSION")),
            theme::regular(11.0),
            FAINT,
        );
        self.language_switch(ui, Pos2::new(rect.right() - SIDEBAR_PAD, foot.y));
        let mut y = foot.y - 26.0;
        for hint in t!("app.sidebar_hints").split('·').rev() {
            let hint = hint.trim();
            let (key, what) = hint.split_once(' ').unwrap_or((hint, ""));
            painter.text(
                Pos2::new(foot.x, y),
                Align2::LEFT_CENTER,
                key,
                theme::semibold(11.0),
                MUTED,
            );
            painter.text(
                Pos2::new(foot.x + 50.0, y),
                Align2::LEFT_CENTER,
                what,
                theme::regular(11.0),
                FAINT,
            );
            y -= 18.0;
        }
    }

    /// ES · EN at the bottom of the sidebar (L switches too): the language of every text.
    fn language_switch(&self, ui: &mut Ui, right_center: Pos2) {
        let mut right = right_center.x;
        for lang in crate::i18n::Lang::ALL.into_iter().rev() {
            let on = crate::i18n::lang() == lang;
            let label = lang.code().to_uppercase();
            let galley = ui.painter().layout_no_wrap(
                label,
                theme::semibold(11.5),
                if on { TEXT } else { FAINT },
            );
            let size = galley.size() + Vec2::new(14.0, 6.0);
            let chip = Rect::from_min_size(
                Pos2::new(right - size.x, right_center.y - size.y / 2.0),
                size,
            );
            let response = ui
                .interact(
                    chip,
                    egui::Id::unique(("language", lang.code())),
                    Sense::click(),
                )
                .on_hover_text(lang.name());
            if on {
                ui.painter()
                    .rect_filled(chip, 6.0, accent().gamma_multiply(0.35));
            } else if response.hovered() {
                ui.painter().rect_filled(chip, 6.0, PANEL_HI);
            }
            ui.painter()
                .galley(chip.center() - galley.size() / 2.0, galley, TEXT);
            if response.clicked() {
                crate::i18n::set_lang(lang);
            }
            right = chip.left() - 4.0;
        }
    }

    fn draw_toasts(&mut self, ctx: &egui::Context) {
        self.toasts
            .retain(|t| t.at.elapsed() < Duration::from_millis(3200));
        if self.toasts.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::unique("toasts"))
            .anchor(egui::Align2::RIGHT_BOTTOM, Vec2::new(-24.0, -52.0))
            .interactable(false)
            .show(ctx, |ui| {
                for toast in &self.toasts {
                    let age = toast.at.elapsed().as_secs_f32();
                    let alpha = (age / 0.2).min(1.0) * ((3.2 - age) / 0.4).clamp(0.0, 1.0);
                    ui.multiply_opacity(alpha);
                    egui::Frame::new()
                        .fill(theme::PANEL)
                        .stroke(Stroke::new(1.0_f32, if toast.ok { BORDER } else { RED }))
                        .corner_radius(egui::CornerRadius::same(12))
                        .inner_margin(egui::Margin::symmetric(16, 12))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (dot, _) =
                                    ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                                ui.painter().circle_filled(
                                    dot.center(),
                                    4.5,
                                    if toast.ok { GREEN } else { RED },
                                );
                                ui.label(RichText::new(&toast.text).font(theme::semibold(13.0)));
                            });
                        });
                    ui.add_space(8.0);
                }
            });
    }

    fn play_preset(&mut self) {
        let preset = &PRESETS[self.preset];
        let segments: Vec<Segment> = preset
            .segments
            .iter()
            .map(|s| Segment {
                intensity: s.intensity * self.strength,
                ..*s
            })
            .collect();
        let length = pattern_length(&segments);
        if self.demo.is_some() {
            self.playing = Some((Instant::now(), length));
            self.rumble_status = Some(RumbleStatus::DemoOnly);
            return;
        }
        match self.rumble.play(&mut self.gilrs, self.motor, &segments) {
            Ok(()) => {
                self.playing = Some((Instant::now(), length));
                self.rumble_status = Some(RumbleStatus::Playing {
                    preset: self.preset,
                    motor: self.motor,
                    strength: self.strength,
                });
                self.state.push_log(
                    EventKind::Rumble,
                    t!(
                        "app.log_preset_played",
                        preset = (preset.name)(),
                        motor = motor_name(self.motor)
                    ),
                );
            }
            Err(error) => {
                self.state.push_log(
                    EventKind::Rumble,
                    t!(
                        "app.log_preset_failed",
                        preset = (preset.name)(),
                        error = error
                    ),
                );
                self.rumble_status = Some(RumbleStatus::Failed(error));
            }
        }
    }

    /// The toolbar: the section's name and the state of the pad. Nothing to click goes here: macOS
    /// keeps the clicks on it, to move the window.
    fn header(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let painter = ui.painter().clone();
        let title = painter.text(
            Pos2::new(rect.left() + MARGIN, rect.center().y),
            Align2::LEFT_CENTER,
            self.tab.label(),
            theme::heavy(17.0),
            TEXT,
        );

        // Status, right aligned.
        let (score, checks) = health(&self.state);
        let right = Rect::from_min_max(
            Pos2::new(title.right() + 470.0, rect.top()),
            Pos2::new(rect.right() - MARGIN, rect.bottom()),
        );
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(right)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
            |ui| {
                let response = ui
                    .scope(|ui| {
                        widgets::ring(
                            ui,
                            36.0,
                            score,
                            health_color(score),
                            &format!("{}", (score * 100.0).round()),
                            "",
                        )
                    })
                    .response;
                response.on_hover_ui(|ui| {
                    ui.label(
                        RichText::new(t!("app.health_tooltip_title")).font(theme::semibold(13.0)),
                    );
                    for (label, check, hint) in &checks {
                        let (mark, color, note) = match check {
                            Check::Pass => ("●", GREEN, String::new()),
                            Check::Fail => ("●", RED, format!("  · {}", t!("app.health_failed"))),
                            Check::Pending => (
                                "○",
                                MUTED,
                                format!("  · {}", t!("app.health_pending", hint = hint)),
                            ),
                        };
                        ui.label(RichText::new(format!("{mark}  {label}{note}")).color(color));
                    }
                });
                let pending = checks
                    .iter()
                    .filter(|(_, c, _)| *c == Check::Pending)
                    .count();
                let failed = checks.iter().filter(|(_, c, _)| *c == Check::Fail).count();
                ui.allocate_ui_with_layout(
                    Vec2::new(92.0, 50.0),
                    egui::Layout::top_down(egui::Align::Max),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.add_space(9.0);
                        ui.label(
                            RichText::new(t!("app.health_heading"))
                                .font(theme::semibold(11.5))
                                .color(MUTED),
                        );
                        let (text, color) = if failed > 0 {
                            (t!("app.health_failed_count", count = failed), RED)
                        } else if pending > 0 {
                            (t!("app.health_pending_count", count = pending), AMBER)
                        } else {
                            (t!("app.health_all_tested").to_string(), GREEN)
                        };
                        ui.label(RichText::new(text).font(theme::semibold(11.0)).color(color));
                    },
                );
                ui.add_space(6.0);
                let hz = self.state.rate.hz();
                widgets::pill(
                    ui,
                    if hz.is_some() { CYAN } else { FAINT },
                    &hz.map_or("— Hz".into(), |hz| format!("{hz:.0} Hz")),
                );
                let (dot, name) = match &self.state.pad_name {
                    Some(name) if name.chars().count() > 20 => (
                        GREEN,
                        format!("{}…", name.chars().take(19).collect::<String>()),
                    ),
                    Some(name) => (GREEN, name.clone()),
                    None => (RED, t!("app.waiting_for_pad").into()),
                };
                widgets::pill(ui, dot, &name);
            },
        );
    }

    fn live(&mut self, ui: &mut Ui, area: Rect) {
        let side = 340.0;
        let top_h = (area.height() - 150.0 - GUTTER).max(460.0);
        let main = Rect::from_min_size(area.min, Vec2::new(area.width() - side - GUTTER, top_h));
        let mut start_demo = false;
        let mut start_guided = false;
        place(ui, main, |ui| {
            widgets::card(ui, main.size(), t!("app.card_live_pad"), |ui| {
                let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
                draw::controller(
                    ui.painter(),
                    rect.shrink(6.0),
                    &self.state,
                    None,
                    Instant::now(),
                );
                if self.state.pad_name.is_none() {
                    // Empty state over a dimmed controller.
                    ui.painter()
                        .rect_filled(rect, 12.0, BG.gamma_multiply(0.82));
                    let panel = Rect::from_center_size(rect.center(), Vec2::new(440.0, 230.0));
                    place(ui, panel, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new(t!("app.connect_a_pad")).font(theme::heavy(26.0)),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(t!("app.connect_a_pad_body"))
                                    .font(theme::regular(14.0))
                                    .color(MUTED),
                            );
                            ui.add_space(14.0);
                            if widgets::primary_button(
                                ui,
                                t!("app.try_simulated_pad"),
                                Vec2::new(260.0, 42.0),
                                accent(),
                            )
                            .clicked()
                            {
                                start_demo = true;
                            }
                        });
                    });
                } else if self.state.seen.is_empty() {
                    let tip = Rect::from_center_size(
                        Pos2::new(rect.center().x, rect.bottom() - 30.0),
                        Vec2::new(420.0, 40.0),
                    );
                    place(ui, tip, |ui| {
                        ui.vertical_centered(|ui| {
                            if widgets::ghost_button(
                                ui,
                                t!("app.start_guided"),
                                Vec2::new(300.0, 38.0),
                            )
                            .clicked()
                            {
                                start_guided = true;
                            }
                        });
                    });
                }
            });
        });
        if start_demo {
            self.set_demo(true);
        }
        if start_guided {
            self.tab = Tab::Guided;
        }

        let buttons = Rect::from_min_size(
            Pos2::new(main.right() + GUTTER, area.top()),
            Vec2::new(side, top_h - TRIGGERS - GUTTER),
        );
        place(ui, buttons, |ui| {
            widgets::card(ui, buttons.size(), t!("app.card_button_test"), |ui| {
                let seen = self.state.seen.len();
                let controls = crate::pads::active().controls();
                let total = controls.len();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{seen}")).font(theme::heavy(30.0)));
                    ui.label(
                        RichText::new(t!("app.buttons_tested_of", total = total))
                            .font(theme::regular(14.0))
                            .color(MUTED),
                    );
                });
                widgets::meter(
                    ui,
                    ui.available_width(),
                    seen as f32 / total as f32,
                    None,
                    if seen == total { GREEN } else { accent() },
                );
                ui.add_space(6.0);
                let chip_w = (ui.available_width() - 3.0 * 8.0) / 4.0;
                egui::Grid::new("checklist")
                    .spacing([8.0, 7.0])
                    .show(ui, |ui| {
                        for (i, control) in controls.iter().enumerate() {
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::new(chip_w, 31.0), Sense::hover());
                            let pressed = self.state.pressed.contains(control);
                            let seen = self.state.seen.contains(control);
                            let (fill, text) = if pressed {
                                (accent(), Color32::WHITE)
                            } else if seen {
                                (GREEN.gamma_multiply(0.16), GREEN)
                            } else {
                                (WELL, MUTED)
                            };
                            ui.painter().rect_filled(rect, 8.0, fill);
                            if !seen {
                                ui.painter().rect_stroke(
                                    rect,
                                    8.0,
                                    Stroke::new(1.0_f32, BORDER),
                                    StrokeKind::Inside,
                                );
                            }
                            ui.painter().text(
                                rect.center(),
                                Align2::CENTER_CENTER,
                                crate::pads::active().printed(*control),
                                theme::semibold(12.5),
                                text,
                            );
                            if let Some(count) = self.state.presses.get(control).filter(|c| **c > 1)
                            {
                                ui.painter().text(
                                    rect.right_top() + Vec2::new(-5.0, 4.0),
                                    Align2::RIGHT_TOP,
                                    format!("{count}"),
                                    theme::regular(9.5),
                                    text.gamma_multiply(0.8),
                                );
                            }
                            if i % 4 == 3 {
                                ui.end_row();
                            }
                        }
                    });
            });
        });

        let triggers = Rect::from_min_size(
            Pos2::new(buttons.left(), buttons.bottom() + GUTTER),
            Vec2::new(side, TRIGGERS),
        );
        place(ui, triggers, |ui| {
            widgets::card(ui, triggers.size(), t!("app.card_triggers"), |ui| {
                for (control, trigger) in
                    [(Control::Lt, self.state.lt), (Control::Rt, self.state.rt)]
                {
                    let face = crate::pads::active();
                    if !face.has(control) {
                        continue;
                    }
                    let label = face.printed(control);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(label)
                                .font(theme::semibold(13.0))
                                .color(MUTED),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{:>3.0} %", trigger.value * 100.0))
                                    .font(theme::regular(13.0)),
                            );
                        });
                    });
                    widgets::meter(
                        ui,
                        ui.available_width(),
                        trigger.value,
                        Some(trigger.peak),
                        widgets::lerp_color(accent(), CYAN, trigger.value),
                    );
                }
            });
        });

        let stream = Rect::from_min_max(Pos2::new(area.left(), main.bottom() + GUTTER), area.max);
        place(ui, stream, |ui| {
            widgets::card(ui, stream.size(), t!("app.card_event_stream"), |ui| {
                self.event_stream(ui)
            });
        });
    }

    fn event_stream(&self, ui: &mut Ui) {
        if self.state.log.is_empty() {
            widgets::faint_text(ui, t!("app.event_stream_empty"));
            return;
        }
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for entry in &self.state.log {
                    ui.horizontal(|ui| {
                        let t = entry.at.duration_since(self.state.started).as_secs_f32();
                        ui.label(
                            RichText::new(format!("{:>9}", format!("+{t:.2} s")))
                                .font(theme::regular(12.0))
                                .color(FAINT),
                        );
                        let (tag, color) = match entry.kind {
                            EventKind::Button => (t!("app.event_tag_button"), accent()),
                            EventKind::System => (t!("app.event_tag_system"), CYAN),
                            EventKind::Rumble => (t!("app.event_tag_rumble"), AMBER),
                        };
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::new(78.0, 20.0), Sense::hover());
                        ui.painter()
                            .rect_filled(rect, 6.0, color.gamma_multiply(0.16));
                        ui.painter().text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            tag,
                            theme::semibold(10.0),
                            color,
                        );
                        ui.label(RichText::new(&entry.text).font(theme::regular(13.5)));
                    });
                }
            });
    }

    fn precision(&mut self, ui: &mut Ui, area: Rect) {
        let side = 330.0;
        let stick_w = (area.width() - side - 2.0 * GUTTER) / 2.0;
        let now = Instant::now();
        let mut reset = false;
        for (i, (title, color)) in [
            (t!("app.card_left_stick"), accent()),
            (t!("app.card_right_stick"), CYAN),
        ]
        .iter()
        .enumerate()
        {
            let rect = Rect::from_min_size(
                area.min + Vec2::new((stick_w + GUTTER) * i as f32, 0.0),
                Vec2::new(stick_w, area.height()),
            );
            let analyzer = if i == 0 {
                self.state.left.clone()
            } else {
                self.state.right.clone()
            };
            place(ui, rect, |ui| {
                widgets::card(ui, rect.size(), title, |ui| {
                    let plot_size = ui
                        .available_width()
                        .min(ui.available_height() - 240.0)
                        .max(200.0);
                    ui.vertical_centered(|ui| {
                        let (plot, _) =
                            ui.allocate_exact_size(Vec2::splat(plot_size), Sense::hover());
                        draw::stick_plot(ui.painter(), plot, &analyzer, now, *color);
                    });
                    ui.add_space(6.0);
                    let rim = match analyzer.weak_sectors() {
                        Some(0) => (t!("app.rim_complete").to_string(), GREEN),
                        Some(weak) => (crate::i18n::plural("app.rim_weak_zones", weak), RED),
                        None => (
                            t!(
                                "app.rim_in_progress",
                                coverage = format!("{:.0}", analyzer.coverage() * 100.0)
                            ),
                            MUTED,
                        ),
                    };
                    widgets::stat_row(ui, t!("app.stat_rim"), &rim.0, rim.1);
                    let shape = match (analyzer.circularity_error(), analyzer.squareness()) {
                        (Some(error), Some(ratio)) => {
                            let kind = if ratio > 1.2 {
                                t!("app.shape_square")
                            } else if ratio > 1.08 {
                                t!("app.shape_in_between")
                            } else {
                                t!("app.shape_circular")
                            };
                            (
                                t!(
                                    "app.shape_vs_circle",
                                    kind = kind,
                                    error = format!("{error:.1}")
                                ),
                                TEXT,
                            )
                        }
                        _ => ("—".to_string(), MUTED),
                    };
                    widgets::stat_row(ui, t!("app.stat_output_shape"), &shape.0, shape.1);
                    let drift = analyzer
                        .rest_offset
                        .map_or((t!("app.release_the_stick").into(), MUTED), |o| {
                            (format!("{o:.3}"), if o < 0.12 { GREEN } else { RED })
                        });
                    widgets::stat_row(ui, t!("app.stat_rest_drift"), &drift.0, drift.1);
                    let deadzone = analyzer
                        .suggested_deadzone()
                        .map_or(("—".into(), MUTED), |d| {
                            (format!("{:.0} %", d * 100.0), AMBER)
                        });
                    widgets::stat_row(
                        ui,
                        t!("app.stat_suggested_deadzone"),
                        &deadzone.0,
                        deadzone.1,
                    );
                    let v = analyzer.position;
                    let resolution = analyzer.resolution_steps().map_or(
                        (t!("app.move_the_stick").into(), MUTED),
                        |steps| {
                            let bits = (steps as f32).log2().round();
                            (
                                t!(
                                    "app.resolution_steps",
                                    steps = steps,
                                    bits = format!("{bits:.0}")
                                ),
                                if steps >= 1000 { GREEN } else { TEXT },
                            )
                        },
                    );
                    widgets::stat_row(
                        ui,
                        t!("app.stat_axis_resolution"),
                        &resolution.0,
                        resolution.1,
                    );
                    widgets::stat_row(
                        ui,
                        t!("app.stat_position"),
                        &format!("{:+.3}  {:+.3}", v.x, v.y),
                        TEXT,
                    );
                    widgets::faint_text(ui, t!("app.raw_values_note"));
                });
            });
        }
        let column = Rect::from_min_size(
            Pos2::new(area.right() - side, area.top()),
            Vec2::new(side, area.height()),
        );
        let rate_h = 290.0;
        let triggers = Rect::from_min_size(
            column.min,
            Vec2::new(side, column.height() - rate_h - GUTTER),
        );
        place(ui, triggers, |ui| {
            widgets::card(ui, triggers.size(), t!("app.card_trigger_travel"), |ui| {
                for (control, trigger) in
                    [(Control::Lt, self.state.lt), (Control::Rt, self.state.rt)]
                {
                    let face = crate::pads::active();
                    if !face.has(control) {
                        continue;
                    }
                    let label = face.printed(control);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(label).font(theme::semibold(14.0)));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let (text, color) = if trigger.full_travel {
                                (t!("app.trigger_full_travel"), GREEN)
                            } else {
                                (t!("app.trigger_press_fully"), MUTED)
                            };
                            ui.label(RichText::new(text).font(theme::regular(12.5)).color(color));
                        });
                    });
                    widgets::meter(
                        ui,
                        ui.available_width(),
                        trigger.value,
                        Some(trigger.peak),
                        widgets::lerp_color(accent(), CYAN, trigger.value),
                    );
                    widgets::stat_row(
                        ui,
                        t!("app.stat_peak_reached"),
                        &format!("{:.0} %", trigger.peak * 100.0),
                        TEXT,
                    );
                    ui.add_space(8.0);
                }
                ui.add_space(4.0);
                if widgets::ghost_button(
                    ui,
                    t!("app.reset_measurements"),
                    Vec2::new(ui.available_width(), 38.0),
                )
                .clicked()
                {
                    reset = true;
                }
                widgets::faint_text(ui, t!("app.trigger_travel_note"));
            });
        });
        let rate = Rect::from_min_size(
            Pos2::new(column.left(), triggers.bottom() + GUTTER),
            Vec2::new(side, rate_h),
        );
        place(ui, rate, |ui| {
            widgets::card(ui, rate.size(), t!("app.card_input_rate"), |ui| {
                let peak = self.state.rate.peak;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(peak.map_or("—".into(), |h| format!("{h:.0}")))
                            .font(theme::heavy(40.0)),
                    );
                    ui.label(
                        RichText::new(t!("app.hz_max"))
                            .font(theme::semibold(16.0))
                            .color(MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let now = self.state.rate.hz().map_or_else(
                            || t!("app.rate_now", hz = "—"),
                            |h| t!("app.rate_now", hz = format!("{h:.0}")),
                        );
                        ui.label(RichText::new(now).font(theme::regular(13.0)).color(MUTED));
                    });
                });
                let history: Vec<f32> = self.state.rate.history.iter().copied().collect();
                let max = history.iter().copied().fold(60.0, f32::max) * 1.15;
                widgets::sparkline(
                    ui,
                    Vec2::new(ui.available_width(), 64.0),
                    &history,
                    max,
                    CYAN,
                );
                if let Some(declared) = self.declared_hz {
                    widgets::stat_row(
                        ui,
                        t!("app.stat_usb_declared"),
                        &format!("{declared:.0} Hz"),
                        CYAN,
                    );
                }
                widgets::faint_text(ui, t!("app.input_rate_note"));
            });
        });
        if reset {
            self.state.reset_measurements();
        }
    }

    fn rumble_view(&mut self, ui: &mut Ui, area: Rect) {
        let left_w = (area.width() * 0.5).max(520.0);
        let left = Rect::from_min_size(area.min, Vec2::new(left_w, area.height()));
        let mut play = false;
        place(ui, left, |ui| {
            widgets::card(ui, left.size(), t!("app.card_patterns"), |ui| {
                let motor_index = match self.motor {
                    Motor::Both => 0,
                    Motor::Left => 1,
                    Motor::Right => 2,
                };
                ui.label(
                    RichText::new(t!("app.motor"))
                        .font(theme::semibold(13.0))
                        .color(MUTED),
                );
                if let Some(i) = widgets::segmented(
                    ui,
                    &[
                        t!("app.motor_both"),
                        t!("app.motor_left_large"),
                        t!("app.motor_right_small"),
                    ],
                    motor_index,
                    ui.available_width(),
                ) {
                    self.motor = [Motor::Both, Motor::Left, Motor::Right][i];
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(t!("app.strength"))
                            .font(theme::semibold(13.0))
                            .color(MUTED),
                    );
                    widgets::slider(ui, &mut self.strength, 0.1..=1.0, |v| {
                        format!("{:.0} %", v * 100.0)
                    });
                });
                ui.add_space(8.0);
                let card_w = (ui.available_width() - 12.0) / 2.0;
                egui::Grid::new("presets")
                    .spacing([12.0, 12.0])
                    .show(ui, |ui| {
                        for (i, preset) in PRESETS.iter().enumerate() {
                            let (rect, response) =
                                ui.allocate_exact_size(Vec2::new(card_w, 92.0), Sense::click());
                            let selected = i == self.preset;
                            let fill = if selected {
                                PANEL_HI
                            } else if response.hovered() {
                                PANEL_HI.gamma_multiply(0.7)
                            } else {
                                WELL
                            };
                            ui.painter().rect_filled(rect, 12.0, fill);
                            ui.painter().rect_stroke(
                                rect,
                                12.0,
                                Stroke::new(
                                    if selected { 2.0_f32 } else { 1.0 },
                                    if selected { accent() } else { BORDER },
                                ),
                                StrokeKind::Inside,
                            );
                            ui.painter().text(
                                rect.left_top() + Vec2::new(14.0, 14.0),
                                Align2::LEFT_TOP,
                                (preset.name)(),
                                theme::semibold(14.5),
                                TEXT,
                            );
                            let length = pattern_length(preset.segments);
                            ui.painter().text(
                                rect.right_top() + Vec2::new(-14.0, 15.0),
                                Align2::RIGHT_TOP,
                                format!("{length:.2} s"),
                                theme::regular(11.0),
                                MUTED,
                            );
                            let wave = Rect::from_min_max(
                                rect.left_top() + Vec2::new(10.0, 38.0),
                                rect.right_bottom() - Vec2::new(10.0, 10.0),
                            );
                            let head = self
                                .playing
                                .filter(|_| selected)
                                .map(|(start, len)| start.elapsed().as_secs_f32() / len.max(0.01));
                            draw::waveform(
                                ui.painter(),
                                wave,
                                preset.segments,
                                length,
                                self.strength,
                                head,
                                true,
                            );
                            if response.clicked() {
                                self.preset = i;
                                play = true;
                            }
                            if response.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if i % 2 == 1 {
                                ui.end_row();
                            }
                        }
                    });
                widgets::faint_text(ui, t!("app.patterns_note"));
            });
        });

        let right = Rect::from_min_max(Pos2::new(left.right() + GUTTER, area.top()), area.max);
        let stage_h = 330.0;
        let stage = Rect::from_min_size(right.min, Vec2::new(right.width(), stage_h));
        place(ui, stage, |ui| {
            widgets::card(ui, stage.size(), t!("app.card_playback"), |ui| {
                let preset = &PRESETS[self.preset];
                ui.horizontal(|ui| {
                    ui.label(RichText::new((preset.name)()).font(theme::heavy(26.0)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{:.2} s", pattern_length(preset.segments)))
                                .font(theme::regular(14.0))
                                .color(MUTED),
                        );
                    });
                });
                ui.label(
                    RichText::new((preset.description)())
                        .font(theme::regular(14.0))
                        .color(MUTED),
                );
                ui.add_space(6.0);
                let (wave, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 110.0), Sense::hover());
                let head = self
                    .playing
                    .map(|(start, len)| start.elapsed().as_secs_f32() / len.max(0.01));
                draw::waveform(
                    ui.painter(),
                    wave,
                    preset.segments,
                    pattern_length(preset.segments),
                    self.strength,
                    head,
                    false,
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if widgets::primary_button(ui, t!("app.play"), Vec2::new(150.0, 40.0), accent())
                        .clicked()
                    {
                        play = true;
                    }
                    if widgets::ghost_button(ui, t!("app.stop"), Vec2::new(110.0, 40.0)).clicked() {
                        self.rumble.stop_all();
                        self.playing = None;
                        self.rumble_status = Some(RumbleStatus::Stopped);
                    }
                });
                if let Some((text, ok)) = &self.rumble_line() {
                    ui.label(
                        RichText::new(text)
                            .font(theme::regular(12.5))
                            .color(if *ok { GREEN } else { RED }),
                    );
                }
            });
        });

        let drive = Rect::from_min_max(Pos2::new(right.left(), stage.bottom() + GUTTER), right.max);
        place(ui, drive, |ui| {
            widgets::card(ui, drive.size(), t!("app.card_triggers_to_motors"), |ui| {
                let before = self.trigger_drive;
                widgets::toggle(ui, &mut self.trigger_drive, t!("app.triggers_drive_motors"));
                if before && !self.trigger_drive {
                    self.rumble.stop_all();
                }
                ui.add_space(4.0);
                for (label, value) in [
                    (t!("app.motor_left"), self.state.lt.value),
                    (t!("app.motor_right"), self.state.rt.value),
                ] {
                    let level = if self.trigger_drive { value } else { 0.0 };
                    widgets::stat_row(
                        ui,
                        label,
                        &format!("{:.0} %", level * 100.0),
                        if level > 0.02 { AMBER } else { MUTED },
                    );
                    widgets::meter(ui, ui.available_width(), level, None, AMBER);
                }
                ui.add_space(10.0);
                let caps = &self.capabilities;
                let motors = match caps.motors {
                    0 => t!("app.no_rumble").to_string(),
                    n => crate::i18n::plural("app.motors", usize::from(n)),
                };
                ui.horizontal_wrapped(|ui| {
                    widgets::pill(ui, if caps.motors > 0 { GREEN } else { RED }, &motors);
                    if let Some(light) = caps.light {
                        widgets::pill(
                            ui,
                            if light { GREEN } else { FAINT },
                            if light {
                                t!("app.light")
                            } else {
                                t!("app.no_light")
                            },
                        );
                    }
                    if let Some(battery) = caps.battery {
                        widgets::pill(
                            ui,
                            if battery { GREEN } else { FAINT },
                            if battery {
                                t!("app.battery")
                            } else {
                                t!("app.battery_unreported")
                            },
                        );
                    }
                });
            });
        });
        if play {
            self.play_preset();
        }
    }
}

impl eframe::App for TesterApp {
    /// The main window stays opaque (it is created transparent only so the GL surface has an alpha
    /// channel for the floating overlays, which eframe clears to transparent).
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        SIDEBAR_FILL.to_normalized_gamma_f32()
    }

    /// With its window closed the app lives on in the menu bar, and its panels are drawn from the
    /// main window's frame: egui skips that frame while the window is hidden unless asked.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.pace.before(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        // Closed: it lives in the menu bar, with nothing in the window to draw.
        let window = frame
            .winit_window()
            .is_none_or(|w| w.is_visible() != Some(false));
        let ctx = &ui.ctx().clone();
        #[cfg(target_os = "macos")]
        self.menu_bar(ctx);
        self.update_input();
        if self.state.pad_name != self.last_pad {
            if let Some(name) = &self.state.pad_name {
                if self.demo.is_none() {
                    self.toast(t!("app.connected", name = name), true);
                }
            } else if self.last_pad.is_some() {
                self.toast(t!("app.pad_disconnected").into(), false);
            }
            self.last_pad = self.state.pad_name.clone();
        }
        self.shortcuts(ctx);
        if crate::leave::asked() {
            if !self.rumble.busy() {
                std::process::exit(0);
            }
            crate::pace::soon(Duration::from_millis(50));
        }
        self.controller.reload_if_changed();
        self.listen_to_shortcut();
        let voice = self
            .controller
            .status
            .lock()
            .ok()
            .and_then(|mut s| s.voice_changed.take());
        if let Some(on) = voice {
            // Haptic confirmation: one pulse when Claude starts listening, two when it stops.
            let pulses: &[Segment] = if on {
                &[seg(0.0, 0.12, 0.8, false)]
            } else {
                &[seg(0.0, 0.07, 0.7, false), seg(0.14, 0.07, 0.7, false)]
            };
            let _ = self.rumble.notice(&mut self.gilrs, Motor::Both, pulses);
        }
        let will_say = self.controller.status.lock();
        if will_say.is_ok_and(|mut s| std::mem::take(&mut s.will_say)) {
            // It will be answered out loud: one long, soft pulse.
            let pulse = [seg(0.0, 0.3, 0.6, false)];
            let _ = self.rumble.notice(&mut self.gilrs, Motor::Both, &pulse);
        }
        let claude = self
            .controller
            .status
            .lock()
            .ok()
            .and_then(|mut s| s.claude.take());
        let claude = claude.or_else(|| {
            use crate::claude_hooks::Event;
            crate::brain::buzz().then(|| {
                let waits = crate::brain::view().count(crate::brain::State::Asks) > 0;
                if waits {
                    Event::NeedsInput
                } else {
                    Event::Done
                }
            })
        });
        let claude = claude
            .or_else(|| crate::orders::buzz().then_some(crate::claude_hooks::Event::NeedsInput));
        // A game's own vibration means something else: there the notice on the screen is enough.
        let game = self
            .controller
            .status
            .lock()
            .is_ok_and(|s| s.game.is_some());
        let haptics = !game
            && self
                .controller
                .config
                .lock()
                .is_ok_and(|c| c.claude_haptics);
        if let Some(event) = claude.filter(|_| haptics) {
            // Full strength so it is felt with the pad resting in the hands. Done: two long
            // pulses. Needs you: three shorter, quicker ones.
            let pulses: &[Segment] = match event {
                crate::claude_hooks::Event::Done => {
                    &[seg(0.0, 0.25, 1.0, false), seg(0.40, 0.25, 1.0, false)]
                }
                crate::claude_hooks::Event::NeedsInput => &[
                    seg(0.0, 0.15, 1.0, false),
                    seg(0.25, 0.15, 1.0, false),
                    seg(0.50, 0.15, 1.0, false),
                ],
                _ => &[],
            };
            let result = self.rumble.notice(&mut self.gilrs, Motor::Both, pulses);
            let what = match event {
                crate::claude_hooks::Event::Done => t!("app.claude_done"),
                crate::claude_hooks::Event::NeedsInput => t!("app.claude_needs_you"),
                _ => t!("app.claude_resumed"),
            };
            let text = match result {
                Ok(()) => t!("app.log_claude_rumble", what = what),
                Err(error) => t!("app.log_claude_rumble_failed", what = what, error = error),
            };
            self.state.push_log(EventKind::Rumble, text);
        }
        let toggled = self
            .controller
            .status
            .lock()
            .ok()
            .and_then(|mut s| s.toggled.take());
        if let Some(enabled) = toggled {
            let text = if enabled {
                t!("app.toast_controller_mode_on")
            } else {
                t!("app.toast_controller_mode_off")
            };
            self.toast(text.into(), true);
        }
        if window {
            self.sections(ui);
        }
        self.pace.panels(ctx);
        #[cfg(target_os = "macos")]
        let panel = {
            let ready = self.spaces.ready();
            let shows = ready && {
                glass::forget();
                self.draw_panels(ctx)
            };
            self.spaces.follow();
            // While it waits to be ready there is one about to open.
            shows || !ready
        };
        #[cfg(not(target_os = "macos"))]
        let panel = self.draw_panels(ctx);
        let shown = crate::pace::Shown {
            window: window && ctx.input(|i| i.viewport().visible()) != Some(false),
            // As egui decides it.
            painted: ctx.input(|i| i.viewport().visible()) != Some(false),
            panel,
            still: false,
            measures: matches!(self.tab, Tab::Live | Tab::Precision | Tab::Guided),
            moving: self.demo.is_some()
                || self.playing.is_some()
                || self.trigger_drive
                || !self.toasts.is_empty(),
        };
        self.pace.after(ctx, shown);
    }
}

impl TesterApp {
    /// What is in the main window.
    fn sections(&mut self, ui: &mut Ui) {
        let ctx = &ui.ctx().clone();
        egui::Panel::left("sidebar")
            .exact_size(SIDEBAR)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(SIDEBAR_FILL))
            .show(ui, |ui| self.sidebar(ui));
        egui::Panel::top("header")
            .exact_size(TOOLBAR)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(BG))
            .show(ui, |ui| self.header(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin {
                top: 8,
                ..egui::Margin::same(MARGIN as i8)
            }))
            .show(ui, |ui| {
                let area = ui.max_rect();
                match self.tab {
                    Tab::Live => self.live(ui, area),
                    Tab::Precision => self.precision(ui, area),
                    Tab::Rumble => self.rumble_view(ui, area),
                    Tab::Guided => self.guided_view(ui, area),
                    Tab::Buttons => self.pad_view(ui, area),
                    Tab::Controller => self.controller_view(ui, area),
                    Tab::Usage => self.activity_view(ui, area),
                    Tab::Tv => self.tv_view(ui, area),
                    Tab::Brain => self.brain_view(ui, area),
                }
            });
        self.draw_toasts(ctx);
    }
}

impl TesterApp {
    /// What shows over the other apps: the switcher, the Claude panel, labels and cues. Whether
    /// there is anything.
    fn draw_panels(&self, ctx: &egui::Context) -> bool {
        let (picker, jump, jump_target, hud, claude) = self
            .controller
            .status
            .lock()
            .map(|s| {
                let claude = s
                    .panel
                    .clone()
                    .map(|p| (p, s.board.clone(), s.error.clone()));
                let notice = s.notice.clone();
                let hud = s.hud.clone();
                (
                    s.picker.clone(),
                    s.jump,
                    s.jump_target,
                    hud,
                    (claude, notice),
                )
            })
            .unwrap_or_default();
        let (panel, notice) = claude;
        let dock = self.controller.config.lock().map(|c| c.dock);
        let dock = dock.unwrap_or_default();
        panel_view::show(ctx, panel.as_ref(), dock);
        if panel.is_none() {
            switcher_view::show_notice(ctx, notice.as_ref());
        }
        switcher_view::show(ctx, picker.as_ref(), dock);
        switcher_view::show_jump(ctx, jump, jump_target);
        let (capture, layer_since) = self
            .controller
            .status
            .lock()
            .map(|s| (s.capture, s.layer_since))
            .unwrap_or_default();
        let status = self.controller.status.lock();
        let dictation = status
            .ok()
            .and_then(|s| Some((s.dictation.clone()?, s.dictation_button, s.ordering)));
        // Over the bar, and also while you talk to it.
        let writes = dictation.as_ref().is_some_and(|(_, _, ordering)| !ordering);
        let talk = crate::conversation::shown().filter(|_| panel.is_none() && !writes);
        let order = crate::orders::bar().filter(|_| dictation.is_none() && panel.is_none());
        // What the brain says goes in the panel while it is open.
        let over = panel.is_some() || picker.is_some() || dictation.is_some();
        let card = crate::brain::card().filter(|_| !over && order.is_none() && talk.is_none());
        let pointed = crate::orders::mark().filter(|_| !over);
        if let Some(card) = &card {
            brain_view::show_card(ctx, card);
        }
        if let Some(target) = pointed {
            switcher_view::show_frame(ctx, target);
        }
        let anything = card.is_some()
            || pointed.is_some()
            || panel.is_some()
            || picker.is_some()
            || jump
            || capture.is_some()
            || dictation.is_some()
            || order.is_some()
            || talk.is_some();
        if let Some(chat) = &talk {
            let says = dictation.as_ref().map(|(view, button, _)| (view, *button));
            switcher_view::show_conversation(ctx, chat, order.as_ref(), says);
        } else if let Some((view, button, ordering)) = dictation.filter(|_| panel.is_none()) {
            switcher_view::show_dictation(ctx, &view, button, ordering);
        } else if let Some(bar) = &order {
            switcher_view::show_order(ctx, bar);
        }
        if let Some(selection) = &capture {
            panel_view::show_zone(ctx, selection, true);
        }
        let hud_on = self
            .controller
            .config
            .lock()
            .is_ok_and(|c| c.hud && c.enabled);
        // The switcher already says what is going on; the label would only cover it.
        if hud_on && picker.is_none() && panel.is_none() {
            switcher_view::show_hud(ctx, hud.as_ref());
        }
        // Even without those labels: nothing else says that LT has a second layer.
        if capture.is_none() && picker.is_none() && panel.is_none() {
            let config = self.controller.config.lock();
            let (on, at) = config.map_or((false, 0), |c| (c.enabled, c.profile));
            let profiles = self.controller.profiles.lock();
            let profiles = profiles
                .map(|p| std::sync::Arc::clone(&p))
                .unwrap_or_default();
            let profile = profiles.get(at).or_else(|| profiles.first());
            switcher_view::show_layer(ctx, layer_since.filter(|_| on), profile);
        }
        anything
    }
}

#[cfg(target_os = "macos")]
impl TesterApp {
    fn show_window(ctx: &egui::Context, visible: bool) {
        tray::set_dock_icon(visible);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(visible));
        if visible {
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    /// The menu bar icon: closing the window hides it (the controller mode keeps running), and the menu
    /// switches the main settings or brings the window back.
    fn menu_bar(&mut self, ctx: &egui::Context) {
        let Some(tray) = self.tray.as_ref() else {
            return;
        };
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            Self::show_window(ctx, false);
        }
        let mut config = self
            .controller
            .config
            .lock()
            .map(|c| c.clone())
            .unwrap_or_default();
        let before = config.clone();
        for command in tray.commands() {
            match command {
                tray::Command::Open => Self::show_window(ctx, true),
                tray::Command::ToggleController => config.enabled = !config.enabled,
                tray::Command::ToggleHud => config.hud = !config.hud,
                tray::Command::ToggleHaptics => config.claude_haptics = !config.claude_haptics,
                tray::Command::ToggleGame(id) => crate::games::toggle(&id),
                tray::Command::ToggleLogin => {
                    if let Err(error) = tray::set_login(!tray::login_enabled()) {
                        self.toast(error, false);
                    }
                }
                tray::Command::Quit => {
                    crate::activity::flush();
                    crate::leave::now();
                }
            }
        }
        if config.enabled != before.enabled
            || config.hud != before.hud
            || config.claude_haptics != before.claude_haptics
        {
            config.save();
            if let Ok(mut shared) = self.controller.config.lock() {
                *shared = config.clone();
            }
        }
        if let Some(tray) = self.tray.as_ref() {
            let status = self.controller.status.lock();
            let game = status.ok().and_then(|s| s.game.clone());
            tray.sync(&config, self.state.pad_name.as_deref(), game.as_deref());
        }
    }
}

pub fn run(demo: bool, tab: &str) -> Result<(), String> {
    let tab = match tab {
        "precision" => Tab::Precision,
        "rumble" => Tab::Rumble,
        "guided" => Tab::Guided,
        "buttons" => Tab::Buttons,
        // `mando` and `uso` are the old Spanish names, still accepted.
        "controller" | "mando" => Tab::Controller,
        "usage" | "uso" => Tab::Usage,
        "tv" => Tab::Tv,
        "brain" | "voice" => Tab::Brain,
        _ => Tab::Live,
    };
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../assets/icon/icon-256.png"))
        .map_err(|e| e.to_string())?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(std::sync::Arc::new(icon))
            .with_title("PadLab")
            .with_visible(!std::env::args().any(|a| a == "--background"))
            .with_transparent(true)
            .with_fullsize_content_view(true)
            .with_title_shown(false)
            .with_active(!crate::controller::Controller::still())
            .with_inner_size([1400.0, 860.0])
            .with_min_inner_size([1340.0, 780.0]),
        #[cfg(target_os = "macos")]
        event_loop_builder: Some(Box::new(|builder| {
            use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
            if crate::controller::Controller::still() {
                builder
                    .with_activate_ignoring_other_apps(false)
                    .with_activation_policy(ActivationPolicy::Accessory);
            }
        })),
        ..Default::default()
    };
    eframe::run_native(
        "PadLab",
        options,
        Box::new(move |cc| Ok(Box::new(TesterApp::new(cc, demo, tab)))),
    )
    .map_err(|error| error.to_string())
}
