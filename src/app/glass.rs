//! The material of the panels that float over other apps. On macOS 26 and later it is the system's
//! own Liquid Glass, on earlier ones its older translucent material, and elsewhere a solid card.
//!
//! egui draws the text and the controls on a transparent window; the material is a native view
//! placed under it, so the system decides how it blurs, how it adapts to what is behind and how it
//! follows the accessibility settings (Reduce Transparency, Increase Contrast).

#[cfg(target_os = "macos")]
use eframe::egui::Color32;
use eframe::egui::{CornerRadius, Rect, Stroke, StrokeKind, Ui};

use crate::ui::theme::{BORDER, PANEL};

/// How much the glass is darkened, from 0 to 255.
#[cfg(target_os = "macos")]
const SHADE: u8 = 84;

/// Puts the material under `rect` of the window `ui` is in. `alpha` fades it.
pub fn card(ui: &Ui, rect: Rect, radius: f32, alpha: f32) {
    #[cfg(target_os = "macos")]
    if native::ask(ui, rect, radius, alpha) {
        // The secondary texts must be read over a white page too.
        let shade = Color32::from_black_alpha(SHADE).gamma_multiply(alpha);
        ui.painter()
            .rect_filled(rect.shrink(0.5), CornerRadius::same(radius as u8), shade);
        return;
    }
    solid(ui, rect, radius, alpha);
}

/// A card over PadLab's own drawing (a picture, a shaded screen), where there is nothing behind
/// the window to show.
pub fn solid(ui: &Ui, rect: Rect, radius: f32, alpha: f32) {
    ui.painter().rect(
        rect,
        CornerRadius::same(radius as u8),
        PANEL.gamma_multiply(alpha),
        Stroke::new(1.0_f32, BORDER.gamma_multiply(alpha)),
        StrokeKind::Inside,
    );
}

#[cfg(target_os = "macos")]
pub use native::{accent, follow, forget, main_window};

#[cfg(target_os = "macos")]
mod native {
    use std::cell::RefCell;

    use eframe::egui::{self, Rect, Ui};
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2::{class, msg_send};
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, ns_string};

    /// `NSWindowBelow`: under the view egui draws on.
    const BELOW: isize = -1;
    /// `NSVisualEffectMaterialSidebar` and `NSVisualEffectMaterialHUDWindow`.
    const SIDEBAR: isize = 7;
    const HUD: isize = 13;
    /// `NSVisualEffectStateFollowsWindowActiveState` and `NSVisualEffectStateActive`.
    const FOLLOWS_WINDOW: isize = 0;
    const ACTIVE: isize = 1;
    /// `NSViewWidthSizable | NSViewHeightSizable`.
    const FILLS: usize = 2 | 16;
    /// `NSWindowToolbarStyleUnified`: the title bar and the toolbar are one.
    const UNIFIED: isize = 3;
    /// `NSTitlebarSeparatorStyleNone`.
    const NO_SEPARATOR: isize = 1;

    /// What a window asked for in this frame.
    struct Card {
        title: String,
        rect: Rect,
        radius: f32,
        alpha: f32,
    }

    thread_local! {
        static CARDS: RefCell<Vec<Card>> = const { RefCell::new(Vec::new()) };
    }

    /// Notes the material a panel needs; false when the window has no name to find it by.
    pub fn ask(ui: &Ui, rect: Rect, radius: f32, alpha: f32) -> bool {
        let Some(title) = ui.ctx().input(|i| i.viewport().title.clone()) else {
            return false;
        };
        CARDS.with_borrow_mut(|cards| {
            cards.retain(|c| c.title != title);
            cards.push(Card {
                title,
                rect,
                radius,
                alpha,
            });
        });
        true
    }

    /// Forgets what the previous frame asked for, before drawing the panels.
    pub fn forget() {
        CARDS.with_borrow_mut(Vec::clear);
    }

    /// Gives a panel's window the material it asked for (call after drawing it).
    pub fn follow(window: &AnyObject) {
        // SAFETY: documented AppKit calls with the types they take, on the main thread (eframe's
        // frame runs there).
        unsafe {
            let title: Retained<NSString> = msg_send![window, title];
            let title = title.to_string();
            CARDS.with_borrow(|cards| {
                let content: Option<Retained<AnyObject>> = msg_send![window, contentView];
                let Some(content) = content else { return };
                let Some(card) = cards.iter().find(|c| c.title == title) else {
                    return;
                };
                let Some(view) = existing(&content).or_else(|| add(&content)) else {
                    return;
                };
                let frame: NSRect = msg_send![&content, frame];
                // AppKit counts from the bottom.
                let wanted = NSRect::new(
                    NSPoint::new(
                        frame.origin.x + f64::from(card.rect.min.x),
                        frame.origin.y + frame.size.height - f64::from(card.rect.max.y),
                    ),
                    NSSize::new(f64::from(card.rect.width()), f64::from(card.rect.height())),
                );
                let now: NSRect = msg_send![&view, frame];
                if now != wanted {
                    let _: () = msg_send![&view, setFrame: wanted];
                }
                let _: () = msg_send![&view, setAlphaValue: f64::from(card.alpha)];
                let radius = f64::from(card.radius);
                if glass_class().is_some() {
                    let _: () = msg_send![&view, setCornerRadius: radius];
                } else {
                    let layer: Option<Retained<AnyObject>> = msg_send![&view, layer];
                    if let Some(layer) = layer {
                        let _: () = msg_send![&layer, setCornerRadius: radius];
                    }
                }
            });
        }
    }

    /// `NSGlassEffectView`, on macOS 26 and later.
    fn glass_class() -> Option<&'static AnyClass> {
        AnyClass::get(c"NSGlassEffectView")
    }

    fn material_class() -> &'static AnyClass {
        glass_class().unwrap_or(class!(NSVisualEffectView))
    }

    /// The material this window already has: a sibling of the view egui draws on.
    unsafe fn existing(content: &AnyObject) -> Option<Retained<AnyObject>> {
        // SAFETY: documented NSView calls on a live view, on the main thread.
        unsafe {
            let parent: Option<Retained<AnyObject>> = msg_send![content, superview];
            let views: Retained<objc2_foundation::NSArray<AnyObject>> =
                msg_send![&parent?, subviews];
            views.iter().find(|v| {
                let ours: bool = msg_send![v, isKindOfClass: material_class()];
                ours
            })
        }
    }

    /// Adds the material under the view egui draws on. winit expects that view to stay the
    /// window's content, so the material goes beside it and not around it.
    unsafe fn add(content: &AnyObject) -> Option<Retained<AnyObject>> {
        // SAFETY: documented AppKit calls on live objects, on the main thread.
        unsafe {
            let parent: Option<Retained<AnyObject>> = msg_send![content, superview];
            let parent = parent?;
            let view: Retained<AnyObject> = msg_send![material_class(), new];
            if glass_class().is_none() {
                let _: () = msg_send![&view, setMaterial: HUD];
                let _: () = msg_send![&view, setState: ACTIVE];
                let _: () = msg_send![&view, setWantsLayer: true];
                let layer: Option<Retained<AnyObject>> = msg_send![&view, layer];
                if let Some(layer) = layer {
                    let _: () = msg_send![&layer, setMasksToBounds: true];
                }
            }
            let _: () =
                msg_send![&parent, addSubview: &*view, positioned: BELOW, relativeTo: content];
            Some(view)
        }
    }

    /// Makes the main window a native one: the unified toolbar with the traffic lights in it, and
    /// the sidebar's material behind everything (the content covers its own part).
    pub fn main_window(cc: &eframe::CreationContext<'_>) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Ok(handle) = cc.window_handle() else {
            return;
        };
        let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
            return;
        };
        let view = appkit.ns_view.as_ptr().cast::<AnyObject>();
        // SAFETY: the view is eframe's live NSView, used on the main thread while the app is
        // created; the calls are documented AppKit ones with the types they take.
        unsafe {
            // PadLab's colors are the system's dark ones.
            let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
            let dark: Option<Retained<AnyObject>> = msg_send![
                class!(NSAppearance),
                appearanceNamed: ns_string!("NSAppearanceNameDarkAqua")
            ];
            if let Some(dark) = dark {
                let _: () = msg_send![&app, setAppearance: &*dark];
            }
            let Some(view) = view.as_ref() else { return };
            let window: Option<Retained<AnyObject>> = msg_send![view, window];
            let Some(window) = window else { return };
            let toolbar: Retained<AnyObject> = msg_send![class!(NSToolbar), new];
            let _: () = msg_send![&window, setToolbar: &*toolbar];
            let _: () = msg_send![&window, setToolbarStyle: UNIFIED];
            let _: () = msg_send![&window, setTitlebarSeparatorStyle: NO_SEPARATOR];
            let parent: Option<Retained<AnyObject>> = msg_send![view, superview];
            let Some(parent) = parent else { return };
            let sidebar: Retained<AnyObject> = msg_send![class!(NSVisualEffectView), new];
            let _: () = msg_send![&sidebar, setMaterial: SIDEBAR];
            let _: () = msg_send![&sidebar, setState: FOLLOWS_WINDOW];
            let frame: NSRect = msg_send![view, frame];
            let _: () = msg_send![&sidebar, setFrame: frame];
            let _: () = msg_send![&sidebar, setAutoresizingMask: FILLS];
            let _: () =
                msg_send![&parent, addSubview: &*sidebar, positioned: BELOW, relativeTo: view];
        }
    }

    /// The color the user chose for controls in System Settings.
    pub fn accent() -> Option<egui::Color32> {
        // SAFETY: documented NSColor calls on the main thread; the components are read only from a
        // color converted to sRGB.
        unsafe {
            let color: Retained<AnyObject> = msg_send![class!(NSColor), controlAccentColor];
            let space: Retained<AnyObject> = msg_send![class!(NSColorSpace), sRGBColorSpace];
            let color: Option<Retained<AnyObject>> =
                msg_send![&color, colorUsingColorSpace: &*space];
            let color = color?;
            let r: f64 = msg_send![&color, redComponent];
            let g: f64 = msg_send![&color, greenComponent];
            let b: f64 = msg_send![&color, blueComponent];
            let byte = |v: f64| (v * 255.0).round() as u8;
            Some(egui::Color32::from_rgb(byte(r), byte(g), byte(b)))
        }
    }
}
