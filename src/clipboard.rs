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

/// What was copied, ready to be written: its text or, for files and pictures, their paths.
#[cfg(unix)]
pub fn content() -> Option<String> {
    let files = files();
    if !files.is_empty() {
        return Some(paths(&files));
    }
    let text = text().trim().to_string();
    if !text.is_empty() {
        return Some(text);
    }
    image().map(|file| file.to_string_lossy().into_owned())
}

/// What a terminal cannot paste by itself, as the paths a program in it can read: Claude Code
/// attaches the pictures it gets that way. `None` for a text.
#[cfg(target_os = "macos")]
pub fn for_terminal() -> Option<String> {
    let files = files();
    if files.is_empty() && !text().is_empty() {
        return None;
    }
    content()
}

/// The files copied in Finder.
pub fn files() -> Vec<String> {
    #[cfg(target_os = "macos")]
    return mac::files();
    #[cfg(not(target_os = "macos"))]
    Vec::new()
}

/// Paths in a line, the way a terminal writes the files dropped on it.
#[cfg(unix)]
fn paths(files: &[String]) -> String {
    let escaped = |path: &String| {
        let mut out = String::new();
        for c in path.chars() {
            if c.is_ascii() && !c.is_ascii_alphanumeric() && !"/._-+,:@%=".contains(c) {
                out.push('\\');
            }
            out.push(c);
        }
        out
    };
    files.iter().map(escaped).collect::<Vec<_>>().join(" ")
}

/// Copies a picture, to paste it in any app. Whether it was copied.
#[cfg(target_os = "macos")]
pub fn copy_image(file: &Path) -> bool {
    let Ok(data) = std::fs::read(file) else {
        return false;
    };
    if data.starts_with(b"\x89PNG") {
        return mac::write(&data);
    }
    let mut png = std::io::Cursor::new(Vec::new());
    image::load_from_memory(&data)
        .is_ok_and(|p| p.write_to(&mut png, image::ImageFormat::Png).is_ok())
        && mac::write(png.get_ref())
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
pub struct Kept(Vec<mac::Item>);

/// Copies a text for a moment, for PadLab to paste it. Returns what there was.
#[cfg(target_os = "macos")]
pub fn lend(text: &str) -> Option<Kept> {
    let kept = Kept(mac::all());
    // Clipboard managers do not remember what carries this mark.
    let own = vec![
        (mac::TEXT.to_string(), text.as_bytes().to_vec()),
        (mac::TRANSIENT.to_string(), Vec::new()),
    ];
    mac::set(&[own]).then_some(kept)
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

    /// One thing copied, in each of the kinds its app offers.
    pub type Item = Vec<(String, Vec<u8>)>;

    pub fn all() -> Vec<Item> {
        // SAFETY: documented AppKit calls with the argument types they take; what may be nil is
        // an `Option`.
        autoreleasepool(|_| unsafe {
            let board: Retained<AnyObject> = msg_send![class!(NSPasteboard), generalPasteboard];
            let items: Option<Retained<NSArray<AnyObject>>> = msg_send![&board, pasteboardItems];
            let kinds = |item: Retained<AnyObject>| {
                let kinds: Retained<NSArray<NSString>> = msg_send![&item, types];
                let of = |kind: Retained<NSString>| {
                    let data: Option<Retained<NSData>> = msg_send![&item, dataForType: &*kind];
                    Some((kind.to_string(), data?.to_vec()))
                };
                kinds.iter().filter_map(of).collect()
            };
            items.iter().flat_map(|i| i.iter()).map(kinds).collect()
        })
    }

    pub fn set(items: &[Item]) -> bool {
        // SAFETY: documented AppKit calls with the argument types they take.
        autoreleasepool(|_| unsafe {
            let board: Retained<AnyObject> = msg_send![class!(NSPasteboard), generalPasteboard];
            let _: isize = msg_send![&board, clearContents];
            if items.is_empty() {
                return true;
            }
            let of = |kinds: &Item| {
                let item: Retained<AnyObject> = msg_send![class!(NSPasteboardItem), new];
                for (kind, data) in kinds {
                    let data = NSData::with_bytes(data);
                    let _: bool =
                        msg_send![&item, setData: &*data, forType: &*NSString::from_str(kind)];
                }
                item
            };
            let items: Vec<Retained<AnyObject>> = items.iter().map(of).collect();
            msg_send![&board, writeObjects: &*NSArray::from_retained_slice(&items)]
        })
    }

    /// The paths of the files copied in Finder.
    pub fn files() -> Vec<String> {
        // SAFETY: documented AppKit and Foundation calls with the argument types they take; what
        // may be nil is an `Option`.
        autoreleasepool(|_| unsafe {
            let board: Retained<AnyObject> = msg_send![class!(NSPasteboard), generalPasteboard];
            let items: Option<Retained<NSArray<AnyObject>>> = msg_send![&board, pasteboardItems];
            let path = |item: Retained<AnyObject>| {
                let kind = NSString::from_str("public.file-url");
                let url: Option<Retained<NSString>> = msg_send![&item, stringForType: &*kind];
                let url: Option<Retained<AnyObject>> =
                    msg_send![class!(NSURL), URLWithString: &*url?];
                // Finder's own (`/.file/id=…`) become the usual ones.
                let url: Option<Retained<AnyObject>> = msg_send![&url?, filePathURL];
                let path: Option<Retained<NSString>> = msg_send![&url?, path];
                Some(path?.to_string())
            };
            items
                .iter()
                .flat_map(|i| i.iter())
                .filter_map(path)
                .collect()
        })
    }

    pub fn write(png: &[u8]) -> bool {
        set(&[vec![(PNG.into(), png.to_vec())]])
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

    #[test]
    fn paths_are_written_as_a_terminal_does() {
        let files = ["/me/Año 1/it's (new).png", "/b.txt"].map(String::from);
        assert_eq!(paths(&files), r"/me/Año\ 1/it\'s\ \(new\).png /b.txt");
    }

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
        assert_eq!(for_terminal(), None, "it pastes a text by itself");
        // Files, all of them, also after lending the clipboard.
        let url = |path: &str| {
            let url = format!("file://{path}").into_bytes();
            vec![("public.file-url".to_string(), url)]
        };
        assert!(mac::set(&[url("/etc/hosts"), url("/tmp/a%20b.png")]));
        let kept = lend("dictated").expect("lent");
        assert_eq!(files(), Vec::<String>::new());
        give_back(&kept, "dictated");
        assert_eq!(files(), ["/etc/hosts", "/tmp/a b.png"]);
        assert_eq!(for_terminal().as_deref(), Some(r"/etc/hosts /tmp/a\ b.png"));
        copy(&before);
    }
}
