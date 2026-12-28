//! The languages of the program (07 §20). Every lookup names its language; nothing depends on
//! a language global to the process.

use std::borrow::Cow;

use hp_domain::error::CommandError;
use hp_domain::settings::Language;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Locale {
    Ru,
    En,
}

impl Locale {
    /// The language to speak when the settings ask for `language`.
    pub fn wanted(language: Language) -> Self {
        Self::resolve(language, hp_platform::desktop::ui_language().as_deref())
    }

    /// `system` is the language of the computer, such as `ru-RU`. Any language we do not speak
    /// becomes English.
    fn resolve(language: Language, system: Option<&str>) -> Self {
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
        #[cfg(target_os = "macos")]
        if let Some(text) = self.for_a_mac(key) {
            return text;
        }
        rust_i18n::t!(key, locale = self.code())
    }

    /// Whether there is a text under `key`.
    pub fn has(self, key: &str) -> bool {
        crate::_rust_i18n_try_translate(self.code(), key).is_some()
    }

    /// What is said about the computer of the person has other words for a Mac. They lie under
    /// `on_mac`, with the same names.
    #[cfg(target_os = "macos")]
    fn for_a_mac(self, key: &str) -> Option<Cow<'static, str>> {
        crate::_rust_i18n_try_translate(self.code(), format!("on_mac.{key}"))
    }

    /// [`Self::text`] with every `%{name}` replaced by its value.
    pub fn fill(self, key: &str, values: &[(&str, &str)]) -> String {
        values
            .iter()
            .fold(self.text(key).into_owned(), |text, (name, value)| {
                text.replace(&format!("%{{{name}}}"), value)
            })
    }

    /// The words for an error of the core. A refused value may come with a reason that has words of
    /// its own.
    pub fn explain(self, error: &CommandError) -> String {
        let reason = error.message.args.get("reason");
        let reason = reason.map(|reason| format!("refusals.{reason}"));
        let key = reason.filter(|key| self.text(key) != *key);
        self.text(key.as_ref().unwrap_or(&error.message.key))
            .into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_follows_the_setting_and_then_the_system() {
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
}
