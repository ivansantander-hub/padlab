//! The clipboard: its text, through macOS's own `pbcopy` and `pbpaste`, and its pictures.

use std::io::Write;
use std::path::{Path, PathBuf};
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

/// What was copied, ready to be written: its text or, for a picture, the path of a file with it.
#[cfg(unix)]
pub fn content() -> Option<String> {
    let text = text().trim().to_string();
    if !text.is_empty() {
        return Some(text);
    }
    image().map(|file| file.to_string_lossy().into_owned())
}

/// Copies a PNG, to paste it in any app. Whether it was copied.
#[cfg(target_os = "macos")]
pub fn copy_image(file: &Path) -> bool {
    std::fs::read(file).is_ok_and(|png| mac::write(&png))
}

/// The copied picture, saved as a PNG next to the screenshots.
#[cfg(target_os = "macos")]
pub fn image() -> Option<PathBuf> {
    let png = mac::read()?;
    let file = crate::shot::new_file().ok()?;
    std::fs::write(&file, png).ok()?;
    Some(file)
}

#[cfg(not(target_os = "macos"))]
pub fn copy_image(_: &Path) -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
pub fn image() -> Option<PathBuf> {
    None
}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::rc::{Retained, autoreleasepool};
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::{NSData, NSDictionary, NSString};

    const PNG: &str = "public.png";
    const TIFF: &str = "public.tiff";
    /// `NSBitmapImageFileTypePNG`.
    const PNG_FILE: usize = 4;

    pub fn write(png: &[u8]) -> bool {
        // SAFETY: documented AppKit calls with the argument types they take.
        autoreleasepool(|_| unsafe {
            let board: Retained<AnyObject> = msg_send![class!(NSPasteboard), generalPasteboard];
            let _: isize = msg_send![&board, clearContents];
            let data = NSData::with_bytes(png);
            msg_send![&board, setData: &*data, forType: &*NSString::from_str(PNG)]
        })
    }

    /// As a PNG: many apps copy pictures as TIFF only.
    pub fn read() -> Option<Vec<u8>> {
        // SAFETY: documented AppKit calls with the argument types they take; what may be nil is
        // an `Option`.
        autoreleasepool(|_| unsafe {
            let board: Retained<AnyObject> = msg_send![class!(NSPasteboard), generalPasteboard];
            let of = |kind: &str| -> Option<Retained<NSData>> {
                msg_send![&board, dataForType: &*NSString::from_str(kind)]
            };
            if let Some(png) = of(PNG) {
                return Some(png.to_vec());
            }
            let tiff = of(TIFF)?;
            let bitmap: Option<Retained<AnyObject>> =
                msg_send![class!(NSBitmapImageRep), imageRepWithData: &*tiff];
            let options = NSDictionary::<NSString, AnyObject>::new();
            let png: Option<Retained<NSData>> = msg_send![
                &bitmap?,
                representationUsingType: PNG_FILE,
                properties: &*options
            ];
            Some(png?.to_vec())
        })
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// It uses the real clipboard, and puts its text back.
    #[test]
    #[ignore = "replaces what you copied"]
    fn a_copied_picture_can_be_pasted() {
        let before = text();
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, 2, 1);
        encoder.set_color(png::ColorType::Rgb);
        let mut writer = encoder.write_header().expect("header");
        writer.write_image_data(&[1, 2, 3, 4, 5, 6]).expect("data");
        writer.finish().expect("end");
        let file = crate::shot::new_file().expect("folder");
        std::fs::write(&file, &png).expect("written");
        assert!(copy_image(&file));
        assert_eq!(text(), "", "it is a picture, not a text");
        let copied = content().expect("a file with it");
        assert_eq!(std::fs::read(copied).expect("read"), png);
        // Other apps copy only TIFF.
        let tiff = file.with_extension("tiff");
        let run = |program: &str, args: &[&str]| {
            assert!(
                Command::new(program)
                    .args(args)
                    .status()
                    .is_ok_and(|s| s.success())
            );
        };
        let (from, to) = (file.to_string_lossy(), tiff.to_string_lossy());
        run(
            "/usr/bin/sips",
            &["-s", "format", "tiff", &from, "--out", &to],
        );
        let script = format!("set the clipboard to (read POSIX file \"{to}\" as TIFF picture)");
        run("/usr/bin/osascript", &["-e", &script]);
        let shot = crate::shot::copied().expect("read from TIFF");
        assert_eq!(shot.size, [2, 1]);
        assert!(copy("some text"));
        assert_eq!(content().as_deref(), Some("some text"));
        copy(&before);
    }
}
