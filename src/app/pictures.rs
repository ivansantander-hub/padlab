//! The pictures of a conversation, read apart so the panel never waits for them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};

#[derive(Clone)]
pub enum Picture {
    Loading,
    Failed,
    Ready(TextureHandle),
}

/// The longest side of a small one, and of one to look at closely.
const SMALL: u32 = 480;
const LARGE: u32 = 4096;

type Kept = Mutex<HashMap<(PathBuf, bool), Picture>>;

fn kept() -> &'static Kept {
    static KEPT: OnceLock<Kept> = OnceLock::new();
    KEPT.get_or_init(Kept::default)
}

/// The picture in this file, small or large. It starts reading it the first time.
pub fn get(ctx: &Context, file: &Path, large: bool) -> Picture {
    let key = (file.to_path_buf(), large);
    let Ok(mut all) = kept().lock() else {
        return Picture::Failed;
    };
    if let Some(picture) = all.get(&key) {
        return picture.clone();
    }
    if large {
        // One at a time: they take a lot of memory.
        all.retain(|(_, large), _| !large);
    }
    all.insert(key.clone(), Picture::Loading);
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let picture = match read(&key.0, if large { LARGE } else { SMALL }) {
            Some(image) => {
                let name = key.0.to_string_lossy();
                Picture::Ready(ctx.load_texture(name, image, TextureOptions::LINEAR))
            }
            None => Picture::Failed,
        };
        // Unless it was let go meanwhile.
        if let Ok(mut all) = kept().lock()
            && let Some(place) = all.get_mut(&key)
        {
            *place = picture;
        }
        crate::pace::loaded();
    });
    Picture::Loading
}

fn read(file: &Path, side: u32) -> Option<ColorImage> {
    let reader = image::ImageReader::open(file).ok()?;
    let mut picture = reader.with_guessed_format().ok()?.decode().ok()?;
    if picture.width().max(picture.height()) > side {
        picture = picture.thumbnail(side, side);
    }
    let picture = picture.into_rgba8();
    let size = [picture.width() as usize, picture.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, &picture))
}

/// Lets go of all of them, once the panel is closed.
pub fn forget() {
    if let Ok(mut all) = kept().lock() {
        all.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_pictures_no_larger_than_asked() {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/screenshots/rumble.png");
        let size = read(Path::new(file), 100).map_or([0, 0], |i| i.resolution());
        assert_eq!(size[0].max(size[1]), 100);
        assert!(read(Path::new(file!()), 100).is_none());
    }
}
