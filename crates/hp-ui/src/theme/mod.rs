//! The day and the night theme: our tokens and their projection onto the gpui-kit theme.

mod kit;
mod tokens;

use gpui_kit::component::Theme;
use gpui_kit::{App, Global};

pub use tokens::{Accents, Lines, Signal, Surfaces, Texts, Tokens, WaterColors};

/// All fonts come with Windows, so nothing has to be shipped or loaded (07 §16.8). GPUI falls
/// back on its own where a font is missing.
///
/// Names and numbers: the lettering of road signs and of the depth marks at a pool.
pub(crate) const SIGN_FONT: &str = "Bahnschrift";
pub(crate) const SANS_FONT: &str = "Segoe UI Variable Text";
pub(crate) const MONO_FONT: &str = "Cascadia Mono";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ThemeMode {
    #[default]
    Day,
    Night,
}

impl ThemeMode {
    #[must_use]
    pub fn tokens(self) -> &'static Tokens {
        match self {
            Self::Day => &tokens::DAY,
            Self::Night => &tokens::NIGHT,
        }
    }
}

struct ActiveTheme(ThemeMode);

impl Global for ActiveTheme {}

/// The theme on screen now.
#[must_use]
pub fn mode(cx: &App) -> ThemeMode {
    cx.try_global::<ActiveTheme>()
        .map_or_else(ThemeMode::default, |active| active.0)
}

/// The colours of the theme on screen now.
#[must_use]
pub fn tokens(cx: &App) -> &'static Tokens {
    mode(cx).tokens()
}

/// Switches every window to `mode`.
pub fn apply(mode: ThemeMode, cx: &mut App) {
    cx.set_global(ActiveTheme(mode));
    // `change` loads the kit's own theme for the mode; our colours go on top of it.
    Theme::change(kit::mode(mode), None, cx);
    Theme::update(cx, |theme| kit::project(mode.tokens(), theme));
    cx.refresh_windows();
}
