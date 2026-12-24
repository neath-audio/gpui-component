pub use crate::component_traits::{Collapsible, Disableable, Selectable};
pub use crate::sizing::{Sizable, Size, StyleSized};
use gpui::{
    App, Bounds, BoxShadow, Corners, Edges, FocusHandle, Hsla, InteractiveElement as _,
    IntoElement, ParentElement, Pixels, Refineable as _, Style, StyleRefinement, Styled, Window,
    canvas, div, hsla, prelude::FluentBuilder as _, px,
};
pub use gpui_base::{FocusableExt, RoleOverride, StyledExt, box_shadow, h_flex, v_flex};
use std::{cell::RefCell, rc::Rc};

use crate::ActiveTheme as _;

pub(crate) const FOCUS_RING_WIDTH: Pixels = px(3.);
pub(crate) const FOCUS_RING_OPACITY: f32 = 0.5;
/// Gap between a borderless element's edge and a focus line drawn off it, in rem.
const FOCUS_LINE_GAP: f32 = 0.125;

/// Ink every layer of a surface's shadow carries — the `rgb(0 0 0 / 0.1)`
/// shadcn/ui spends at each elevation.
const SURFACE_SHADOW_INK: f32 = 0.1;

/// Corner radius for a surface nested `inset` inside a frame whose corners
/// have radius `outer`, so the two read as concentric shapes: the band between
/// them stays even around the corner (design guide: `max(0, outer - gap)`).
pub(crate) fn concentric_radius(outer: Pixels, inset: Pixels) -> Pixels {
    (outer - inset).max(px(0.))
}

/// Resolves the corner-radius part of the same style cascade applied to a surface.
///
/// Material paints outside the child's style pass, so it needs this small projection of the
/// final surface style to use the identical backdrop mask without maintaining a second style
/// representation.
pub(crate) fn resolved_corner_radii(
    defaults: Corners<Pixels>,
    refinement: &StyleRefinement,
    rem_size: Pixels,
) -> Corners<Pixels> {
    let mut style = Style {
        corner_radii: Corners {
            top_left: defaults.top_left.into(),
            top_right: defaults.top_right.into(),
            bottom_right: defaults.bottom_right.into(),
            bottom_left: defaults.bottom_left.into(),
        },
        ..Style::default()
    };
    style.refine(refinement);
    style.corner_radii.to_pixels(rem_size)
}

/// GPUI's native `shadow-md` at `strength` of its full ink.
///
/// Callers animating a surface in pass a rising `strength`; a resting surface
/// passes `1.0`.
///
/// This duplicates the native method's two values only because an animation
/// needs to vary their alpha after the styling context is gone.
pub(crate) fn popover_shadow(strength: f32) -> Vec<BoxShadow> {
    let strength = strength.clamp(0., 1.);
    let ink = hsla(0., 0., 0., SURFACE_SHADOW_INK * strength);
    vec![
        BoxShadow::new(px(0.), px(4.), ink)
            .blur_radius(px(6.))
            .spread_radius(px(-1.)),
        BoxShadow::new(px(0.), px(2.), ink)
            .blur_radius(px(4.))
            .spread_radius(px(-2.)),
    ]
}

/// shadcn/ui's `shadow-lg`, the elevation it lifts a toast to, at `strength` of
/// its full ink.
///
/// A toast sits higher than a popover and is built differently: shadcn gives it
/// a real 1px border rather than the translucent ring it puts on a popup, so
/// there is no ring layer here. Its corner radius is left to the caller.
///
/// The radii retain the existing toast tuning independently of popovers.
pub(crate) fn toast_shadow(strength: f32) -> Vec<BoxShadow> {
    let ink = hsla(0., 0., 0., SURFACE_SHADOW_INK * strength.clamp(0., 1.));
    vec![
        BoxShadow::new(px(0.), px(10.), ink)
            .blur_radius(px(7.5))
            .spread_radius(px(-3.)),
        BoxShadow::new(px(0.), px(4.), ink)
            .blur_radius(px(3.))
            .spread_radius(px(-4.)),
    ]
}

/// shadcn/ui's `shadow-sm`, the elevation it spends on a control raised out of
/// the container it sits in — the active pill of a segmented tab bar — at full
/// ink.
///
/// Unlike a popover or a toast this surface is not floating over the page: it
/// sits *inside* a trough only a few pixels wider than itself, and that trough
/// clips. Both are reasons to keep the falloff tight — there is no room for a
/// wide one, and a wide one would read as grime against the trough wall rather
/// than as lift.
///
/// The radii are Tailwind's halved, for the reason [`popover_shadow`] explains:
/// CSS defines a box shadow's blur radius as twice the gaussian's standard
/// deviation, while GPUI's shader takes the field as the deviation itself
/// (`gaussian(y, sigma)`). Copying Tailwind's `3px` and `2px` across therefore
/// spreads the shadow over twice the distance, which is why
/// [`Styled::shadow_sm`] leaves a haze around a 24px pill where shadcn draws a
/// compact line.
pub(crate) fn raised_shadow() -> Vec<BoxShadow> {
    let ink = hsla(0., 0., 0., SURFACE_SHADOW_INK);
    vec![
        BoxShadow::new(px(0.), px(1.), ink).blur_radius(px(1.5)),
        BoxShadow::new(px(0.), px(1.), ink)
            .blur_radius(px(1.))
            .spread_radius(px(-1.)),
    ]
}

/// Finished styles that read the theme.
///
/// Separate from [`StyledExt`], which holds neutral helpers that make no
/// visual decisions. Everything here does: it reaches into the theme and
/// produces a specific look, which is why it belongs above the base layer.
pub trait ThemeStyled: Styled + Sized {
    /// Give this element the focus appearance the framework's own controls
    /// use: its border tinted with the focus colour, and the ring outside it.
    ///
    /// The ring is dropped when [`crate::Theme::focus_ring`] is off, leaving
    /// the tinted border — an application whose layout clips its containers can
    /// turn it off rather than finding room for the ring in each of them. An
    /// element without a border draws a 1px line on its edge instead, so
    /// borderless controls still show focus.
    ///
    /// Calling this turns the ring on; gate it with `when` for the conditions
    /// that decide whether the control shows one at all — its focus state,
    /// [`FocusableExt::focus_ring`], appearance, and so on.
    ///
    /// The ring sits outside the element's border, so an ancestor that clips
    /// its content will cut it off — leave it a few pixels of room, or don't
    /// clip.
    fn focus_ring_style(self, window: &Window, cx: &App) -> Self
    where
        Self: ParentElement;

    /// Give this element the surface, edge, shadow and radius of a popover.
    ///
    /// This is the one surface every popup shares — Popover, PopupMenu, Select,
    /// Combobox, DatePicker and the editor's hover popovers — so they cannot
    /// drift apart. See [`popover_shadow`] for what the shadow is modelled on.
    fn popover_style(self, cx: &App) -> Self;

    /// [`Self::popover_style`] for a surface mounted in a frosted overlay
    /// [`crate::Material`]: where the theme frosts its overlays the fill
    /// lets the backdrop through ([`crate::Theme::overlay_surface`]), and
    /// the Material puts a blur or an opaque backing under it. Anywhere else
    /// the two are the same. Only a surface in such a Material may use it:
    /// with nothing put under it, it would show what is behind it sharp.
    fn popover_material_style(self, cx: &App) -> Self;

    /// Round this element as far as its size allows — a circle if it is square,
    /// a pill if it is not — unless the theme squares its corners.
    ///
    /// Use this instead of [`gpui::Styled::rounded_full`] on anything the theme
    /// owns. A hardcoded `rounded_full` survives [`crate::Theme::radius`] being
    /// set to zero, which leaves avatars, badge dots and slider thumbs round in
    /// a UI that is square everywhere else. See [`crate::Theme::radius_full`].
    fn rounded_full_style(self, cx: &App) -> Self {
        self.rounded(cx.theme().radius_full())
    }
}

impl<T: Styled + Sized> ThemeStyled for T {
    /// Draw the focus ring the framework's own controls use.
    ///
    /// Calling this turns the ring on; gate it with `when` for the conditions
    /// that decide whether the control shows one at all — its focus state,
    /// [`crate::FocusableExt::focus_ring`], appearance, and so on.
    ///
    /// The ring sits outside the element's border, so an ancestor that clips
    /// its content will cut it off — leave it a few pixels of room, or don't
    /// clip.
    fn focus_ring_style(self, window: &Window, cx: &App) -> Self
    where
        Self: ParentElement,
    {
        focus_style(self, FocusLine::Edge, window, cx)
    }

    fn popover_style(self, cx: &App) -> Self {
        let theme = cx.theme();
        // Opaque strong edge plus GPUI's native medium elevation.
        self.bg(theme.tokens.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border_strong)
            .shadow_md()
            .rounded(theme.radius)
    }

    fn popover_material_style(self, cx: &App) -> Self {
        self.popover_style(cx).bg(cx.theme().overlay_surface())
    }
}

fn border_widths(style: &StyleRefinement, rem_size: Pixels) -> Edges<Pixels> {
    let width = |value: Option<gpui::AbsoluteLength>| {
        value.map(|v| v.to_pixels(rem_size)).unwrap_or_default()
    };
    let widths = &style.border_widths;
    Edges {
        top: width(widths.top),
        bottom: width(widths.bottom),
        left: width(widths.left),
        right: width(widths.right),
    }
}

fn corner_radii(style: &StyleRefinement, rem_size: Pixels) -> Corners<Pixels> {
    let radius = |value: Option<gpui::AbsoluteLength>| {
        value.map(|v| v.to_pixels(rem_size)).unwrap_or_default()
    };
    let radii = &style.corner_radii;
    Corners {
        top_left: radius(radii.top_left),
        top_right: radius(radii.top_right),
        bottom_left: radius(radii.bottom_left),
        bottom_right: radius(radii.bottom_right),
    }
}

fn corner_radii_refinement(radius: Corners<Pixels>) -> StyleRefinement {
    let mut style = StyleRefinement::default();
    style.corner_radii.top_left = Some(radius.top_left.into());
    style.corner_radii.top_right = Some(radius.top_right.into());
    style.corner_radii.bottom_left = Some(radius.bottom_left.into());
    style.corner_radii.bottom_right = Some(radius.bottom_right.into());
    style
}

/// Where a borderless element draws its 1px focus line when
/// [`crate::Theme::focus_ring`] is off.
#[derive(Clone, Copy)]
pub(crate) enum FocusLine {
    /// On the element's edge, in the `ring` colour. For elements whose
    /// content sits clear of the edge and that have no fill of their own.
    Edge,
    /// Inset from the edge, in the given colour. For filled elements, where
    /// the `ring` colour can land close to the fill; pass a colour that
    /// contrasts with it, such as the element's foreground.
    Inside(Hsla),
    /// Just outside the edge, in the `ring` colour. For elements with no
    /// padding, where a line on the edge would touch their text.
    Outside,
}

/// Whether a control that acts on a click should show that `focus_handle`
/// holds focus: only when the last input was the keyboard, as CSS
/// `:focus-visible` decides for buttons and checkboxes. A click, or the focus
/// a dialog hands its first control when it opens, draws no ring.
///
/// Text fields don't use this. Their ring marks where typing goes, so they
/// show it however they got focus.
pub(crate) fn is_focus_visible(focus_handle: &FocusHandle, window: &Window) -> bool {
    focus_handle.is_focused(window) && window.last_input_was_keyboard()
}

/// Style a focused element as [`ThemeStyled::focus_ring_style`] does, with
/// `line` choosing where a borderless element draws its focus line.
pub(crate) fn focus_style<T: Styled + ParentElement>(
    element: T,
    line: FocusLine,
    window: &Window,
    cx: &App,
) -> T {
    focus_style_in(element, line, None, window, cx)
}

/// As [`focus_style`], with the outside ring painted by `layer` when given.
pub(crate) fn focus_style_in<T: Styled + ParentElement>(
    mut element: T,
    line: FocusLine,
    layer: Option<&FocusRingLayer>,
    window: &Window,
    cx: &App,
) -> T {
    let theme = cx.theme();
    if theme.focus_ring {
        return focus_ring_in(
            element.border_color(theme.ring),
            window,
            theme.ring.alpha(FOCUS_RING_OPACITY),
            layer,
        );
    }

    // The ring is painted outside the border, so a clipping ancestor cuts it
    // off. An application whose layout clips heavily turns it off in the theme
    // and keeps the tinted border, which takes no space.
    let rem_size = window.rem_size();
    if border_widths(element.style(), rem_size).any(|width| *width > Pixels::ZERO) {
        return element.border_color(theme.ring);
    }

    let gap = rem_size * FOCUS_LINE_GAP;
    let (color, inset) = match line {
        FocusLine::Edge => (theme.ring, Pixels::ZERO),
        FocusLine::Inside(color) => (color, gap),
        FocusLine::Outside => (theme.ring, -gap),
    };
    // Shrinking or growing the box by `inset` keeps the line concentric with
    // the element's own corners.
    let radius =
        corner_radii(element.style(), rem_size).map(|value| (*value - inset).max(Pixels::ZERO));
    element.child(
        div()
            .when(cfg!(test), |this| {
                this.debug_selector(|| "focus-ring".into())
            })
            .flex_none()
            .absolute()
            .top(inset)
            .left(inset)
            .right(inset)
            .bottom(inset)
            .border_1()
            .border_color(color)
            .refine_style(&corner_radii_refinement(radius)),
    )
}

/// Paint only the outside band, preserving translucent control backgrounds.
pub(crate) fn focus_ring<T: Styled + ParentElement>(element: T, window: &Window, color: Hsla) -> T {
    focus_ring_in(element, window, color, None)
}

/// As [`focus_ring`], but when `layer` is given the band is painted by that
/// layer's [`FocusRingLayer::overlay`] instead of in place.
pub(crate) fn focus_ring_in<T: Styled + ParentElement>(
    mut element: T,
    window: &Window,
    color: Hsla,
    layer: Option<&FocusRingLayer>,
) -> T {
    let rem_size = window.rem_size();
    let border_widths = border_widths(element.style(), rem_size);
    let radius = corner_radii(element.style(), rem_size).map(|value| *value + FOCUS_RING_WIDTH);
    let inset = FOCUS_RING_WIDTH;
    let top = -(inset + border_widths.top);
    let left = -(inset + border_widths.left);
    let right = -(inset + border_widths.right);
    let bottom = -(inset + border_widths.bottom);

    if let Some(layer) = layer {
        // Only mark where the band goes; the layer paints it later.
        layer.0.borrow_mut().ring = Some((radius, color));
        let slot = layer.0.clone();
        return element.child(
            canvas(
                move |bounds, _, _| slot.borrow_mut().bounds = Some(bounds),
                |_, _, _, _| {},
            )
            .absolute()
            .top(top)
            .left(left)
            .right(right)
            .bottom(bottom),
        );
    }

    element.child(
        focus_ring_band(radius, color)
            .top(top)
            .left(left)
            .right(right)
            .bottom(bottom),
    )
}

/// Draw the focus ring just inside the element's edge instead of outside it.
///
/// [`ThemeStyled::focus_ring_style`] paints the ring outside the element, so
/// a clipping ancestor cuts it off. A control that lives in a container with
/// no room to spare -- an accordion header inside its card -- draws the ring
/// inward instead. Its width follows [`crate::Theme::focus_ring`]: the full
/// band when it is on, the 1px edge line when it is off.
pub(crate) fn focus_ring_inside<T: Styled + ParentElement>(
    mut element: T,
    window: &Window,
    cx: &App,
) -> T {
    let theme = cx.theme();
    let radius = corner_radii(element.style(), window.rem_size());
    let (width, color) = if theme.focus_ring {
        (FOCUS_RING_WIDTH, theme.ring.alpha(FOCUS_RING_OPACITY))
    } else {
        (px(1.), theme.ring)
    };
    element.child(
        focus_ring_band(radius, color)
            .border(width)
            .top(px(0.))
            .left(px(0.))
            .right(px(0.))
            .bottom(px(0.)),
    )
}

fn focus_ring_band(radius: Corners<Pixels>, color: Hsla) -> gpui::Div {
    div()
        .when(cfg!(test), |this| {
            this.debug_selector(|| "focus-ring".into())
        })
        .flex_none()
        .absolute()
        .border(FOCUS_RING_WIDTH)
        .border_color(color)
        .refine_style(&corner_radii_refinement(radius))
}

#[derive(Default)]
struct FocusRingSlot {
    ring: Option<(Corners<Pixels>, Hsla)>,
    bounds: Option<Bounds<Pixels>>,
}

/// Paints a child's outside focus ring above that child's later siblings.
///
/// Elements paint in tree order, so where siblings touch -- the items of a
/// segmented group -- the next item's fill covers the part of the ring that
/// lies over it. A group hands one layer to its items and places
/// [`overlay`](Self::overlay) after them; the focused item marks where its
/// ring goes, and the overlay paints it there once every item is painted.
#[derive(Clone, Default)]
pub(crate) struct FocusRingLayer(Rc<RefCell<FocusRingSlot>>);

impl FocusRingLayer {
    /// The element that paints the ring; place it after the group's items.
    pub(crate) fn overlay(&self) -> impl IntoElement {
        let slot = self.0.clone();
        canvas(
            move |_, window, cx| {
                let slot = slot.borrow();
                let ((radius, color), bounds) = (slot.ring?, slot.bounds?);
                let mut band = focus_ring_band(radius, color)
                    .w(bounds.size.width)
                    .h(bounds.size.height)
                    .into_any_element();
                band.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
                Some(band)
            },
            |_, band, window, cx| {
                if let Some(mut band) = band {
                    band.paint(window, cx);
                }
            },
        )
        .absolute()
        .size_0()
    }
}
