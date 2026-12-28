//! The look of HiddenPool: design tokens, the theme, pictures and components on top of
//! gpui-kit (07 §16, §19). Knows nothing about profiles, routes or settings.

mod app_icon;
pub mod components;
#[cfg(test)]
mod drawn;
mod flags;
mod fonts;
mod icns;
mod icons;
mod logo;
pub mod metrics;
pub mod motion;
mod picture;
mod pixels;
mod text;
pub mod theme;

pub use app_icon::AppIcon;
pub use flags::Flag;
pub use icons::{Glyph, Icon, Icons, Spinner};
pub use logo::{Logo, LogoPicture};
pub use picture::{Figure, Mark, Picture, Portrait};
pub use text::{TextRole, TextStyled};
pub use theme::{ThemeMode, Tokens, Tone, tokens};

use gpui_kit::App;

/// Prepares gpui-kit, the typeface and the theme. Call once, before the first window.
///
/// An error means that Onest did not load. The interface works all the same: GPUI draws the
/// text in Segoe UI then.
pub fn init(mode: ThemeMode, cx: &mut App) -> gpui_kit::Result<()> {
    gpui_kit::init(cx);
    let typeface = fonts::load(cx);
    theme::apply(mode, cx);
    components::toast::init(cx);
    typeface
}

/// Switches the language of the texts gpui-kit draws itself, such as the menu of a text field.
///
/// The only global language in the program: gpui-kit reads its strings through `rust-i18n`
/// without a locale per call (07 §22.2, rule 6). Our own strings never depend on it.
pub fn set_kit_language(code: &str, cx: &mut App) {
    gpui_kit::component::set_locale(code);
    cx.refresh_windows();
}
