//! PadLab: a macOS gamepad tester (buttons, sticks, triggers, raw codes, rumble) and controller mode; the tester also builds on Windows and Linux.
//!
//! Modes:
//! - no arguments: the graphical tester (`--demo` feeds it a simulated pad);
//! - `wake`: send the init request third-party Xbox 360 pads need on macOS, once;
//! - `daemon`: keep watching USB and wake every such pad when it is plugged in.

// `t!` (interface texts) must be declared before the modules that use it.
#[macro_use]
mod i18n;
mod activity;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod agents;
mod analysis;
mod app;
mod arrange;
mod assistant;
mod brain;
mod changes;
mod claude_hooks;
mod clipboard;
mod commands;
mod console;
mod controller;
mod conversation;
mod dictation;
#[cfg(target_os = "macos")]
mod dictation_mac;
mod floating;
mod folders;
mod games;
mod history;
mod input;
mod jump;
mod keymap;
mod leave;
mod letters;
mod measure;
mod media;
mod menu;
mod orders;
mod pace;
mod pads;
mod page;
mod panel;
mod pointer;
mod recap;
mod rumble;
mod schedule;
mod search;
mod sessions;
mod shot;
mod spaces;
mod speech;
mod standin;
mod status;
mod steps;
mod subagents;
mod switcher;
mod system;
mod tabs;
mod talk;
mod touch;
mod tv;
mod typing;
#[cfg(target_os = "macos")]
mod typing_mac;
mod ui;
mod usage;
mod wake;
mod words;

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
    pads::init(flag_value("--pad").as_deref());
    match std::env::args().nth(1).as_deref() {
        Some("wake") => match wake::wake_all() {
            Ok(0) => {
                println!("{}", t!("main.wake_none_found"));
                ExitCode::from(1)
            }
            Ok(count) => {
                println!("{}", i18n::plural("main.wake_initialized", count));
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{}", t!("main.wake_failed", error = error));
                ExitCode::from(2)
            }
        },
        Some("daemon") => wake::daemon(),
        Some("orders") => match std::env::args().nth(2).as_deref() {
            Some("clear") => match measure::erase().and_then(|()| conversation::erase()) {
                Ok(()) => {
                    println!("{}", t!("measure.erased"));
                    ExitCode::SUCCESS
                }
                Err(why) => {
                    eprintln!("{why}");
                    ExitCode::FAILURE
                }
            },
            days => {
                const WEEK: i64 = 7;
                let days = days.and_then(|d| d.parse().ok()).unwrap_or(WEEK);
                println!("{}", measure::report(days));
                ExitCode::SUCCESS
            }
        },
        #[cfg(target_os = "macos")]
        Some("dictate") => {
            std::thread::sleep(std::time::Duration::from_secs(1));
            println!("dictation: {:?}", dictation_mac::toggle());
            ExitCode::SUCCESS
        }
        Some("recap") => {
            recap::try_out();
            ExitCode::SUCCESS
        }
        Some("media") => {
            println!("playing: {}", media::playing());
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
            let t = std::time::Instant::now();
            println!("{} in sight in {:?}", jump::in_sight().len(), t.elapsed());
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
        // The Claude Code sessions the panel lists, and the app each one runs in.
        Some("sessions") => {
            let apps = switcher::apps();
            let mut board = sessions::Board::default();
            board.sync(
                &sessions::registry(),
                claude_hooks::alive,
                sessions::unix_ms(),
            );
            for session in &board.sessions {
                let origin = claude_hooks::origin_of(session.pid);
                let app = apps.iter().find(|a| origin.in_app(a.pid, &a.path));
                println!(
                    "{:<8} {:<8} {:<10} {} · {}",
                    session.pid,
                    format!("{:?}", session.state()),
                    app.map_or("-", |a| a.name.as_str()),
                    session.title(),
                    session.folder,
                );
            }
            ExitCode::SUCCESS
        }
        // The past conversations the panel lists, of every account.
        Some("history") => {
            let choices = folders::Choices::load();
            let spaces = choices.spaces(&agents::accounts(&choices.names));
            let mut configs: Vec<_> = spaces.list.iter().map(|s| s.config.clone()).collect();
            configs.sort();
            configs.dedup();
            for past in history::list(&configs) {
                let space = spaces.of(&past.id, &past.config);
                println!(
                    "{}  {:<10} {:<10} {} · {}",
                    past.id,
                    space.map_or("-", |at| spaces.list[at].name.as_str()),
                    match past.away {
                        Some(history::Away::Archived) => t!("panel_view.archived"),
                        Some(history::Away::Removed) => t!("panel_view.removed"),
                        None => "",
                    },
                    past.title,
                    agents::file_name(&past.folder),
                );
            }
            ExitCode::SUCCESS
        }
        // Listens for five seconds in a background session, as Y does in the panel, and prints
        // what Claude understood; `send` also sends it.
        Some("talk") => {
            use talk::Phase;
            let pid = std::env::args().nth(2).and_then(|p| p.parse::<i32>().ok());
            let listed = sessions::registry().into_iter();
            let job = listed.filter(|l| Some(l.pid) == pid).find_map(|l| l.job);
            let Some(job) = job else {
                eprintln!("{}", t!("switcher.session_without_window"));
                return ExitCode::FAILURE;
            };
            let talk = talk::Talk::start(job.place());
            let mut shown = Phase::Opening;
            let mut text = String::new();
            let mut since = std::time::Instant::now();
            loop {
                std::thread::sleep(std::time::Duration::from_millis(30));
                let view = talk.view();
                if view.text != text {
                    println!("  {:.1?} {}", since.elapsed(), view.text);
                    text.clone_from(&view.text);
                }
                if view.phase != shown {
                    println!("{:?} {:.1?} {}", view.phase, since.elapsed(), view.text);
                    (shown, since) = (view.phase, std::time::Instant::now());
                }
                match shown {
                    Phase::Listening if since.elapsed().as_secs() >= 5 => talk.toggle(),
                    Phase::Ready if std::env::args().any(|a| a == "send") => talk.send(),
                    Phase::Ready | Phase::Silent => {
                        drop(talk);
                        std::thread::sleep(std::time::Duration::from_millis(1600));
                        return ExitCode::SUCCESS;
                    }
                    Phase::Sent => return ExitCode::SUCCESS,
                    Phase::Failed | Phase::Trust => return ExitCode::FAILURE,
                    _ => {}
                }
            }
        }
        // Shows a session of the panel by its process id, as A does.
        Some("show-session") => {
            let pid = std::env::args().nth(2).and_then(|p| p.parse().ok());
            match pid.map(controller::show_listed) {
                Some(Ok(_)) => ExitCode::SUCCESS,
                Some(Err(error)) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
                None => ExitCode::FAILURE,
            }
        }
        Some("hooks") => {
            let result = match std::env::args().nth(2).as_deref() {
                Some("install") => {
                    claude_hooks::install().map(|n| i18n::plural("main.hooks_installed", n))
                }
                Some("uninstall") => {
                    claude_hooks::uninstall().map(|n| i18n::plural("main.hooks_removed", n))
                }
                _ => {
                    let (ready, total) = claude_hooks::status();
                    Ok(t!("main.hooks_status", ready = ready, total = total))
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
            println!("{}", t!("main.usage"));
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
