//! The Markdown report the guided diagnostic exports.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use super::guided::Felt;
use super::{Check, TesterApp, health};
use crate::analysis::StickAnalyzer;
use crate::input::Control;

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

fn stick_lines(name: &str, a: &StickAnalyzer) -> String {
    let rim = match a.weak_sectors() {
        Some(0) => "llega al tope en todo el giro".to_string(),
        Some(w) => format!("{w} zona(s) sin llegar al tope"),
        None => "sin medir".to_string(),
    };
    let shape = match (a.squareness(), a.circularity_error()) {
        (Some(r), Some(e)) => format!(
            "{} ({e:.1} % vs. círculo)",
            if r > 1.2 {
                "cuadrada"
            } else if r > 1.08 {
                "intermedia"
            } else {
                "circular"
            }
        ),
        _ => "sin medir".to_string(),
    };
    let drift = a
        .rest_offset
        .map_or("sin medir".to_string(), |o| format!("{o:.3}"));
    let deadzone = a
        .suggested_deadzone()
        .map_or("—".to_string(), |d| format!("{:.0} %", d * 100.0));
    let resolution = a
        .resolution_steps()
        .map_or("sin medir".to_string(), |r| format!("≈ {r} pasos por eje"));
    format!(
        "### Stick {name}\n\n| Medida | Valor |\n|---|---|\n| Borde | {rim} |\n| Forma de salida | {shape} |\n| Drift en reposo | {drift} |\n| Zona muerta sugerida | {deadzone} |\n| Resolución | {resolution} |\n"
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
        let mut out = format!(
            "# Informe del control\n\n- **Control:** {}\n- **Fecha:** {y}-{mo:02}-{d:02} {h:02}:{mi:02} UTC\n- **Salud:** {:.0} / 100\n\n## Pruebas\n\n| Prueba | Resultado |\n|---|---|\n",
            s.pad_name.as_deref().unwrap_or("sin conectar"),
            score * 100.0
        );
        for (label, check, hint) in &checks {
            let result = match check {
                Check::Pass => "aprobado".to_string(),
                Check::Fail => "**falla**".to_string(),
                Check::Pending => format!("pendiente ({hint})"),
            };
            out.push_str(&format!("| {label} | {result} |\n"));
        }
        let rumble = match self.guided.felt {
            Some(Felt::Both) => "se sintió en las dos manos",
            Some(Felt::One) => "**solo en una mano**",
            Some(Felt::Nothing) => "**no se sintió**",
            None => "sin probar",
        };
        out.push_str(&format!(
            "| Vibración | {rumble} |\n\n## Botones\n\n| Botón | Pulsaciones |\n|---|---|\n"
        ));
        for control in Control::ALL {
            let count = s.presses.get(&control).copied().unwrap_or(0);
            out.push_str(&format!(
                "| {} | {} |\n",
                control.label(),
                if count == 0 {
                    "sin probar".to_string()
                } else {
                    count.to_string()
                }
            ));
        }
        out.push_str(&format!(
            "\n## Gatillos\n\n| Gatillo | Máximo | Recorrido completo |\n|---|---|---|\n| LT | {:.0} % | {} |\n| RT | {:.0} % | {} |\n\n## Sticks\n\n",
            s.lt.peak * 100.0,
            if s.lt.full_travel { "sí" } else { "no" },
            s.rt.peak * 100.0,
            if s.rt.full_travel { "sí" } else { "no" }
        ));
        out.push_str(&stick_lines("izquierdo", &s.left));
        out.push('\n');
        out.push_str(&stick_lines("derecho", &s.right));
        out.push_str(&format!(
            "\n## Tasa de entrada\n\n- Máximo sostenido medido: {}\n- Declarado por USB: {}\n\n_Generado por Probador de control. Una salida cuadrada es normal en muchos controles y no es un defecto._\n",
            s.rate.peak.map_or("sin medir".to_string(), |p| format!("{p:.0} Hz")),
            self.declared_hz.map_or("no disponible".to_string(), |d| format!("{d:.0} Hz"))
        ));
        out
    }

    pub(super) fn export_report(&mut self) {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let (y, mo, d, h, mi) = utc(secs);
        let path =
            downloads_dir().join(format!("informe-control-{y}{mo:02}{d:02}-{h:02}{mi:02}.md"));
        match std::fs::write(&path, self.report_markdown()) {
            Ok(()) => self.toast(format!("Informe guardado en {}", path.display()), true),
            Err(error) => self.toast(format!("No se pudo guardar el informe: {error}"), false),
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
