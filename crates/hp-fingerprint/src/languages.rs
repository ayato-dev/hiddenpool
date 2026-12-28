//! The list of languages a browser tells to sites (04 §8.2).

use hp_domain::profile::EngineId;
use icu_locale::{LanguageIdentifier, LocaleExpander};

/// A language, or one with its region, and the list a browser with an interface in it comes with. The
/// star is the language with its region. Whatever is not here has the star, the language alone and
/// English.
type Lists = [(&'static str, &'static str)];

/// Out of the resources of Chromium.
const CHROME: &Lists = &[
    ("ar", "ar en-US en"),
    ("bg", "* bg"),
    ("ca", "* ca"),
    ("cs", "* cs"),
    ("el", "* el"),
    ("en-GB", "* en-US en"),
    ("en", "* en"),
    ("es", "* es"),
    ("fa", "fa en-US en"),
    ("ja", "ja en-US en"),
    ("lt", "lt en-US en ru pl"),
    ("nb", "* nb no nn en-US en"),
    ("sk", "* sk cs en-US en"),
    ("sl", "* sl en-GB en"),
    ("sw", "sw en-GB en"),
    ("th", "* th"),
    ("vi", "* vi fr-FR fr en-US en"),
    ("zh-CN", "* zh"),
];
/// Out of `locale_service_glue` of Firefox.
const FIREFOX: &Lists = &[
    ("ar", "ar en-US en"),
    ("be", "be en-US en"),
    ("bg", "bg en-US en"),
    ("ca", "ca en-US en"),
    ("cs", "cs sk en-US en"),
    ("da", "da en-US en"),
    ("de-DE", "de en-US en"),
    ("en-CA", "* en-US en"),
    ("en-ZA", "* en-GB en-US en"),
    ("en", "* en"),
    ("et", "et et-EE en-US en"),
    ("fr-FR", "fr fr-FR en-US en"),
    ("he", "he he-IL en-US en"),
    ("hr-HR", "hr hr-HR en-US en"),
    ("id", "id en-US en"),
    ("is", "is en-US en"),
    ("ja", "ja en-US en"),
    ("kk", "kk ru ru-RU en-US en"),
    ("km", "km en-US en"),
    ("lt", "lt en-US en ru pl"),
    ("lv", "lv en-US en"),
    ("ms", "ms en-US en"),
    ("my", "my en-GB en"),
    ("nb", "* nb no-NO no nn-NO nn en-US en"),
    ("nl-NL", "nl en-US en"),
    ("pl", "pl en-US en"),
    ("ro-RO", "ro-RO ro-GB en"),
    ("sk", "sk cs en-US en"),
    ("sl", "sl en-GB en"),
    ("sq", "sq sq-AL en-US en"),
    ("th", "th en-US en"),
    ("uz", "uz ru en-US en"),
    ("zh-CN", "* zh zh-TW zh-HK en-US en"),
];

/// What a browser set up in `main` has in its list. `main` is a tag such as `de-DE`; a script
/// inside it is dropped, as browsers do, and a language alone is that of its home.
#[must_use]
pub fn languages(main: &str, engine: &EngineId) -> Vec<String> {
    let mut parts = main.split('-');
    let language = parts.next().unwrap_or_default().to_ascii_lowercase();
    let region = parts.find(|part| part.len() == 2 || part.bytes().all(|b| b.is_ascii_digit()));
    let region = region
        .map(str::to_ascii_uppercase)
        .or_else(|| home(&language));
    let whole = region.map_or_else(|| language.clone(), |region| format!("{language}-{region}"));
    let lists = if *engine == EngineId::ALIASMODE {
        CHROME
    } else {
        FIREFOX
    };
    let of = |tag: &str| lists.iter().find(|(known, _)| *known == tag);
    let usual = format!("* {language} en-US en");
    let list = of(&whole).or_else(|| of(&language));
    let list = list.map_or(&*usual, |(_, list)| list);
    let list = list
        .split(' ')
        .map(|tag| if tag == "*" { &whole } else { tag });
    list.map(str::to_owned).collect()
}

/// Where most people who speak a language live.
fn home(language: &str) -> Option<String> {
    let mut id: LanguageIdentifier = language.parse().ok()?;
    LocaleExpander::new_extended().maximize(&mut id);
    id.region.map(|region| region.to_string())
}
