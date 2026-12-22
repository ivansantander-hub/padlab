//! The usage tab: how much of your day goes through the keyboard, the trackpad, the mouse, the
//! pad and your voice, and whether the pad is taking over (see [`crate::activity`]).

use std::collections::HashMap;

use eframe::egui::{self, Align2, Color32, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, Vec2};

use super::{GUTTER, TesterApp, place};
use crate::activity::{self, BASELINE_DAYS, Day, Device, MIN_DAY, Source, Store};
use crate::ui::theme::{self, ACCENT, AMBER, BLUE, CYAN, FAINT, GREEN, MUTED, TEXT, WELL};
use crate::ui::widgets;

/// The period picker: today, the last 7 days, the last 30 days.
fn periods() -> [&'static str; 3] {
    [
        t!("activity_view.period_today"),
        t!("activity_view.period_week"),
        t!("activity_view.period_month"),
    ]
}

/// Short month names, January first.
fn months() -> [&'static str; 12] {
    [
        t!("activity_view.month_jan"),
        t!("activity_view.month_feb"),
        t!("activity_view.month_mar"),
        t!("activity_view.month_apr"),
        t!("activity_view.month_may"),
        t!("activity_view.month_jun"),
        t!("activity_view.month_jul"),
        t!("activity_view.month_aug"),
        t!("activity_view.month_sep"),
        t!("activity_view.month_oct"),
        t!("activity_view.month_nov"),
        t!("activity_view.month_dec"),
    ]
}
const PINK: Color32 = Color32::from_rgb(236, 112, 178);
/// Days on the trend chart.
const TREND_DAYS: i64 = 30;

fn color(device: Device) -> Color32 {
    match device {
        Device::Keyboard => BLUE,
        Device::Trackpad => CYAN,
        Device::Mouse => PINK,
        Device::Pad => ACCENT,
        Device::Voice => AMBER,
    }
}

/// `6 h 12 min`, `12 min`, `40 s`.
fn duration(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{} min", s / 60),
        _ => format!("{} h {} min", s / 3600, s % 3600 / 60),
    }
}

/// `2026-12-21` → `21 dic` (`Dec 21` in English).
fn short_date(date: &str) -> String {
    let mut parts = date.split('-').skip(1);
    let month: usize = parts.next().and_then(|m| m.parse().ok()).unwrap_or(1);
    let day: u32 = parts.next().and_then(|d| d.parse().ok()).unwrap_or(1);
    t!(
        "activity_view.short_date",
        day = day,
        month = months()[month.clamp(1, 12) - 1]
    )
}

fn percent(share: f64) -> String {
    format!("{:.0} %", share * 100.0)
}

/// The app's name for a bundle id, looked up once.
fn app_name(cache: &mut HashMap<String, String>, bundle: &str) -> String {
    cache
        .entry(bundle.to_string())
        .or_insert_with(|| {
            crate::switcher::app_name(bundle)
                .unwrap_or_else(|| bundle.rsplit('.').next().unwrap_or(bundle).to_string())
        })
        .clone()
}

impl TesterApp {
    pub(super) fn activity_view(&mut self, ui: &mut Ui, area: Rect) {
        let (store, source) = activity::snapshot();
        let today = activity::date(activity::unix_now());
        let from = match self.usage_period {
            0 => today.clone(),
            1 => activity::days_before(&today, 6),
            _ => activity::days_before(&today, 29),
        };
        let period = store.sum(&from, &today);
        let week = store.sum(&activity::days_before(&today, 6), &today);
        let last_week = store.sum(
            &activity::days_before(&today, 13),
            &activity::days_before(&today, 7),
        );
        let baseline = store.baseline();

        let top_h = 156.0;
        let cards_h = 140.0; // a note may take two lines
        let top = Rect::from_min_size(area.min, Vec2::new(area.width(), top_h));
        place(ui, top, |ui| {
            widgets::card(ui, top.size(), "", |ui| {
                self.split(ui, &period, top.width() - 38.0);
            });
        });

        let card_w = (area.width() - 2.0 * GUTTER) / 3.0;
        let row = area.top() + top_h + GUTTER;
        let card = |i: f32| {
            Rect::from_min_size(
                Pos2::new(area.left() + i * (card_w + GUTTER), row),
                Vec2::new(card_w, cards_h),
            )
        };
        place(ui, card(0.0), |ui| {
            widgets::card(
                ui,
                card(0.0).size(),
                t!("activity_view.hand_switches"),
                |ui| {
                    switches_card(ui, &store, &period, baseline.as_ref());
                },
            );
        });
        place(ui, card(1.0), |ui| {
            widgets::card(ui, card(1.0).size(), t!("activity_view.time_saved"), |ui| {
                let actions: u64 = period.actions.values().sum();
                big(ui, &duration(period.saved), TEXT);
                widgets::faint_text(ui, &t!("activity_view.actions_klm", count = actions));
            });
        });
        place(ui, card(2.0), |ui| {
            widgets::card(
                ui,
                card(2.0).size(),
                t!("activity_view.pad_this_week"),
                |ui| {
                    week_card(ui, &week, &last_week);
                },
            );
        });

        let bottom = row + cards_h + GUTTER;
        let rest = area.bottom() - bottom;
        let left_w = (area.width() - GUTTER) * 0.56;
        let left = Rect::from_min_size(Pos2::new(area.left(), bottom), Vec2::new(left_w, rest));
        let right = Rect::from_min_max(
            Pos2::new(left.right() + GUTTER, bottom),
            Pos2::new(area.right(), area.bottom()),
        );
        place(ui, left, |ui| {
            widgets::card(ui, left.size(), t!("activity_view.trend_title"), |ui| {
                trend(ui, &store, &today, Vec2::new(left_w - 38.0, rest - 150.0));
                ui.add_space(8.0);
                source_line(ui, source);
            });
        });
        place(ui, right, |ui| {
            widgets::card(ui, right.size(), t!("activity_view.by_app"), |ui| {
                self.apps(ui, &period, right.width() - 38.0);
                ui.add_space(10.0);
                ui.label(
                    RichText::new(t!("activity_view.pad_actions"))
                        .font(theme::semibold(11.0))
                        .color(MUTED)
                        .extra_letter_spacing(1.2),
                );
                ui.add_space(4.0);
                actions(ui, &period);
            });
        });
    }

    /// Title, period picker and the bar with each device's share.
    fn split(&mut self, ui: &mut Ui, period: &Day, width: f32) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(t!("activity_view.how_you_use")).font(theme::heavy(22.0)));
            ui.add_space(14.0);
            ui.label(
                RichText::new(t!(
                    "activity_view.active",
                    duration = duration(period.total())
                ))
                .font(theme::semibold(14.0))
                .color(MUTED),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(i) = widgets::segmented(ui, &periods(), self.usage_period, 270.0) {
                    self.usage_period = i;
                }
            });
        });
        ui.add_space(10.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 26.0), Sense::hover());
        ui.painter().rect_filled(rect, 8.0, WELL);
        let total = period.total();
        if total > 0.0 {
            let mut x = rect.left();
            for device in Device::ALL {
                let w = rect.width() * (period.seconds[device.index()] / total) as f32;
                if w < 0.5 {
                    continue;
                }
                let r = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(w, rect.height()));
                ui.painter()
                    .rect_filled(r.shrink2(Vec2::new(1.0, 0.0)), 6.0, color(device));
                x += w;
            }
        } else {
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                t!("activity_view.no_data"),
                theme::regular(12.5),
                FAINT,
            );
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            for device in Device::ALL {
                let (dot, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 5.0, color(device));
                ui.label(
                    RichText::new(format!(
                        "{} {}",
                        device.label(),
                        percent(period.share(device))
                    ))
                    .font(theme::semibold(13.0))
                    .color(TEXT),
                );
                ui.add_space(14.0);
            }
            ui.add_space(6.0);
            ui.label(
                RichText::new(t!(
                    "activity_view.keys_clicks",
                    keys = period.keys,
                    clicks = period.clicks
                ))
                .font(theme::regular(12.5))
                .color(FAINT),
            );
        });
    }

    /// The apps with the most use in the period, with their split and a hint where the pad
    /// could take over from the pointer.
    fn apps(&mut self, ui: &mut Ui, period: &Day, width: f32) {
        let mut apps: Vec<(&String, &[f64; 5])> = period.apps.iter().collect();
        apps.sort_by(|a, b| b.1.iter().sum::<f64>().total_cmp(&a.1.iter().sum::<f64>()));
        if apps.is_empty() {
            widgets::faint_text(ui, t!("activity_view.apps_empty"));
            return;
        }
        for (bundle, seconds) in apps.into_iter().take(6) {
            let total: f64 = seconds.iter().sum();
            if total < 1.0 {
                continue;
            }
            let name = app_name(&mut self.app_names, bundle);
            let share = |d: Device| seconds[d.index()] / total;
            let pointer = share(Device::Trackpad) + share(Device::Mouse);
            let (row, _) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::hover());
            let p = ui.painter();
            let name_w = 118.0;
            let label: String = name.chars().take(15).collect();
            p.text(
                Pos2::new(row.left(), row.center().y),
                Align2::LEFT_CENTER,
                label,
                theme::semibold(13.0),
                TEXT,
            );
            let bar = Rect::from_min_size(
                Pos2::new(row.left() + name_w, row.center().y - 6.0),
                Vec2::new(width - name_w - 150.0, 12.0),
            );
            p.rect_filled(bar, 5.0, WELL);
            let mut x = bar.left();
            for device in Device::ALL {
                let w = bar.width() * share(device) as f32;
                if w >= 0.5 {
                    p.rect_filled(
                        Rect::from_min_size(Pos2::new(x, bar.top()), Vec2::new(w, bar.height())),
                        3.0,
                        color(device),
                    );
                    x += w;
                }
            }
            let detail = t!(
                "activity_view.app_detail",
                duration = duration(total),
                percent = percent(share(Device::Pad))
            );
            p.text(
                Pos2::new(bar.right() + 10.0, row.center().y),
                Align2::LEFT_CENTER,
                detail,
                theme::mono(11.5),
                MUTED,
            );
            if pointer > 0.5 && share(Device::Pad) < 0.1 && total >= 600.0 {
                let response = ui.interact(row, ui.id().with(("map-hint", bundle)), Sense::hover());
                ui.painter().text(
                    Pos2::new(row.right(), row.center().y),
                    Align2::RIGHT_CENTER,
                    t!("activity_view.map_hint"),
                    theme::semibold(12.0),
                    AMBER,
                );
                response.on_hover_text(t!("activity_view.map_hint_tooltip"));
            }
        }
    }
}

fn big(ui: &mut Ui, text: &str, color: Color32) {
    ui.label(RichText::new(text).font(theme::heavy(30.0)).color(color));
}

fn switches_card(ui: &mut Ui, store: &Store, period: &Day, baseline: Option<&Day>) {
    match period.switches_per_hour() {
        Some(rate) => big(
            ui,
            &t!("activity_view.per_hour", rate = format!("{rate:.0}")),
            TEXT,
        ),
        None => big(ui, "—", FAINT),
    }
    let base_rate = baseline.and_then(Day::switches_per_hour);
    match (period.switches_per_hour(), base_rate) {
        (Some(rate), Some(base)) if base > 0.0 => {
            let change = (rate - base) / base;
            let percent = format!("{:.0}", change.abs() * 100.0);
            let base = format!("{base:.0}");
            let (text, tint) = if change <= 0.0 {
                (
                    t!(
                        "activity_view.below_baseline",
                        percent = percent,
                        base = base
                    ),
                    GREEN,
                )
            } else {
                (
                    t!(
                        "activity_view.above_baseline",
                        percent = percent,
                        base = base
                    ),
                    AMBER,
                )
            };
            ui.label(RichText::new(text).font(theme::semibold(12.5)).color(tint));
        }
        _ => {
            let have = store.days.values().filter(|d| d.total() >= MIN_DAY).count();
            widgets::faint_text(
                ui,
                &t!(
                    "activity_view.baseline_pending",
                    days = BASELINE_DAYS,
                    have = have
                ),
            );
        }
    }
}

fn week_card(ui: &mut Ui, week: &Day, last_week: &Day) {
    let now = week.share(Device::Pad) * 100.0;
    if last_week.total() < MIN_DAY {
        big(ui, &format!("{now:.0} %"), ACCENT);
        widgets::faint_text(ui, t!("activity_view.no_last_week"));
        return;
    }
    let before = last_week.share(Device::Pad) * 100.0;
    let delta = now - before;
    let tint = if delta >= 0.0 { GREEN } else { AMBER };
    big(
        ui,
        &t!("activity_view.points", delta = format!("{delta:+.0}")),
        tint,
    );
    widgets::faint_text(
        ui,
        &t!(
            "activity_view.week_compare",
            now = format!("{now:.0}"),
            before = format!("{before:.0}")
        ),
    );
}

/// Daily share with the pad over the last month, its 7-day average and the baseline.
fn trend(ui: &mut Ui, store: &Store, today: &str, size: Vec2) {
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 10.0, WELL);
    let dates: Vec<String> = (0..TREND_DAYS)
        .rev()
        .map(|i| activity::days_before(today, i))
        .collect();
    let empty = Day::default();
    let days: Vec<&Day> = dates
        .iter()
        .map(|d| store.days.get(d).unwrap_or(&empty))
        .collect();
    let daily: Vec<Option<f64>> = days
        .iter()
        .map(|d| (d.total() >= 60.0).then(|| d.share(Device::Pad)))
        .collect();
    // 7-day average: the pad's time over all the time of the window (not a mean of means).
    let average: Vec<Option<f64>> = (0..days.len())
        .map(|i| {
            let mut sum = Day::default();
            for day in &days[i.saturating_sub(6)..=i] {
                sum.add(day);
            }
            (sum.total() >= 60.0).then(|| sum.share(Device::Pad))
        })
        .collect();
    let base = store.baseline().map(|b| b.share(Device::Pad));
    let peak = daily
        .iter()
        .chain(&average)
        .flatten()
        .copied()
        .chain(base)
        .fold(0.1_f64, f64::max);
    let top = ((peak * 10.0).ceil() / 10.0).min(1.0);
    let plot = Rect::from_min_max(
        rect.min + Vec2::new(40.0, 14.0),
        rect.max - Vec2::new(16.0, 26.0),
    );
    let x = |i: usize| plot.left() + plot.width() * i as f32 / (TREND_DAYS - 1) as f32;
    let y = |v: f64| plot.bottom() - plot.height() * (v / top) as f32;
    for step in 0..=2 {
        let v = top * f64::from(step) / 2.0;
        p.line_segment(
            [Pos2::new(plot.left(), y(v)), Pos2::new(plot.right(), y(v))],
            Stroke::new(1.0_f32, Color32::from_white_alpha(10)),
        );
        p.text(
            Pos2::new(plot.left() - 8.0, y(v)),
            Align2::RIGHT_CENTER,
            percent(v),
            theme::mono(10.5),
            FAINT,
        );
    }
    for (i, align) in [(0, Align2::LEFT_TOP), (dates.len() - 1, Align2::RIGHT_TOP)] {
        p.text(
            Pos2::new(x(i), plot.bottom() + 8.0),
            align,
            short_date(&dates[i]),
            theme::mono(10.5),
            FAINT,
        );
    }
    if let Some(end) = store.baseline_end()
        && let Some(i) = dates.iter().position(|d| d == end)
    {
        p.extend(Shape::dashed_line(
            &[Pos2::new(x(i), plot.top()), Pos2::new(x(i), plot.bottom())],
            Stroke::new(1.0_f32, MUTED),
            4.0,
            4.0,
        ));
        p.text(
            Pos2::new(x(i) + 4.0, plot.top()),
            Align2::LEFT_TOP,
            t!("activity_view.baseline"),
            theme::regular(10.5),
            MUTED,
        );
    }
    if let Some(base) = base {
        p.extend(Shape::dashed_line(
            &[
                Pos2::new(plot.left(), y(base)),
                Pos2::new(plot.right(), y(base)),
            ],
            Stroke::new(1.0_f32, FAINT),
            6.0,
            5.0,
        ));
    }
    for (i, v) in daily.iter().enumerate() {
        if let Some(v) = v {
            p.circle_filled(Pos2::new(x(i), y(*v)), 2.5, ACCENT.gamma_multiply(0.45));
        }
    }
    // The average as connected runs (a day without use breaks the line).
    let mut run: Vec<Pos2> = Vec::new();
    for (i, v) in average.iter().enumerate() {
        match v {
            Some(v) => run.push(Pos2::new(x(i), y(*v))),
            None => {
                flush(p, &mut run);
            }
        }
    }
    flush(p, &mut run);
    if daily.iter().all(Option::is_none) {
        p.text(
            plot.center(),
            Align2::CENTER_CENTER,
            t!("activity_view.trend_empty"),
            theme::regular(12.5),
            FAINT,
        );
    }
    if let Some(pos) = response.hover_pos() {
        let i = (((pos.x - plot.left()) / plot.width()) * (TREND_DAYS - 1) as f32)
            .round()
            .clamp(0.0, (TREND_DAYS - 1) as f32) as usize;
        p.line_segment(
            [Pos2::new(x(i), plot.top()), Pos2::new(x(i), plot.bottom())],
            Stroke::new(1.0_f32, Color32::from_white_alpha(40)),
        );
        let text = match (daily[i], average[i]) {
            (Some(d), Some(a)) => t!(
                "activity_view.hover_day",
                date = short_date(&dates[i]),
                day = percent(d),
                average = percent(a),
                duration = duration(days[i].total())
            ),
            _ => t!("activity_view.hover_no_use", date = short_date(&dates[i])),
        };
        p.text(
            Pos2::new(plot.right(), plot.top()),
            Align2::RIGHT_TOP,
            text,
            theme::semibold(11.5),
            TEXT,
        );
    }
}

fn flush(p: &egui::Painter, run: &mut Vec<Pos2>) {
    if run.len() == 1 {
        p.circle_filled(run[0], 3.0, ACCENT);
    } else if run.len() > 1 {
        p.add(Shape::line(
            std::mem::take(run),
            Stroke::new(2.5_f32, ACCENT),
        ));
    }
    run.clear();
}

/// How the keyboard and pointer are being read, and the privacy promise.
fn source_line(ui: &mut Ui, source: Source) {
    ui.horizontal(|ui| match source {
        Source::Devices => widgets::pill(ui, GREEN, t!("activity_view.source_devices")),
        Source::Approximate => {
            widgets::pill(ui, AMBER, t!("activity_view.source_approximate"));
            if widgets::ghost_button(
                ui,
                t!("activity_view.grant_permission"),
                Vec2::new(120.0, 30.0),
            )
            .clicked()
            {
                activity::request_permission();
            }
        }
        Source::Off => widgets::pill(ui, FAINT, t!("activity_view.source_starting")),
    });
    ui.add_space(4.0);
    widgets::faint_text(ui, t!("activity_view.privacy"));
}

/// The pad actions used most in the period.
fn actions(ui: &mut Ui, period: &Day) {
    // Old files stored built-in actions by their Spanish label: merge them with their id.
    let mut merged: HashMap<&str, u64> = HashMap::new();
    for (stored, n) in &period.actions {
        *merged.entry(activity::action_id(stored)).or_default() += n;
    }
    let mut list: Vec<(&str, u64)> = merged.into_iter().collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    if list.is_empty() {
        widgets::faint_text(ui, t!("activity_view.actions_empty"));
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
        for (id, n) in list.into_iter().take(10) {
            widgets::pill(ui, ACCENT, &format!("{} {n}", activity::action_name(id)));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_and_dates_read_naturally() {
        assert_eq!(duration(40.0), "40 s");
        assert_eq!(duration(720.0), "12 min");
        assert_eq!(duration(22_320.0), "6 h 12 min");
        assert_eq!(short_date("2026-12-21"), "21 dic");
    }
}
