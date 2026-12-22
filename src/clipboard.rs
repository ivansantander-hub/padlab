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

/// What was copied; empty when it is not text.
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

/// Everything in the clipboard, whatever its kind, to put it back later.
#[cfg(target_os = "macos")]
pub struct Kept(Vec<(String, Vec<u8>)>);

/// Copies a text for a moment, for PadLab to paste it. Returns what there was.
#[cfg(target_os = "macos")]
pub fn lend(text: &str) -> Option<Kept> {
    let kept = Kept(mac::all());
    // Clipboard managers do not remember what carries this mark.
    let own = [
        (mac::TEXT.to_string(), text.as_bytes().to_vec()),
        (mac::TRANSIENT.to_string(), Vec::new()),
    ];
    mac::set(&own).then_some(kept)
}

/// Puts back what there was, unless something else was copied since.
#[cfg(target_os = "macos")]
pub fn give_back(kept: &Kept, lent: &str) {
    if text() == lent {
        mac::set(&kept.0);
    }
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
    use objc2_foundation::{NSArray, NSData, NSDictionary, NSString};

    const PNG: &str = "public.png";
    const TIFF: &str = "public.tiff";
    /// `NSBitmapImageFileTypePNG`.
    const PNG_FILE: usize = 4;

    pub const TEXT: &str = "public.utf8-plain-text";
    pub const TRANSIENT: &str = "org.nspasteboard.TransientType";

    pub fn all() -> Vec<(String, Vec<u8>)> {
        // SAFETY: documented AppKit calls with the argument types they take; what may be nil is
        // an `Option`.
        autoreleasepool(|_| unsafe {
            let board: Retained<AnyObject> = msg_send![class!(NSPasteboard), generalPasteboard];
            let kinds: Option<Retained<NSArray<NSString>>> = msg_send![&board, types];
            let kinds = kinds.iter().flat_map(|k| k.iter());
            let of = |kind: Retained<NSString>| {
                let data: Option<Retained<NSData>> = msg_send![&board, dataForType: &*kind];
                Some((kind.to_string(), data?.to_vec()))
            };
            kinds.filter_map(of).collect()
        })
    }

    pub fn set(items: &[(String, Vec<u8>)]) -> bool {
        // SAFETY: documented AppKit calls with the argument types they take.
        autoreleasepool(|_| unsafe {
            let board: Retained<AnyObject> = msg_send![class!(NSPasteboard), generalPasteboard];
            let _: isize = msg_send![&board, clearContents];
            items.iter().all(|(kind, data)| {
                let data = NSData::with_bytes(data);
                msg_send![&board, setData: &*data, forType: &*NSString::from_str(kind)]
            })
        })
    }

    pub fn write(png: &[u8]) -> bool {
        set(&[(PNG.into(), png.to_vec())])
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
        // Lent for a moment, the picture comes back; and not over something newer.
        assert!(copy_image(&file));
        let kept = lend("dictated").expect("lent");
        assert_eq!(text(), "dictated");
        give_back(&kept, "dictated");
        assert_eq!((text().as_str(), image().is_some()), ("", true));
        let kept = lend("dictated").expect("lent");
        assert!(copy("some text"));
        give_back(&kept, "dictated");
        assert_eq!(content().as_deref(), Some("some text"));
        copy(&before);
    }
}
