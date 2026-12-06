mod button;
mod button_group;
mod button_icon;
mod dropdown_button;
mod icon_button;
mod split_button;
mod toggle;

pub use button::*;
pub use button_group::*;
pub(crate) use button_icon::*;
pub use dropdown_button::*;
pub use icon_button::{IconButton, IconToggle};
pub use split_button::{IconDropdown, SplitButton};
pub use toggle::*;

use gpui::{Pixels, px};

/// The theme radius the buttons' own corners are drawn for.
const DESIGN_RADIUS: f32 = 6.;

/// A button corner drawn as `designed` pixels at the default theme radius,
/// scaled by the same proportion as the theme's radius, so it rounds and
/// squares off with the rest of the UI (0 is square).
fn scaled_corner(designed: f32, theme_radius: Pixels) -> Pixels {
    px(designed * f32::from(theme_radius) / DESIGN_RADIUS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_button_corner_keeps_its_proportion_to_the_theme_radius() {
        // At the default radius every corner is drawn as designed.
        assert_eq!(scaled_corner(4., px(6.)), px(4.));
        assert_eq!(scaled_corner(5., px(6.)), px(5.));
        // Twice the radius doubles it, and a square theme squares it.
        assert_eq!(scaled_corner(4., px(12.)), px(8.));
        assert_eq!(scaled_corner(5., px(0.)), px(0.));
    }
}

/// Reads the start/end corners and edges a group assigns to its children as
/// physical ones for the global layout direction: in RTL the group's first
/// child sits on the right, so its "left" corners become the right ones.
pub(crate) fn logical_corners_edges(
    corners: gpui::Corners<bool>,
    edges: gpui::Edges<bool>,
    cx: &gpui::App,
) -> (gpui::Corners<bool>, gpui::Edges<bool>) {
    if !gpui_base::LayoutDirection::global(cx).is_rtl() {
        return (corners, edges);
    }
    (
        gpui::Corners {
            top_left: corners.top_right,
            top_right: corners.top_left,
            bottom_left: corners.bottom_right,
            bottom_right: corners.bottom_left,
        },
        gpui::Edges {
            left: edges.right,
            right: edges.left,
            top: edges.top,
            bottom: edges.bottom,
        },
    )
}
