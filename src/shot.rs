//! Screenshots, for Claude or to paste anywhere: a window, the whole screen or a part of it, with
//! macOS's own `screencapture`, or the last one you took. They go to a temporary folder only you
//! can read, and are deleted a day later.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// A part of the screen, each value from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zone {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Default for Zone {
    fn default() -> Self {
        Zone {
            x: 0.3,
            y: 0.3,
            width: 0.4,
            height: 0.4,
        }
    }
}

/// The smallest part of the screen worth a picture.
const SMALLEST: f32 = 0.02;

impl Zone {
    /// The one drawn from one corner to the opposite one.
    pub fn between(from: (f32, f32), to: (f32, f32)) -> Self {
        let side = |a: f32, b: f32| {
            let size = (a - b).abs().max(SMALLEST);
            (a.min(b).min(1.0 - size), size)
        };
        let (x, width) = side(from.0, to.0);
        let (y, height) = side(from.1, to.1);
        Zone {
            x,
            y,
            width,
            height,
        }
    }

    /// Moves it, staying on the screen.
    pub fn move_by(&mut self, (x, y): (f32, f32)) {
        self.x = (self.x + x).clamp(0.0, 1.0 - self.width);
        self.y = (self.y + y).clamp(0.0, 1.0 - self.height);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    /// The window you were in.
    Window,
    Screen,
    Zone(Zone),
    /// The last one you took with the keyboard.
    Last,
}

/// A picture ready to send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shot {
    pub file: PathBuf,
    /// A small copy to show: its size and its RGBA pixels.
    pub size: [usize; 2],
    pub pixels: Arc<Vec<u8>>,
}

/// How long pictures are kept.
const KEPT: Duration = Duration::from_secs(24 * 3600);

pub fn take(source: Source) -> Result<Shot, String> {
    let file = match source {
        Source::Last => last().ok_or_else(|| t!("shot.no_last"))?,
        _ => capture(source)?,
    };
    let (size, pixels) = thumbnail(&file).ok_or_else(|| t!("shot.failed"))?;
    Ok(Shot {
        file,
        size,
        pixels: Arc::new(pixels),
    })
}

/// The window in front as a small JPEG in base64, to be looked at, and its size. It is not kept.
#[cfg(target_os = "macos")]
pub fn look() -> Result<(String, (u32, u32)), String> {
    const WIDE: u32 = 1280;
    let file = capture(Source::Window)?;
    let small = file.with_extension("jpg");
    let failed = || t!("shot.failed").to_string();
    let made = image::open(&file)
        .map_err(|_| failed())
        .and_then(|picture| {
            let picture = picture.thumbnail(WIDE, WIDE).to_rgb8();
            picture.save(&small).map_err(|_| failed())?;
            let out = std::process::Command::new("/usr/bin/base64")
                .arg("-i")
                .arg(&small)
                .output()
                .map_err(|_| failed())?;
            let text = String::from_utf8(out.stdout).map_err(|_| failed())?;
            Ok((text.replace('\n', ""), picture.dimensions()))
        });
    let _ = std::fs::remove_file(&file);
    let _ = std::fs::remove_file(&small);
    made
}

/// The picture that was copied, if it is one.
pub fn copied() -> Option<Shot> {
    let file = crate::clipboard::image()?;
    let (size, pixels) = thumbnail(&file)?;
    Some(Shot {
        file,
        size,
        pixels: Arc::new(pixels),
    })
}

/// Where a picture with this name is kept.
pub fn place(name: &str) -> PathBuf {
    std::env::temp_dir().join("padlab-shots").join(name)
}

/// The folder, ready to write in, without the old ones.
pub fn folder() -> std::io::Result<PathBuf> {
    let folder = place("");
    std::fs::create_dir_all(&folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700))?;
    }
    for entry in std::fs::read_dir(&folder)?.flatten() {
        let age = entry.metadata().and_then(|m| m.modified());
        let age = age.ok().and_then(|at| at.elapsed().ok());
        if age.is_some_and(|a| a > KEPT) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    Ok(folder)
}

/// Where the next picture goes.
pub fn new_file() -> std::io::Result<PathBuf> {
    Ok(folder()?.join(format!("{}.png", crate::sessions::unix_ms())))
}

/// The width of the small copy, enough for a Retina screen.
const SMALL: usize = 320;

/// A small copy of a PNG, each pixel the average of the ones it covers.
fn thumbnail(file: &Path) -> Option<([usize; 2], Vec<u8>)> {
    let reader = std::io::BufReader::new(std::fs::File::open(file).ok()?);
    let mut decoder = png::Decoder::new(reader);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut data = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut data).ok()?;
    let (width, height) = (info.width as usize, info.height as usize);
    let step = width.div_ceil(SMALL).max(1);
    let size = [width / step, height / step];
    if size.contains(&0) {
        return None;
    }
    let channels = info.color_type.samples();
    let mut out = Vec::with_capacity(size[0] * size[1] * 4);
    for y in 0..size[1] {
        for x in 0..size[0] {
            let mut sum = [0_usize; 4];
            for dy in 0..step {
                let row = (y * step + dy) * info.line_size;
                for dx in 0..step {
                    let at = row + (x * step + dx) * channels;
                    for (c, s) in sum.iter_mut().enumerate() {
                        *s += usize::from(match (channels, c) {
                            (1 | 3, 3) => 255,
                            (2, 3) => data[at + 1],
                            (1 | 2, _) => data[at],
                            _ => data[at + c],
                        });
                    }
                }
            }
            out.extend(sum.map(|s| u8::try_from(s / (step * step)).unwrap_or(255)));
        }
    }
    Some((size, out))
}

#[cfg(not(target_os = "macos"))]
fn capture(_: Source) -> Result<PathBuf, String> {
    Err(t!("shot.failed").into())
}

#[cfg(not(target_os = "macos"))]
fn last() -> Option<PathBuf> {
    None
}

/// The size of the main screen, in points.
#[cfg(not(target_os = "macos"))]
pub fn screen() -> (f64, f64) {
    (1512.0, 982.0)
}

#[cfg(target_os = "macos")]
pub use mac::screen;
#[cfg(target_os = "macos")]
use mac::{capture, last};

#[cfg(target_os = "macos")]
mod mac {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use objc2_foundation::NSRect;

    use super::Source;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
        fn CGRequestScreenCaptureAccess() -> bool;
        fn CGMainDisplayID() -> u32;
        fn CGDisplayBounds(display: u32) -> NSRect;
    }

    pub fn screen() -> (f64, f64) {
        // SAFETY: plain queries.
        let size = unsafe { CGDisplayBounds(CGMainDisplayID()) }.size;
        (size.width, size.height)
    }

    pub fn capture(source: Source) -> Result<PathBuf, String> {
        // SAFETY: plain calls; the second one shows macOS's own question.
        if !unsafe { CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess() } {
            return Err(t!("shot.no_permission").into());
        }
        let file = super::new_file().map_err(|e| e.to_string())?;
        let mut command = Command::new("/usr/sbin/screencapture");
        command.args(["-x", "-o", "-t", "png"]);
        match source {
            Source::Window => {
                let window = crate::switcher::front_window();
                let window = window.ok_or_else(|| t!("shot.no_window"))?;
                command.arg(format!("-l{window}"));
            }
            Source::Zone(zone) => {
                let (width, height) = screen();
                let [x, w] = [zone.x, zone.width].map(|v| (f64::from(v) * width).round());
                let [y, h] = [zone.y, zone.height].map(|v| (f64::from(v) * height).round());
                command.arg(format!("-R{x},{y},{w},{h}"));
            }
            Source::Screen | Source::Last => {
                command.arg("-m");
            }
        }
        let _ = command.arg(&file).status();
        if file.metadata().is_ok_and(|m| m.len() > 0) {
            Ok(file)
        } else {
            Err(t!("shot.failed").into())
        }
    }

    /// The newest screenshot where macOS saves them, which it marks as such.
    pub fn last() -> Option<PathBuf> {
        let chosen = Command::new("/usr/bin/defaults")
            .args(["read", "com.apple.screencapture", "location"])
            .output()
            .ok()?;
        let chosen = String::from_utf8_lossy(&chosen.stdout).trim().to_string();
        let home = crate::folders::home();
        let folder = match chosen.strip_prefix("~/") {
            _ if chosen.is_empty() => home.join("Desktop"),
            Some(inside) => home.join(inside),
            None => PathBuf::from(chosen),
        };
        let mut files: Vec<_> = std::fs::read_dir(folder)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|f| f.extension().is_some_and(|e| e == "png"))
            .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f)))
            .collect();
        files.sort();
        files.into_iter().rev().map(|(_, f)| f).find(|f| taken(f))
    }

    fn taken(file: &Path) -> bool {
        use std::os::unix::ffi::OsStrExt;
        let Ok(path) = std::ffi::CString::new(file.as_os_str().as_bytes()) else {
            return false;
        };
        let name = c"com.apple.metadata:kMDItemIsScreenCapture";
        // SAFETY: both strings end in zero; without a buffer it only says the size.
        let size =
            unsafe { libc::getxattr(path.as_ptr(), name.as_ptr(), std::ptr::null_mut(), 0, 0, 0) };
        size > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zone_goes_from_corner_to_corner_and_stays_on_the_screen() {
        let close = |a: f32, b: f32| (a - b).abs() < 1e-5;
        // Drawn from any corner.
        let mut zone = Zone::between((0.6, 0.2), (0.1, 0.5));
        assert!(close(zone.x, 0.1) && close(zone.width, 0.5));
        assert!(close(zone.y, 0.2) && close(zone.height, 0.3));
        zone.move_by((9.0, -9.0));
        assert!(close(zone.x, 0.5) && close(zone.y, 0.0));
        let tiny = Zone::between((1.0, 1.0), (1.0, 1.0));
        assert!(close(tiny.width, SMALLEST) && close(tiny.x + tiny.width, 1.0));
    }
    #[test]
    fn makes_a_small_copy() {
        let file = std::env::temp_dir().join(format!("padlab-small-{}.png", std::process::id()));
        let (width, height) = (640_u32, 4_u32);
        let write = || -> Option<()> {
            let out = std::fs::File::create(&file).ok()?;
            let mut encoder = png::Encoder::new(out, width, height);
            encoder.set_color(png::ColorType::Rgb);
            // Columns of 0 and 200, which average 100.
            let pixels: Vec<u8> = (0..width * height)
                .flat_map(|i| [if i % 2 == 0 { 0 } else { 200 }; 3])
                .collect();
            let mut writer = encoder.write_header().ok()?;
            writer.write_image_data(&pixels).ok()
        };
        assert!(write().is_some());
        let small = thumbnail(&file);
        let _ = std::fs::remove_file(&file);
        let (size, pixels) = small.unwrap_or_default();
        assert_eq!(size, [320, 2]);
        assert_eq!(pixels[..4], [100, 100, 100, 255]);
    }

    /// Run by hand, with Screen Recording allowed: `cargo test takes_pictures -- --ignored`.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "takes pictures of the real screen"]
    fn takes_pictures() {
        for source in [
            Source::Window,
            Source::Screen,
            Source::Zone(Zone::default()),
        ] {
            let shot = take(source).unwrap_or_else(|e| panic!("{source:?}: {e}"));
            println!("{source:?}: {:?}", shot.size);
            assert_eq!(shot.pixels.len(), shot.size[0] * shot.size[1] * 4);
            let _ = std::fs::remove_file(shot.file);
        }
    }
}
