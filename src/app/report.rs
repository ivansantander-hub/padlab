//! The Markdown report the guided diagnostic exports.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use super::guided::Felt;
use super::{Check, TesterApp, health};
use crate::analysis::StickAnalyzer;

/// UTC civil date and time from Unix seconds (Howard Hinnant's days-to-civil).
fn utc(secs: u64) -> (i64, u32, u32, u32, u32) {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (
        year,
        month,
        day,
        (rem / 3600) as u32,
        ((rem % 3600) / 60) as u32,
    )
}

fn downloads_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    match home {
        Some(home) if home.join("Downloads").is_dir() => home.join("Downloads"),
        Some(home) => home,
        None => PathBuf::from("."),
    }
}

fn stick_lines(stick: &str, a: &StickAnalyzer) -> String {
    let not_measured = || t!("report.not_measured").to_string();
    let rim = match a.weak_sectors() {
        Some(0) => t!("report.rim_full").to_string(),
        Some(w) => t!("report.rim_weak", weak = w),
        None => not_measured(),
    };
    let shape = match (a.squareness(), a.circularity_error()) {
        (Some(r), Some(e)) => t!(
            "report.shape_vs_circle",
            shape = if r > 1.2 {
                t!("report.shape_square")
            } else if r > 1.08 {
                t!("report.shape_mid")
            } else {
                t!("report.shape_round")
            },
            error = format!("{e:.1}"),
        ),
        _ => not_measured(),
    };
    let drift = a
        .rest_offset
        .map_or_else(not_measured, |o| format!("{o:.3}"));
    let deadzone = a
        .suggested_deadzone()
        .map_or("—".to_string(), |d| format!("{:.0} %", d * 100.0));
    let resolution = a.resolution_steps().map_or_else(not_measured, |r| {
        t!("report.resolution_per_axis", steps = r)
    });
    t!(
        "report.stick_section",
        stick = stick,
        rim = rim,
        shape = shape,
        drift = drift,
        deadzone = deadzone,
        resolution = resolution,
    )
}

impl TesterApp {
    pub(super) fn report_markdown(&self) -> String {
        let s = &self.state;
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let (y, mo, d, h, mi) = utc(secs);
        let (score, checks) = health(s);
        let mut out = t!(
            "report.header",
            pad = s.pad_name.as_deref().unwrap_or(t!("report.not_connected")),
            date = format!("{y}-{mo:02}-{d:02} {h:02}:{mi:02}"),
            score = format!("{:.0}", score * 100.0),
        );
        for (label, check, hint) in &checks {
            let result = match check {
                Check::Pass => t!("report.passed").to_string(),
                Check::Fail => t!("report.failed").to_string(),
                Check::Pending => t!("report.pending", hint = hint),
            };
            out.push_str(&format!("| {label} | {result} |\n"));
        }
        let rumble = match self.guided.felt {
            Some(Felt::Both) => t!("report.rumble_both"),
            Some(Felt::One) => t!("report.rumble_one"),
            Some(Felt::Nothing) => t!("report.rumble_nothing"),
            None => t!("report.untested"),
        };
        out.push_str(&t!("report.rumble_and_buttons", rumble = rumble));
        let face = crate::pads::active();
        for control in face.controls() {
            let count = s.presses.get(&control).copied().unwrap_or(0);
            out.push_str(&format!(
                "| {} | {} |\n",
                face.printed(control),
                if count == 0 {
                    t!("report.untested").to_string()
                } else {
                    count.to_string()
                }
            ));
        }
        let yes_no = |full: bool| {
            if full {
                t!("report.yes")
            } else {
                t!("report.no")
            }
        };
        out.push_str(&t!(
            "report.triggers",
            lt_peak = format!("{:.0}", s.lt.peak * 100.0),
            lt_full = yes_no(s.lt.full_travel),
            rt_peak = format!("{:.0}", s.rt.peak * 100.0),
            rt_full = yes_no(s.rt.full_travel),
        ));
        out.push_str(&stick_lines(t!("report.stick_left"), &s.left));
        out.push('\n');
        out.push_str(&stick_lines(t!("report.stick_right"), &s.right));
        out.push_str(&t!(
            "report.input_rate",
            measured = s.rate.peak.map_or_else(
                || t!("report.not_measured").to_string(),
                |p| format!("{p:.0} Hz")
            ),
            declared = self.declared_hz.map_or_else(
                || t!("report.not_available").to_string(),
                |d| format!("{d:.0} Hz")
            ),
        ));
        out
    }

    pub(super) fn export_report(&mut self) {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let (y, mo, d, h, mi) = utc(secs);
        let stamp = format!("{y}{mo:02}{d:02}-{h:02}{mi:02}");
        let path = downloads_dir().join(t!("report.file_name", stamp = stamp));
        match std::fs::write(&path, self.report_markdown()) {
            Ok(()) => self.toast(t!("report.saved", path = path.display()), true),
            Err(error) => self.toast(t!("report.save_failed", error = error), false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::utc;

    #[test]
    fn civil_dates_from_unix_seconds() {
        assert_eq!(utc(0), (1970, 1, 1, 0, 0));
        assert_eq!(utc(951_782_400), (2000, 2, 29, 0, 0));
        assert_eq!(utc(1_797_632_067), (2026, 12, 18, 22, 14));
    }
}
