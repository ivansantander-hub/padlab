//! The clipboard's text, through macOS's own `pbcopy` and `pbpaste`.

use std::io::Write;
use std::process::{Command, Stdio};

/// Whether it was copied.
pub fn copy(text: &str) -> bool {
    let run = || {
        let mut child = Command::new("/usr/bin/pbcopy")
            .env("LC_CTYPE", "UTF-8")
            .stdin(Stdio::piped())
            .spawn()?;
        if let Some(mut input) = child.stdin.take() {
            input.write_all(text.as_bytes())?;
        }
        child.wait()
    };
    run().is_ok_and(|status| status.success())
}

/// What was copied (only the voice pastes it, and there is none on Windows); empty when it is not text.
#[cfg(unix)]
pub fn text() -> String {
    let mut command = Command::new("/usr/bin/pbpaste");
    let out = command.env("LC_CTYPE", "UTF-8").output();
    out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}
