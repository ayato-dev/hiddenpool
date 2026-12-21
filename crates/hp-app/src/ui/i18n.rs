//! The texts of the interface in the language of the person (07 §20). Every lookup names its
//! language; nothing depends on a language global to the process.

use std::borrow::Cow;

use gpui_kit::{App, Global, SharedString};
use hp_domain::settings::Language;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Locale {
    Ru,
    En,
}

impl Locale {
    /// `system` is the language of Windows, such as `ru-RU`. Any language we do not speak
    /// becomes English.
    pub fn resolve(language: Language, system: Option<&str>) -> Self {
        let system_is_russian = || {
            system.is_some_and(|tag| {
                tag.split('-')
                    .next()
                    .is_some_and(|name| name.eq_ignore_ascii_case("ru"))
            })
        };
        match language {
            Language::Ru => Self::Ru,
            Language::System if system_is_russian() => Self::Ru,
            Language::En | Language::System => Self::En,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Ru => "ru",
            Self::En => "en",
        }
    }

    /// The text under `key`: in this language, else in English, else the key itself.
    pub fn text(self, key: &str) -> Cow<'_, str> {
        rust_i18n::t!(key, locale = self.code())
    }
}

struct Current(Locale);

impl Global for Current {}

pub fn locale(cx: &App) -> Locale {
    cx.global::<Current>().0
}

pub fn set_locale(locale: Locale, cx: &mut App) {
    cx.set_global(Current(locale));
    hp_ui::set_kit_language(locale.code(), cx);
}

/// The text under `key` in the language on screen.
pub fn text(key: &str, cx: &App) -> SharedString {
    locale(cx).text(key).into_owned().into()
}

/// [`text`] with `%{name}` replaced by `value`.
pub fn text_with(key: &str, name: &str, value: &str, cx: &App) -> SharedString {
    text(key, cx).replace(&format!("%{{{name}}}"), value).into()
}

/// A size such as `1,2 ГБ`: one digit after the point below ten, none above.
pub fn file_size(bytes: u64, cx: &App) -> SharedString {
    let locale = locale(cx);
    let (count, unit) = scaled(bytes, locale);
    text_with(unit, "count", &count, cx)
}

fn scaled(bytes: u64, locale: Locale) -> (String, &'static str) {
    const UNITS: [&str; 4] = [
        "unit.bytes",
        "unit.kilobytes",
        "unit.megabytes",
        "unit.gigabytes",
    ];
    let mut unit = 0;
    let mut tenths = u128::from(bytes) * 10;
    while tenths >= 10_240 && unit + 1 < UNITS.len() {
        tenths = tenths.div_ceil(1024);
        unit += 1;
    }
    let (whole, rest) = (tenths / 10, tenths % 10);
    let point = match locale {
        Locale::Ru => ',',
        Locale::En => '.',
    };
    let count = if whole >= 10 || rest == 0 {
        whole.to_string()
    } else {
        format!("{whole}{point}{rest}")
    };
    (count, UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_follows_the_setting_and_then_windows() {
        let resolve = Locale::resolve;
        assert_eq!(resolve(Language::System, Some("ru-RU")), Locale::Ru);
        assert_eq!(resolve(Language::System, Some("de-DE")), Locale::En);
        assert_eq!(resolve(Language::System, None), Locale::En);
        assert_eq!(resolve(Language::En, Some("ru-RU")), Locale::En);
        assert_eq!(resolve(Language::Ru, Some("en-US")), Locale::Ru);
    }

    #[test]
    fn an_unknown_key_shows_itself() {
        assert_eq!(Locale::Ru.text("no.such.key"), "no.such.key");
    }

    #[test]
    fn sizes_are_short_and_speak_the_language() {
        let size = |bytes, locale| scaled(bytes, locale);
        assert_eq!(size(0, Locale::Ru), ("0".to_owned(), "unit.bytes"));
        assert_eq!(size(1023, Locale::Ru), ("1023".to_owned(), "unit.bytes"));
        assert_eq!(size(1536, Locale::Ru), ("1,5".to_owned(), "unit.kilobytes"));
        assert_eq!(size(1536, Locale::En), ("1.5".to_owned(), "unit.kilobytes"));
        assert_eq!(
            size(640 * 1024 * 1024, Locale::Ru),
            ("640".to_owned(), "unit.megabytes")
        );
        assert_eq!(
            size(5 << 40, Locale::En),
            ("5120".to_owned(), "unit.gigabytes")
        );
    }
}
