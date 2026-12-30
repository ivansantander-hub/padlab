//! Closing PadLab without leaving the pad in the middle of a vibration: whoever asks for it (the
//! menu, the system, `kill`), the window's loop closes it once the pad is still.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use eframe::egui;

static ASKED: AtomicBool = AtomicBool::new(false);
static WINDOW: OnceLock<egui::Context> = OnceLock::new();

/// If the window's loop does not answer, it closes anyway.
const PATIENCE: Duration = Duration::from_secs(4);
#[cfg(unix)]
const LOOK: Duration = Duration::from_millis(100);

pub fn asked() -> bool {
    ASKED.load(Ordering::Relaxed)
}

/// Closes as soon as the pad is still.
pub fn now() {
    ASKED.store(true, Ordering::Relaxed);
    if let Some(window) = WINDOW.get() {
        window.request_repaint();
    }
    std::thread::spawn(|| {
        std::thread::sleep(PATIENCE);
        std::process::exit(0);
    });
}

/// Hears the system asking to close.
pub fn listen(window: &egui::Context) {
    let first = WINDOW.set(window.clone()).is_ok();
    if cfg!(unix) && first {
        hear();
    }
}

#[cfg(not(unix))]
fn hear() {}

#[cfg(unix)]
fn hear() {
    extern "C" fn hear(_: libc::c_int) {
        ASKED.store(true, Ordering::Relaxed);
    }
    let hear: extern "C" fn(libc::c_int) = hear;
    // SAFETY: the handler only writes an atomic, which is allowed in one.
    unsafe { libc::signal(libc::SIGTERM, hear as libc::sighandler_t) };
    std::thread::spawn(|| {
        while !asked() {
            std::thread::sleep(LOOK);
        }
        now();
    });
}
