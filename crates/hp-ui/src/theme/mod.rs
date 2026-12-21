//! The light and the dark theme: our tokens and their projection onto the gpui-kit theme.

mod kit;
mod tokens;

use gpui_kit::component::Theme;
use gpui_kit::{App, Global};

pub use tokens::{Accent, Lines, Signal, Surfaces, Texts, Tokens};

/// The spec asks for Onest (07 §16.8). Its files are added once the owner agrees to download
/// them; until then the interface uses the font of Windows.
pub(crate) const UI_FONT: &str = "Segoe UI Variable Text";
pub(crate) const MONO_FONT: &str = "Cascadia Mono";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ThemeMode {
    #[default]
    Light,
    Dark,
}

impl ThemeMode {
    #[must_use]
    pub fn tokens(self) -> &'static Tokens {
        match self {
            Self::Light => &tokens::LIGHT,
            Self::Dark => &tokens::DARK,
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
