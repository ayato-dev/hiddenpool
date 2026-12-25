//! Text roles (07 §16.8). Sizes and weights are never written next to the text itself.

use std::sync::{Arc, LazyLock};

use gpui_kit::{FontFeatures, FontWeight, Styled, px};

use crate::theme::{MONO_FONT, UI_FONT};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextRole {
    /// The name of a page, and the one line of an empty one.
    Title,
    /// The heading of a window.
    Panel,
    /// The heading of an island.
    Heading,
    /// Names of things: profiles, settings, the program.
    Name,
    Body,
    /// Buttons and the current tab.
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
            TextRole::Title => (UI_FONT, 28., 32., FontWeight::BOLD),
            TextRole::Panel => (UI_FONT, 23., 28., FontWeight::BOLD),
            TextRole::Heading => (UI_FONT, 19., 24., FontWeight::BOLD),
            TextRole::Name => (UI_FONT, 16., 20., FontWeight::SEMIBOLD),
            TextRole::Body => (UI_FONT, 15., 22., FontWeight::MEDIUM),
            TextRole::BodyStrong => (UI_FONT, 15., 22., FontWeight::BOLD),
            TextRole::Small => (UI_FONT, 14., 20., FontWeight::MEDIUM),
            TextRole::Caption => (UI_FONT, 13.5, 18., FontWeight::MEDIUM),
            TextRole::Mono => (MONO_FONT, 14., 20., FontWeight::NORMAL),
        };
        self.font_family(font)
            .text_size(px(size))
            .line_height(px(line))
            .font_weight(weight)
    }

    /// Digits of one width, for a number that runs: nothing round it trembles.
    #[must_use]
    fn even_digits(self) -> Self {
        static EVEN: LazyLock<FontFeatures> =
            LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".to_owned(), 1)])));
        self.font_features(EVEN.clone())
    }
}

impl<E: Styled> TextStyled for E {}
