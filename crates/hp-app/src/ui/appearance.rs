//! Keeps the theme and the language on screen in step with the settings and with Windows.

use gpui_kit::{App, WindowAppearance};
use hp_domain::settings::Theme;
use hp_ui::ThemeMode;
use hp_ui::theme;

use super::Ui;
use super::i18n;
use super::settings_store::SettingsStore;
use crate::locale::Locale;

/// Call once, before the first window.
pub fn init(cx: &mut App) {
    if let Err(e) = hp_ui::init(wanted_theme(cx), cx) {
        tracing::warn!(error = %e, "the typeface of the interface did not load");
    }
    i18n::set_locale(wanted_locale(cx), cx);
    let settings = Ui::global(cx).settings.clone();
    cx.observe(&settings, |_, cx| follow(cx)).detach();
}

/// Applies what has changed in the settings or in Windows.
pub fn follow(cx: &mut App) {
    let mode = wanted_theme(cx);
    if mode != theme::mode(cx) {
        theme::apply(mode, cx);
    }
    let locale = wanted_locale(cx);
    if locale != i18n::locale(cx) {
        i18n::set_locale(locale, cx);
    }
}

fn wanted_theme(cx: &App) -> ThemeMode {
    match SettingsStore::read(cx).ui.theme {
        Theme::Light => ThemeMode::Light,
        Theme::Dark => ThemeMode::Dark,
        Theme::System => match cx.window_appearance() {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => ThemeMode::Dark,
            WindowAppearance::Light | WindowAppearance::VibrantLight => ThemeMode::Light,
        },
    }
}

fn wanted_locale(cx: &App) -> Locale {
    Locale::wanted(SettingsStore::read(cx).ui.language)
}
