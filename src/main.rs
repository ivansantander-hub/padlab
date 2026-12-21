//! PadLab: a cross-platform gamepad tester (buttons, sticks, triggers, raw codes, rumble).
//!
//! Modes:
//! - no arguments: the graphical tester (`--demo` feeds it a simulated pad);
//! - `wake`: send the init request third-party Xbox 360 pads need on macOS, once;
//! - `daemon`: keep watching USB and wake every such pad when it is plugged in.

mod analysis;
mod app;
#[cfg(target_os = "macos")]
mod dictation_mac;
mod input;
mod mando;
mod rumble;
mod ui;
mod wake;

use std::process::ExitCode;

fn has_flag(name: &str) -> bool {
    std::env::args().any(|arg| arg == name)
}

/// Value of `--name=value`.
fn flag_value(name: &str) -> Option<String> {
    let prefix = format!("{name}=");
    std::env::args().find_map(|arg| arg.strip_prefix(&prefix).map(str::to_string))
}

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("wake") => match wake::wake_all() {
            Ok(0) => {
                println!("no Xbox 360 controller found");
                ExitCode::from(1)
            }
            Ok(count) => {
                println!("{count} controller(s) initialized");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("wake failed: {error}");
                ExitCode::from(2)
            }
        },
        Some("daemon") => wake::daemon(),
        #[cfg(target_os = "macos")]
        Some("dictate") => {
            std::thread::sleep(std::time::Duration::from_secs(1));
            println!("dictation menu pressed: {}", dictation_mac::toggle());
            ExitCode::SUCCESS
        }
        Some("probe") => {
            input::probe(std::time::Duration::from_secs(6));
            ExitCode::SUCCESS
        }
        Some("-h" | "--help") => {
            println!(
                "usage: padlab [--demo] [--tab=live|precision|rumble|guided|mando] | wake | daemon"
            );
            ExitCode::SUCCESS
        }
        _ => match app::run(has_flag("--demo"), &flag_value("--tab").unwrap_or_default()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::from(1)
            }
        },
    }
}
