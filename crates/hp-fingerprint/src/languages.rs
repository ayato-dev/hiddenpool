//! The list of languages a browser tells to sites (04 §8.2).

use hp_domain::profile::EngineId;
use icu_locale::{LanguageIdentifier, LocaleExpander};

/// A language, or one with its region, and the list a browser with an interface in it comes with. The
/// star is the language with its region. Whatever is not here has the star, the language alone and
/// English.
type Lists = [(&'static str, &'static str)];

/// Out of the resources of Chromium.
const CHROME: &Lists = &[
    ("am", "am en-GB en"),
    ("ar", "ar en-US en"),
    ("bg", "* bg"),
    ("ca", "* ca"),
    ("cs", "* cs"),
    ("el", "* el"),
    ("en-GB", "* en-US en"),
    ("en", "* en"),
    ("es", "* es"),
    ("fa", "fa en-US en"),
    ("gu", "* gu hi-IN hi en-US en"),
    ("ja", "ja en-US en"),
    ("lt", "lt en-US en ru pl"),
    ("mr", "* mr hi-IN hi en-US en"),
    ("nb", "* nb no nn en-US en"),
    ("sk", "* sk cs en-US en"),
    ("sl", "* sl en-GB en"),
    ("sw", "sw en-GB en"),
    ("te", "* te hi-IN hi en-US en"),
    ("th", "* th"),
    ("vi", "* vi fr-FR fr en-US en"),
    ("zh-CN", "* zh"),
];
/// Out of `locale_service_glue` of Firefox.
const FIREFOX: &Lists = &[
    ("ar", "ar en-US en"),
    ("be", "be en-US en"),
    ("bg", "bg en-US en"),
    ("bn", "bn en-US en"),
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
    ("pa", "pa pa-IN en-US en"),
    ("pl", "pl en-US en"),
    ("ro-RO", "ro-RO ro-GB en"),
    ("sk", "sk cs en-US en"),
    ("sl", "sl en-GB en"),
    ("sq", "sq sq-AL en-US en"),
    ("th", "th en-US en"),
    ("uz", "uz ru en-US en"),
    ("zh-CN", "* zh zh-TW zh-HK en-US en"),
];

/// The languages Chrome has an interface in.
const OF_CHROME: &str = "af am ar bg bn ca cs da de el en es et fa fi fil fr gu he hi hr hu id it \
                         ja kn ko lt lv ml mr ms nb nl pl pt ro ru sk sl sr sv sw ta te th tr uk ur \
                         vi zh";
/// The same of Firefox.
const OF_FIREFOX: &str = "af ar az be bg bn bs ca cs cy da de el en es et fa fi fr gl gu he hi hr hu \
                          hy id is it ja ka kk km kn ko lt lv mk mr ms my nb ne nl pa pl pt ro ru si \
                          sk sl sq sr sv ta te th tr uk ur uz vi zh";

/// Whether a browser can be set up in the `language`. In any other one it goes on writing dates and
/// numbers in English, and a page sees both.
pub fn speaks(engine: &EngineId, language: &str) -> bool {
    let known = if *engine == EngineId::ALIASMODE {
        OF_CHROME
    } else {
        OF_FIREFOX
    };
    known.split(' ').any(|known| known == language)
}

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
