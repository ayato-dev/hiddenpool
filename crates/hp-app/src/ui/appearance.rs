//! Keeps the theme and the language on screen in step with the settings and with Windows.

use gpui_kit::{App, WindowAppearance};
use hp_domain::settings::Theme;
use hp_ui::ThemeMode;
use hp_ui::theme;

use super::Ui;
use super::i18n::{self, Locale};
use super::settings_store::SettingsStore;

/// Call once, before the first window.
pub fn init(cx: &mut App) {
    hp_ui::init(wanted_theme(cx), cx);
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
    let system = hp_platform::desktop::ui_language();
    Locale::resolve(SettingsStore::read(cx).ui.language, system.as_deref())
}
