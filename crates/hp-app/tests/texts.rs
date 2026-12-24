//! The texts of the interface (07 §20): nothing is missing in one of the languages, and the
//! rules of tone hold.
#![allow(clippy::expect_used, reason = "test helpers outside #[test] functions")]

use std::collections::{BTreeMap, BTreeSet};

type Texts = BTreeMap<String, String>;

fn texts() -> (Texts, Texts) {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/locales");
    let mut locales = rust_i18n_support::load_locales(folder, |_| false);
    let mut take = |code: &str| locales.remove(code).expect("the language has a file");
    (take("ru"), take("en"))
}

/// The names between `%{` and `}`.
fn placeholders(text: &str) -> BTreeSet<&str> {
    text.split("%{")
        .skip(1)
        .filter_map(|rest| rest.split('}').next())
        .collect()
}

#[test]
fn both_languages_have_the_same_keys_with_the_same_placeholders() {
    let (ru, en) = texts();
    let keys = |texts: &Texts| texts.keys().cloned().collect::<BTreeSet<_>>();
    assert_eq!(keys(&ru), keys(&en));
    for (key, text) in &ru {
        assert_eq!(placeholders(text), placeholders(&en[key]), "{key}");
        assert!(
            !text.trim().is_empty() && !en[key].trim().is_empty(),
            "{key}"
        );
    }
}

/// On a Mac these stand in for the texts with the same names, so the values must be the same.
#[test]
fn a_mac_has_its_own_words_only_for_what_is_there() {
    let (ru, en) = texts();
    for texts in [&ru, &en] {
        for (key, text) in texts {
            let Some(stands_for) = key.strip_prefix("on_mac.") else {
                continue;
            };
            assert_eq!(
                placeholders(text),
                placeholders(&texts[stands_for]),
                "{key}"
            );
            // Where another Windows is offered as a device, it is meant.
            let is_meant = stands_for.starts_with("device.");
            assert!(is_meant || !text.contains("Windows"), "{key}");
        }
        for (key, text) in texts.iter().filter(|(_, text)| text.contains("Windows")) {
            let is_covered = texts.contains_key(&format!("on_mac.{key}"));
            let is_meant = key.starts_with("on_mac.") || key.starts_with("device.");
            assert!(is_covered || is_meant, "{key}: {text}");
        }
    }
}

#[test]
fn every_error_of_the_core_has_words() {
    use hp_domain::error::{CommandError, ErrorCode};
    let (ru, _) = texts();
    for code in [
        ErrorCode::ValidationError,
        ErrorCode::Busy,
        ErrorCode::QueueFull,
        ErrorCode::Cancelled,
        ErrorCode::Timeout,
        ErrorCode::StorageError,
        ErrorCode::DiskFull,
        ErrorCode::ConfirmationRequired,
        ErrorCode::AppNotRunning,
        ErrorCode::ProfileNotFound,
        ErrorCode::ProfileInTrash,
        ErrorCode::ProfileLocked,
        ErrorCode::GroupNotFound,
        ErrorCode::StageNotFound,
        ErrorCode::RouteNotFound,
        ErrorCode::RouteInUse,
        ErrorCode::VaultLocked,
        ErrorCode::Internal,
    ] {
        let key = CommandError::new(code, []).message.key;
        assert!(ru.contains_key(&key), "{key}");
    }
}

#[test]
fn the_tone_holds() {
    let (ru, en) = texts();
    for (key, text) in ru.iter().chain(&en) {
        for banned in [
            "!",
            "...",
            " · ",
            "→",
            "К сожалению",
            "Упс",
            "Oops",
            "Please",
            "Извините",
        ] {
            assert!(!text.contains(banned), "{key}: {banned:?} in {text:?}");
        }
        assert!(
            !text.contains("%{count} "),
            "{key}: the unit may move to the next line"
        );
    }
}
