//! Changing the text of a query without typing: what the menu of filters does (07 §3.4).

use super::parse;
use crate::text::search_key;

/// `field:=value` as a person would type it.
#[must_use]
pub fn filter(field: &str, value: &str) -> String {
    let ends_a_value = |c: char| c.is_whitespace() || matches!(c, ',' | '"');
    if value.contains(ends_a_value) {
        format!("{field}:=\"{}\"", value.replace('"', "\"\""))
    } else {
        format!("{field}:={value}")
    }
}

#[must_use]
pub fn has_filter(query: &str, filter: &str) -> bool {
    let filter = meaning(filter);
    words(query).any(|word| meaning(word) == filter)
}

/// Puts the filter into the query in the place of another one about the same field, or takes
/// it out if it is there.
#[must_use]
pub fn toggle_filter(query: &str, filter: &str) -> String {
    let is_there = has_filter(query, filter);
    let wanted = meaning(filter);
    let is_in_the_way = |word: &str| {
        let own = meaning(word);
        own == wanted || (!is_there && own.0.is_some() && own.0 == wanted.0)
    };
    let kept = words(query).filter(|word| !is_in_the_way(word));
    let added = (!is_there).then_some(filter);
    kept.chain(added).collect::<Vec<_>>().join(" ")
}

/// The main name of the field a word is about, and the value as the search compares it: a person may
/// have typed both in another way than the menu does.
fn meaning(word: &str) -> (Option<&'static str>, String) {
    let field = word.split_once(':').and_then(|(name, value)| {
        let field = parse::field(name)?;
        Some((field.name, value))
    });
    match field {
        Some((name, value)) => (Some(name), search_key(value)),
        None => (None, search_key(word)),
    }
}

/// The words of a query with their quotes.
fn words(query: &str) -> impl Iterator<Item = &str> {
    let mut quoted = false;
    query
        .split(move |c: char| {
            quoted ^= c == '"';
            c.is_whitespace() && !quoted
        })
        .filter(|word| !word.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{ProfileQuery, Test, TextField, TextTest};

    #[test]
    fn a_filter_comes_and_goes_and_leaves_the_rest() {
        let running = filter("state", "running");
        assert_eq!(running, "state:=running");
        let query = toggle_filter("shop", &running);
        assert_eq!(query, "shop state:=running");
        assert!(has_filter(&query, &running));
        assert_eq!(toggle_filter(&query, &running), "shop");
    }

    #[test]
    fn a_field_has_one_filter_whatever_language_it_was_typed_in() {
        let warm = filter("stage", "Warm up");
        assert_eq!(warm, "stage:=\"Warm up\"");
        let query = toggle_filter("этап:Новый \"two words\" tag:a", &warm);
        assert_eq!(query, "\"two words\" tag:a stage:=\"Warm up\"");
        assert!(has_filter(&query, &warm));
        assert_eq!(
            toggle_filter(&query, &filter("stage", "New")),
            "\"two words\" tag:a stage:=New"
        );
        assert_eq!(toggle_filter(&query, &warm), "\"two words\" tag:a");
    }

    #[test]
    fn a_filter_is_known_however_it_was_typed() {
        for (typed, filter) in [
            ("State:=Running", filter("state", "running")),
            ("этап:=новый", filter("stage", "Новый")),
            ("тег:=\"warm up\"", filter("tag", "Warm up")),
        ] {
            assert!(has_filter(typed, &filter), "{typed}");
            assert_eq!(toggle_filter(&format!("shop {typed}"), &filter), "shop");
        }
        assert!(!has_filter("tag:ads", &filter("tag", "ads")));
    }

    #[test]
    fn a_filter_goes_alone() {
        let query = "tag:=ads tag:=warm -tag:old";
        let rest = toggle_filter(query, &filter("tag", "ads"));
        assert_eq!(rest, "tag:=warm -tag:old");
    }

    #[test]
    fn a_filter_means_the_name_whatever_is_in_it() {
        for name in [
            "a,b",
            "17\" screens",
            "\"",
            "two \"words\", three",
            "a:b",
            "-a",
        ] {
            let filter = filter("stage", name);
            let words = ["shop", &filter, "tag:a"].join(" ");
            assert!(has_filter(&words, &filter), "{filter}");
            assert_eq!(toggle_filter(&words, &filter), "shop tag:a", "{filter}");
            let read = parse::terms(&filter).unwrap();
            let wanted = Test::Text(
                TextField::Stage,
                vec![TextTest::Equals(crate::text::search_key(name))],
            );
            assert_eq!((read.len(), &read[0].test), (1, &wanted), "{filter}");
        }
    }

    #[test]
    fn what_the_menu_writes_can_be_read() {
        for text in [
            filter("state", "running"),
            filter("state", "error"),
            filter("pinned", "yes"),
            filter("stage", "Warm up"),
            filter("tag", "ads"),
            filter("engine", "camoucat"),
        ] {
            assert!(ProfileQuery::parse(&text).is_ok(), "{text}");
        }
    }
}
