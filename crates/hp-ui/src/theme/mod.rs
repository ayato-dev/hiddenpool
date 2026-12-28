//! The light and the dark theme: our tokens and their projection onto the gpui-kit theme.

mod kit;
mod tokens;

use gpui_kit::component::Theme;
use gpui_kit::{App, Global};

pub(crate) use tokens::blend;
pub use tokens::{Accent, Labels, Lines, Signal, Surfaces, Texts, Tokens, Tone};

pub(crate) const UI_FONT: &str = "Onest";
/// It comes with every version of the system. GPUI has no other of its kind to fall back on.
pub(crate) const MONO_FONT: &str = if cfg!(target_os = "macos") {
    "Menlo"
} else {
    "Consolas"
};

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
