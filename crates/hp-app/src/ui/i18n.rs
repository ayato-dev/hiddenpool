//! The texts of the interface in the language on screen (07 §20).

use gpui_kit::{App, Global, SharedString};

use crate::locale::Locale;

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
    locale(cx).fill(key, &[(name, value)]).into()
}

/// The text for `count` things: `key` has a form for each kind of number the language tells
/// apart, such as `key_one` and `key_many`.
pub fn text_counted(key: &str, count: usize, cx: &App) -> SharedString {
    let form = plural_form(count, locale(cx));
    let number = number(count, cx);
    text_with(&format!("{key}_{form}"), "count", &number, cx)
}

/// The rules of CLDR for whole numbers.
fn plural_form(count: usize, locale: Locale) -> &'static str {
    let (tens, ones) = (count % 100 / 10, count % 10);
    match locale {
        Locale::En if count == 1 => "one",
        Locale::Ru if tens != 1 && ones == 1 => "one",
        Locale::Ru if tens != 1 && (2..=4).contains(&ones) => "few",
        Locale::En | Locale::Ru => "many",
    }
}

/// With the thousands apart: `1 204`, `1,204`.
pub fn number(count: usize, cx: &App) -> String {
    grouped(count, locale(cx))
}

fn grouped(count: usize, locale: Locale) -> String {
    let separator = match locale {
        Locale::Ru => '\u{a0}',
        Locale::En => ',',
    };
    let digits = count.to_string();
    let mut text = String::new();
    for (ix, digit) in digits.chars().enumerate() {
        if ix > 0 && (digits.len() - ix).is_multiple_of(3) {
            text.push(separator);
        }
        text.push(digit);
    }
    text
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

/// The beginning of a long text: `most` characters with the sign that there is more.
pub fn shortened(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let start: String = text.chars().take(most - 1).collect();
    format!("{}…", start.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_choose_the_form_of_the_word() {
        let forms =
            |locale| [0, 1, 2, 5, 11, 12, 21, 22, 111, 1004].map(|n| plural_form(n, locale));
        assert_eq!(
            forms(Locale::Ru),
            [
                "many", "one", "few", "many", "many", "many", "one", "few", "many", "few"
            ]
        );
        assert_eq!(forms(Locale::En)[..3], ["many", "one", "many"]);
    }

    #[test]
    fn thousands_stand_apart() {
        assert_eq!(grouped(999, Locale::Ru), "999");
        assert_eq!(grouped(1204, Locale::Ru), "1\u{a0}204");
        assert_eq!(grouped(1_000_000, Locale::En), "1,000,000");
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
