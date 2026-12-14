mod avatar;
mod avatar_group;

pub use avatar::*;
pub use avatar_group::*;

use crate::{Icon, Size, StyledExt as _};
use gpui::{Div, Img, IntoElement, Pixels, Rems, Styled, px, rems};

/// Returns the size of the avatar based on the given [`Size`].
pub(super) fn avatar_size(size: Size) -> Pixels {
    match size {
        Size::Large => px(80.),
        Size::Medium => px(48.),
        Size::Small => px(24.),
        Size::XSmall => px(16.),
        Size::Size(size) => size,
    }
}

/// Extension for add `avatar_size` method to `IntoElement` to apply avatar size to element.
pub(super) trait AvatarSized: IntoElement + Styled {
    /// `ui_text_size` is the theme's default UI text size
    /// (`TextSize::Default.rems(cx)`), resolved by the caller so the fallback
    /// can be built again without the application context.
    fn avatar_text_size(self, size: Size, ui_text_size: Rems) -> Self {
        match size {
            Size::Large => self.text_3xl().font_semibold(),
            Size::Medium => self.text_size(ui_text_size),
            Size::Small => self.text_xs(),
            Size::XSmall => self.text_size(rems(0.65)),
            // Two wide initials, such as "MW", are close to 1.9 em wide, so
            // 0.4 keeps both on one line inside the avatar's border.
            Size::Size(size) => self.text_size(size * 0.4),
        }
    }
}
impl AvatarSized for Div {}
impl AvatarSized for Icon {}
impl AvatarSized for Img {}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::div;

    #[gpui::test]
    fn a_custom_size_gives_the_initials_a_text_size_and_no_box(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let mut initials =
                div().avatar_text_size(Size::Size(px(32.)), crate::TextSize::Default.rems(cx));
            let style = initials.style();

            assert!(
                style.text.font_size.is_some(),
                "the initials scale with the avatar"
            );
            assert!(
                style.size.width.is_none() && style.size.height.is_none(),
                "the initials are as wide as their text, so both letters stay on one line"
            );
        });
    }
}
