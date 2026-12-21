//! The look of HiddenPool: design tokens, the theme and components on top of gpui-kit
//! (07 §16, §19). Knows nothing about profiles, routes or settings.
#![cfg(windows)]

mod assets;
pub mod components;
pub mod mark;
pub mod metrics;
mod text;
pub mod theme;
pub mod water;

pub use assets::Assets;
pub use gpui_kit::assets::IconName;
pub use text::{TextRole, TextStyled};
pub use theme::{ThemeMode, Tokens, tokens};

use gpui_kit::{App, SharedString};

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

/// A name for the element tree built from a fixed prefix and a varying part.
fn child_id(prefix: &str, name: impl std::fmt::Display) -> SharedString {
    format!("{prefix}-{name}").into()
}
