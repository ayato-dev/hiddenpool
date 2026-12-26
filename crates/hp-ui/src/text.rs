//! Text roles (07 §16.8). Sizes and weights are never written next to the text itself.

use std::sync::{Arc, LazyLock};

use gpui_kit::{
    FontFeatures, FontWeight, Pixels, SharedString, Styled, TextRun, Window, black, font, px,
};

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

impl TextRole {
    /// The typeface, the size, the height of a line and the weight.
    fn look(self) -> (&'static str, f32, f32, FontWeight) {
        match self {
            Self::Title => (UI_FONT, 28., 32., FontWeight::BOLD),
            Self::Panel => (UI_FONT, 23., 28., FontWeight::BOLD),
            Self::Heading => (UI_FONT, 19., 24., FontWeight::BOLD),
            Self::Name => (UI_FONT, 16., 20., FontWeight::SEMIBOLD),
            Self::Body => (UI_FONT, 15., 22., FontWeight::MEDIUM),
            Self::BodyStrong => (UI_FONT, 15., 22., FontWeight::BOLD),
            Self::Small => (UI_FONT, 14., 20., FontWeight::MEDIUM),
            Self::Caption => (UI_FONT, 13.5, 18., FontWeight::MEDIUM),
            Self::Mono => (MONO_FONT, 14., 20., FontWeight::NORMAL),
        }
    }

    /// How wide one line of words is.
    #[must_use]
    pub fn width(self, words: SharedString, window: &Window) -> Pixels {
        let (family, size, _, weight) = self.look();
        let mut font = font(family);
        font.weight = weight;
        let run = TextRun {
            len: words.len(),
            font,
            color: black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .layout_line(words, px(size), &[run], None);
        // A line as wide as its room would already be cut.
        line.width.ceil()
    }
}

pub trait TextStyled: Styled + Sized {
    #[must_use]
    fn text_role(self, role: TextRole) -> Self {
        let (font, size, line, weight) = role.look();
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
