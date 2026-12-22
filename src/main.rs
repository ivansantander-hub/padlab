//! PadLab: a cross-platform gamepad tester (buttons, sticks, triggers, raw codes, rumble).
//!
//! Modes:
//! - no arguments: the graphical tester (`--demo` feeds it a simulated pad);
//! - `wake`: send the init request third-party Xbox 360 pads need on macOS, once;
//! - `daemon`: keep watching USB and wake every such pad when it is plugged in.

// `t!` (interface texts) must be declared before the modules that use it.
#[macro_use]
mod i18n;
mod activity;
mod analysis;
mod app;
mod claude_hooks;
mod controller;
#[cfg(target_os = "macos")]
mod dictation_mac;
mod input;
mod jump;
mod keymap;
mod media;
mod rumble;
mod switcher;
mod ui;
mod usage;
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
    i18n::init();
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
            println!("dictation: {:?}", dictation_mac::toggle());
            ExitCode::SUCCESS
        }
        Some("media") => {
            println!("sonando: {}", media::playing());
            if let Some(arg) = std::env::args().nth(2) {
                println!("{}", media::apply(arg == "on"));
                if arg == "on" {
                    std::thread::sleep(std::time::Duration::from_secs(2));
                    println!("{}", media::apply(false));
                }
            }
            ExitCode::SUCCESS
        }
        Some("switcher") => {
            let t = std::time::Instant::now();
            let apps = switcher::apps();
            println!("{} apps in {:?}", apps.len(), t.elapsed());
            for app in apps.iter().take(8) {
                let t = std::time::Instant::now();
                let list = switcher::entries(app);
                println!(
                    "{} ({}) — {} entries in {:?}, icon pixels {:?}",
                    app.name,
                    app.bundle,
                    list.len(),
                    t.elapsed(),
                    app.icon
                        .as_ref()
                        .map(|i| i.chunks(4).filter(|p| p[3] > 0).count())
                );
                for e in list.iter().take(6) {
                    println!(
                        "    {} {} · {}{}",
                        e.kind,
                        e.label,
                        e.detail,
                        if e.current { " ●" } else { "" }
                    );
                }
            }
            ExitCode::SUCCESS
        }
        Some("jump") => {
            let t = std::time::Instant::now();
            let list = jump::targets();
            println!("{} targets in {:?}", list.len(), t.elapsed());
            for target in list.iter().take(5) {
                println!("    {target:?}");
            }
            ExitCode::SUCCESS
        }
        Some("go") => {
            let args: Vec<String> = std::env::args().collect();
            let app_query = args.get(2).map(String::as_str).unwrap_or("");
            let index: usize = args.get(3).and_then(|i| i.parse().ok()).unwrap_or(0);
            let Some(app) = switcher::apps()
                .into_iter()
                .find(|a| a.name.contains(app_query))
            else {
                println!("no app matches {app_query}");
                return ExitCode::FAILURE;
            };
            let list = switcher::entries(&app);
            let result = match list.get(index) {
                Some(entry) => switcher::go(&entry.target),
                None => switcher::activate(app.pid),
            };
            println!("{} #{index}: {result:?}", app.name);
            ExitCode::SUCCESS
        }
        // Claude Code hooks call this; it hands the event to the running app and never fails.
        Some("notify") => {
            claude_hooks::notify(std::env::args().nth(2).as_deref().unwrap_or(""));
            ExitCode::SUCCESS
        }
        Some("hooks") => {
            let result =
                match std::env::args().nth(2).as_deref() {
                    Some("install") => claude_hooks::install()
                        .map(|n| format!("installed in {n} configuration(s)")),
                    Some("uninstall") => claude_hooks::uninstall()
                        .map(|n| format!("removed from {n} configuration(s)")),
                    _ => {
                        let (ready, total) = claude_hooks::status();
                        Ok(format!(
                            "{ready} of {total} Claude Code configuration(s) vibrate the pad"
                        ))
                    }
                };
            match result {
                Ok(text) => {
                    println!("{text}");
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("probe") => {
            input::probe(std::time::Duration::from_secs(6));
            ExitCode::SUCCESS
        }
        Some("-h" | "--help") => {
            println!(
                "usage: padlab [--demo] [--tab=live|precision|rumble|guided|controller|usage] | wake | daemon | hooks [install|uninstall] | notify <stop|notification>"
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
