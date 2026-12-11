// Added by Neath.
//! A system material under part of a popup shown beyond the window.
//!
//! A popup beyond the window is a clear surface of its own with nothing of
//! the window behind it, so a blur drawn in the window's scene cannot serve
//! it: what is behind it belongs to the system. [`Window::paint_popup_material`]
//! asks the platform to put its own blurred material under a rounded box of
//! the popup instead, and whatever is painted over the box after that tints
//! it.
//!
//! The request travels as a quad that draws nothing (no fill, no border) and
//! carries a mark, so it is copied, moved and replayed with the rest of what
//! the popup painted: a popup drawn again from a kept view keeps its
//! material, and one whose content moves takes the material along.
//! Presenting the popup reads the marks back ([`materials`]) and hands them
//! to the platform with the popup's frame ([`PopupFrame::materials`]).
//!
//! [`PopupFrame::materials`]: super::PopupFrame::materials

use std::ops::Range;

use crate::{
    Background, BorderStyle, Bounds, Corners, Edges, Hsla, PaintOperation, Pixels, Primitive, Quad,
    Scene, Window, point, px, size,
};

/// A rounded box of a popup the platform puts its blurred material under, in
/// window coordinates.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PopupMaterial {
    /// The box.
    pub bounds: Bounds<Pixels>,
    /// Its corners.
    pub corner_radii: Corners<Pixels>,
}

/// The border colour of a material's quad: clear, so nothing is drawn, with
/// a hue, saturation and lightness no other clear colour is given.
const MARK: Hsla = Hsla {
    h: 0.618_034,
    s: 0.381_966,
    l: 0.236_068,
    a: 0.,
};

fn is_mark(quad: &Quad) -> bool {
    quad.border_color == MARK && quad.border_widths == Edges::default()
}

impl Window {
    /// While painting a layer shown beyond the window (see
    /// [`Deferred::beyond_window`](crate::Deferred::beyond_window)): asks the
    /// platform for its blurred material under `bounds`, a box of the popup
    /// with `corner_radii`. What is painted over the box afterwards tints the
    /// material, so call this before painting the popup's own fill.
    ///
    /// Returns whether a material will be there. It is not anywhere else (a
    /// layer drawn in the window) or on a platform that puts no material
    /// under its popups: the caller then paints a fill that needs none.
    pub fn paint_popup_material(
        &mut self,
        bounds: Bounds<Pixels>,
        corner_radii: Corners<Pixels>,
    ) -> bool {
        self.invalidator.debug_assert_paint();
        if super::bands::current(self) == 0 {
            return false;
        }
        if !self
            .platform_window
            .popup_host()
            .is_some_and(|host| host.shows_popup_materials())
        {
            return false;
        }
        let quad = Quad {
            order: 0,
            border_style: BorderStyle::Solid,
            bounds: self.snap_bounds(bounds),
            content_mask: self.snapped_content_mask(),
            background: Background::default(),
            border_color: MARK,
            corner_radii: corner_radii.scale(self.scale_factor()),
            border_widths: Edges::default(),
        };
        self.next_frame.scene.insert_primitive(quad);
        true
    }
}

/// The materials asked for in the operations `ranges` of `scene`, which one
/// popup painted, in window coordinates.
pub(crate) fn materials(scene: &Scene, ranges: &[Range<usize>], scale: f32) -> Vec<PopupMaterial> {
    let mut materials = Vec::new();
    for range in ranges {
        for operation in &scene.paint_operations[range.clone()] {
            let PaintOperation::Primitive(Primitive::Quad(quad)) = operation else {
                continue;
            };
            if !is_mark(quad) {
                continue;
            }
            let visible = quad.bounds.intersect(&quad.content_mask.bounds);
            if visible.is_empty() {
                continue;
            }
            // A box cut by its mask keeps its corners only where it is whole.
            let whole = visible == quad.bounds;
            let radii = if whole {
                quad.corner_radii
            } else {
                Corners::default()
            };
            materials.push(PopupMaterial {
                bounds: Bounds {
                    origin: point(
                        px(visible.origin.x.0 / scale),
                        px(visible.origin.y.0 / scale),
                    ),
                    size: size(
                        px(visible.size.width.0 / scale),
                        px(visible.size.height.0 / scale),
                    ),
                },
                corner_radii: radii.map(|radius| px(radius.0 / scale)),
            });
        }
    }
    materials
}

#[cfg(any(test, feature = "test-support", feature = "bench-support"))]
impl Window {
    /// Presents the frame drawn last, as the platform's next frame would
    /// (tests have no frame loop, and a popup reaches its host only then),
    /// and returns the materials the test platform's host was handed with
    /// the popups it shows.
    #[doc(hidden)]
    pub fn simulated_popup_materials(&mut self) -> Vec<PopupMaterial> {
        crate::fast::composition::present(self);
        let Some(test_window) = self.platform_window.as_test() else {
            return Vec::new();
        };
        let state = test_window.0.lock();
        let mut shown: Vec<_> = state.fast_popup_host.shown.iter().collect();
        shown.sort_by_key(|(id, _)| **id);
        shown
            .into_iter()
            .flat_map(|(_, (frame, _))| frame.materials().iter().copied())
            .collect()
    }
}
