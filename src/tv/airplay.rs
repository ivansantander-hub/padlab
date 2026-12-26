//! This computer's own screen on the TV. macOS gives apps no way to start AirPlay, so PadLab presses
//! what a person would: Control Center > Screen Mirroring > the TV.

use super::Error;

/// Puts the screen on the TV with that name, or takes it off. Returns whether it is there now.
#[cfg(target_os = "macos")]
pub fn turn(name: &str) -> Result<bool, Error> {
    use std::time::Duration;

    use crate::switcher::mac::{Control, shows_menu};

    const CENTER: &str = "com.apple.controlcenter";
    const BAR: &str = "com.apple.MenuBarAgent";
    let icon = || {
        let is = |id: &str, _: &str| id == "com.apple.menuextra.controlcenter";
        Control::find(BAR, &is).or_else(|| Control::find(CENTER, &is))
    };
    let open = || shows_menu(CENTER);
    let find = |is: &dyn Fn(&str, &str) -> bool| Control::find(CENTER, is).filter(|_| open());
    let module = || find(&|id, _| id == "controlcenter-screen-mirroring");
    let tv = || find(&|id, says| is_tv(id, says, name));

    if !crate::controller::accessibility_granted() {
        return settings();
    }
    let was = on(name);
    if !open() && !icon().is_some_and(|i| i.press()) {
        return settings();
    }
    // Its list may be open already.
    wait(Duration::from_secs(3), || open().then_some(()));
    if tv().is_none() {
        match wait(Duration::from_secs(3), module) {
            Some(module) if module.press() => {}
            _ => return settings(),
        }
    }
    let close = || {
        for _ in 0..3 {
            if !open() {
                break;
            }
            icon().map(|i| i.press());
            std::thread::sleep(Duration::from_millis(600));
        }
    };
    // One that dozes takes a while to say it is there.
    let Some(shown) = wait(Duration::from_secs(8), tv) else {
        close();
        return Err(Error::Unmirrored);
    };
    let changes = |limit| wait(limit, || (on(name) != was).then_some(())).is_some();
    let mut changed = shown.press();
    if was {
        // The system says yes to taking it off, and sometimes does nothing.
        changed = changed && changes(Duration::from_secs(3));
        for _ in 0..4 {
            if changed {
                break;
            }
            tv().map(|tv| tv.press());
            changed = changes(Duration::from_secs(3));
        }
    } else {
        // The first time the system asks for the code the TV shows: time to write it.
        changed = changed && changes(Duration::from_secs(40));
    }
    close();
    if changed {
        Ok(!was)
    } else {
        Err(Error::Unmirrored)
    }
}

#[cfg(not(target_os = "macos"))]
pub fn turn(_name: &str) -> Result<bool, Error> {
    Err(Error::Unmirrored)
}

/// Whether this computer's screen is on that TV.
pub fn on(name: &str) -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    let told = std::process::Command::new("system_profiler")
        .args(["SPDisplaysDataType", "-json"])
        .output();
    told.is_ok_and(|o| shows(&o.stdout, name))
}

fn shows(told: &[u8], name: &str) -> bool {
    let told: serde_json::Value = serde_json::from_slice(told).unwrap_or_default();
    let cards = told["SPDisplaysDataType"].as_array();
    let screens = cards
        .into_iter()
        .flatten()
        .filter_map(|c| c["spdisplays_ndrvs"].as_array())
        .flatten();
    let mut ours = screens.filter(|s| s["spdisplays_connection_type"] == "spdisplays_airplay");
    ours.any(|s| s["_name"] == name)
}

#[cfg(target_os = "macos")]
fn is_tv(id: &str, says: &str, name: &str) -> bool {
    id.starts_with("screen-mirroring-device-AirPlay") && says == name
}

#[cfg(target_os = "macos")]
fn wait<T>(limit: std::time::Duration, what: impl Fn() -> Option<T>) -> Option<T> {
    let end = std::time::Instant::now() + limit;
    loop {
        if let Some(it) = what() {
            return Some(it);
        }
        if std::time::Instant::now() > end {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

/// The system's screens, to add the TV by hand, when Control Center cannot be pressed.
#[cfg(target_os = "macos")]
fn settings() -> Result<bool, Error> {
    let opened = std::process::Command::new("open")
        .arg("x-apple.systempreferences:com.apple.Displays-Settings.extension")
        .status();
    if opened.is_ok_and(|s| s.success()) {
        Ok(false)
    } else {
        Err(Error::Unmirrored)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_screen_is_on_the_tv_only_over_airplay() {
        let told = |kind: &str| {
            format!(
                r#"{{"SPDisplaysDataType":[{{"spdisplays_ndrvs":[{{"_name":"Color LCD"}},
                {{"_name":"Den","spdisplays_connection_type":"{kind}"}}]}}]}}"#
            )
        };
        assert!(shows(told("spdisplays_airplay").as_bytes(), "Den"));
        assert!(!shows(told("spdisplays_airplay").as_bytes(), "Kitchen"));
        assert!(!shows(told("spdisplays_hdmi").as_bytes(), "Den"));
        assert!(!shows(b"", "Den"));
    }

    /// Takes the screen off the real TV or puts it on, and says which: `PADLAB_TV=name`.
    #[test]
    #[ignore = "moves the real screen"]
    fn turns_a_real_tv() {
        let name = std::env::var("PADLAB_TV").unwrap_or_default();
        let was = on(&name);
        assert_eq!(turn(&name), Ok(!was));
        assert_eq!(on(&name), !was);
    }
}
