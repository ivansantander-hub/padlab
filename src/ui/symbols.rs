//! SF Symbols, the icons of macOS, drawn by the system and tinted here. Elsewhere there are none
//! and the text stands alone.

use eframe::egui::{Color32, Painter, Pos2};

/// Draws the symbol centered at `center`, `size` points high; false when the system has none.
#[cfg(not(target_os = "macos"))]
pub fn symbol(_: &Painter, _: &str, _: Pos2, _: f32, _: Color32) -> bool {
    false
}

/// Draws the symbol centered at `center`, `size` points high; false when the system has none.
#[cfg(target_os = "macos")]
pub fn symbol(painter: &Painter, name: &str, center: Pos2, size: f32, color: Color32) -> bool {
    use eframe::egui::{self, Rect, TextureHandle, Vec2};
    /// Pixels per point: sharp on every display.
    const SCALE: f32 = 3.0;
    let ctx = painter.ctx();
    let id = egui::Id::unique(("sf-symbol", name, size.to_bits()));
    let known = ctx.data_mut(|d| d.get_temp::<Option<TextureHandle>>(id));
    let texture = known.unwrap_or_else(|| {
        let texture = render(name, size, SCALE)
            .map(|image| ctx.load_texture(name, image, egui::TextureOptions::LINEAR));
        ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
        texture
    });
    let Some(texture) = texture else {
        return false;
    };
    let rect = Rect::from_center_size(center, texture.resolution_vec2() / SCALE);
    let whole = Rect::from_min_max(Pos2::ZERO, Pos2::ZERO + Vec2::splat(1.0));
    painter.image(texture.id(), rect, whole, color);
    true
}

/// The symbol in white, with its shape in the alpha channel.
#[cfg(target_os = "macos")]
fn render(name: &str, size: f32, scale: f32) -> Option<eframe::egui::ColorImage> {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, ns_string};
    /// `NSFontWeightMedium`.
    const MEDIUM: f64 = 0.23;
    /// `NSCompositingOperationSourceOver`.
    const SOURCE_OVER: usize = 2;
    // SAFETY: documented AppKit calls with the types they take, on the main thread; the bitmap is
    // created with four 8-bit channels per pixel and no padding, and read within its size.
    unsafe {
        let image: Option<Retained<AnyObject>> = msg_send![
            class!(NSImage),
            imageWithSystemSymbolName: &*NSString::from_str(name),
            accessibilityDescription: std::ptr::null::<NSString>()
        ];
        let config: Retained<AnyObject> = msg_send![
            class!(NSImageSymbolConfiguration),
            configurationWithPointSize: f64::from(size * scale),
            weight: MEDIUM
        ];
        let image: Option<Retained<AnyObject>> =
            msg_send![&image?, imageWithSymbolConfiguration: &*config];
        let image = image?;
        let points: NSSize = msg_send![&image, size];
        let (w, h) = (points.width.ceil() as usize, points.height.ceil() as usize);
        if w == 0 || h == 0 {
            return None;
        }
        let bitmap: *mut AnyObject = msg_send![class!(NSBitmapImageRep), alloc];
        let bitmap: *mut AnyObject = msg_send![
            bitmap,
            initWithBitmapDataPlanes: std::ptr::null_mut::<*mut u8>(),
            pixelsWide: w as isize,
            pixelsHigh: h as isize,
            bitsPerSample: 8_isize,
            samplesPerPixel: 4_isize,
            hasAlpha: true,
            isPlanar: false,
            colorSpaceName: ns_string!("NSDeviceRGBColorSpace"),
            bytesPerRow: (w * 4) as isize,
            bitsPerPixel: 32_isize
        ];
        let bitmap = Retained::from_raw(bitmap)?;
        let context: Option<Retained<AnyObject>> =
            msg_send![class!(NSGraphicsContext), graphicsContextWithBitmapImageRep: &*bitmap];
        let context = context?;
        let _: () = msg_send![class!(NSGraphicsContext), saveGraphicsState];
        let _: () = msg_send![class!(NSGraphicsContext), setCurrentContext: &*context];
        let zero = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0));
        let whole = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w as f64, h as f64));
        let _: () = msg_send![
            &image,
            drawInRect: whole,
            fromRect: zero,
            operation: SOURCE_OVER,
            fraction: 1.0_f64
        ];
        let _: () = msg_send![class!(NSGraphicsContext), restoreGraphicsState];
        let data: *const u8 = msg_send![&bitmap, bitmapData];
        if data.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(data, w * h * 4);
        let pixels = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| Color32::from_white_alpha(p[3]))
            .collect();
        Some(eframe::egui::ColorImage::new([w, h], pixels))
    }
}
