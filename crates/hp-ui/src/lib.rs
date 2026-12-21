//! The look of HiddenPool: design tokens, the theme, pixel pictures and components on top of
//! gpui-kit (07 §16, §19). Knows nothing about profiles, routes or settings.
#![cfg(windows)]

mod beast;
pub mod components;
mod icons;
pub mod metrics;
mod pixels;
mod text;
pub mod theme;

pub use beast::{Beast, BeastPicture};
pub use icons::{Icon, PixelIcon};
pub use text::{TextRole, TextStyled};
pub use theme::{ThemeMode, Tokens, tokens};

use gpui_kit::App;

/// Prepares gpui-kit and the theme. Call once, before the first window.
pub fn init(mode: ThemeMode, cx: &mut App) {
    gpui_kit::init(cx);
    theme::apply(mode, cx);
    components::toast::init(cx);
}

/// Switches the language of the texts gpui-kit draws itself, such as the menu of a text field.
///
/// The only global language in the program: gpui-kit reads its strings through `rust-i18n`
/// without a locale per call (07 §22.2, rule 6). Our own strings never depend on it.
pub fn set_kit_language(code: &str, cx: &mut App) {
    gpui_kit::component::set_locale(code);
    cx.refresh_windows();
}
