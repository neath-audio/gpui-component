// Added by Neath.
//! The system's blur under the boxes a popup asks for
//! (`gpui::PopupFrame::materials`).
//!
//! A popup's panel is clear, with nothing of the window behind it, so the
//! blur has to be the window server's. Each box gets the view the window
//! itself uses for `WindowBackgroundAppearance::Blurred`: an
//! `NSVisualEffectView` that blurs what is behind its window, with the
//! system's tint and added saturation taken off, so the popup's own fill,
//! drawn above it, is the only tint.
//!
//! The views are siblings of the panel's content view, below it: that view's
//! own layer is the Metal layer the popup is drawn in, and a subview would
//! sit above it. They take no input: the content view covers them.

use gpui::{Bounds, Pixels, PopupMaterial};
use objc2::{
    msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool},
};
use objc2_app_kit::NSWindowOrderingMode;
use objc2_foundation::{NSPoint, NSRect, NSSize, NSUInteger};

/// The blur views of one panel and what they were last laid out for.
#[derive(Default)]
pub(super) struct Materials {
    views: Vec<Retained<AnyObject>>,
    shown: Vec<PopupMaterial>,
    frame: Bounds<Pixels>,
}

impl Materials {
    /// Puts a blur under each of `materials` (window coordinates) in the
    /// panel whose content view is `content` and whose frame, in the same
    /// coordinates, is `frame`.
    pub(super) fn show(
        &mut self,
        content: *mut AnyObject,
        frame: Bounds<Pixels>,
        materials: &[PopupMaterial],
    ) {
        if self.shown == materials && (self.frame == frame || materials.is_empty()) {
            return;
        }
        unsafe {
            while self.views.len() > materials.len() {
                if let Some(view) = self.views.pop() {
                    let _: () = msg_send![&*view, removeFromSuperview];
                }
            }
            let below: *mut AnyObject = msg_send![content, superview];
            for (index, material) in materials.iter().enumerate() {
                // The frame view's origin is its bottom left corner.
                let rect = NSRect::new(
                    NSPoint::new(
                        (material.bounds.origin.x - frame.origin.x).as_f32() as f64,
                        (frame.bottom() - material.bounds.bottom()).as_f32() as f64,
                    ),
                    NSSize::new(
                        material.bounds.size.width.as_f32() as f64,
                        material.bounds.size.height.as_f32() as f64,
                    ),
                );
                if index == self.views.len() {
                    let Some(view) = new_view(rect) else {
                        break;
                    };
                    if !below.is_null() {
                        let _: () = msg_send![
                            below,
                            addSubview: &*view,
                            positioned: NSWindowOrderingMode::Below,
                            relativeTo: content
                        ];
                    }
                    self.views.push(view);
                }
                let view = &*self.views[index];
                let _: () = msg_send![view, setFrame: rect];
                round(view, material);
            }
        }
        self.shown = materials.to_vec();
        self.frame = frame;
    }

    /// Takes every blur off the panel.
    pub(super) fn clear(&mut self) {
        for view in self.views.drain(..) {
            unsafe {
                let _: () = msg_send![&*view, removeFromSuperview];
            }
        }
        self.shown.clear();
    }
}

unsafe fn new_view(rect: NSRect) -> Option<Retained<AnyObject>> {
    unsafe {
        let class = crate::window::blurred_view_class();
        if class.is_null() {
            return None;
        }
        let view: *mut AnyObject = msg_send![class, alloc];
        let view: *mut AnyObject = msg_send![view, initWithFrame: rect];
        let view = Retained::from_raw(view)?;
        let _: () = msg_send![&*view, setWantsLayer: Bool::YES];
        Some(view)
    }
}

/// Clips `view` to its material's corners. A layer has one radius: the
/// largest of the four, kept off the corners that are square.
unsafe fn round(view: &AnyObject, material: &PopupMaterial) {
    let radii = material.corner_radii;
    let radius = radii
        .top_left
        .max(radii.top_right)
        .max(radii.bottom_left)
        .max(radii.bottom_right);
    // `CACornerMask`, in the layer's own (unflipped) coordinates: min Y is
    // the bottom edge.
    let mut corners: NSUInteger = 0;
    for (rounded, bit) in [
        (radii.bottom_left, 1),
        (radii.bottom_right, 2),
        (radii.top_left, 4),
        (radii.top_right, 8),
    ] {
        if rounded > Pixels::ZERO {
            corners |= bit;
        }
    }
    unsafe {
        let layer: *mut AnyObject = msg_send![view, layer];
        if layer.is_null() {
            return;
        }
        let _: () = msg_send![layer, setCornerRadius: radius.as_f32() as f64];
        let _: () = msg_send![layer, setMaskedCorners: corners];
        let _: () = msg_send![layer, setMasksToBounds: Bool::YES];
    }
}
