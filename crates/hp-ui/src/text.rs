//! Text roles (07 §16.8). Sizes and weights are never written next to the text itself.

use gpui_kit::{FontWeight, Styled, px};

use crate::theme::{MONO_FONT, SANS_FONT, SIGN_FONT};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextRole {
    /// The name of a page.
    Title,
    /// The heading of a page with nothing on it.
    Lead,
    /// The heading of a dialog, a side panel or a group.
    Panel,
    /// Names and numbers worth reading from afar.
    Name,
    Body,
    /// Buttons, settings and the current item.
    BodyStrong,
    /// Explanations and secondary lines.
    Small,
    /// Key names.
    Caption,
    /// Paths, identifiers and versions.
    Mono,
}

pub trait TextStyled: Styled + Sized {
    #[must_use]
    fn text_role(self, role: TextRole) -> Self {
        let (font, size, line, weight) = match role {
            TextRole::Title => (SIGN_FONT, 32., 40., FontWeight::SEMIBOLD),
            TextRole::Lead => (SIGN_FONT, 28., 36., FontWeight::SEMIBOLD),
            TextRole::Panel => (SIGN_FONT, 22., 28., FontWeight::SEMIBOLD),
            TextRole::Name => (SIGN_FONT, 17., 22., FontWeight::SEMIBOLD),
            TextRole::Body => (SANS_FONT, 15., 22., FontWeight::NORMAL),
            TextRole::BodyStrong => (SANS_FONT, 15., 22., FontWeight::SEMIBOLD),
            TextRole::Small => (SANS_FONT, 14., 20., FontWeight::NORMAL),
            TextRole::Caption => (SANS_FONT, 13., 18., FontWeight::NORMAL),
            TextRole::Mono => (MONO_FONT, 14., 20., FontWeight::NORMAL),
        };
        self.font_family(font)
            .text_size(px(size))
            .line_height(px(line))
            .font_weight(weight)
    }
}

impl<E: Styled> TextStyled for E {}
