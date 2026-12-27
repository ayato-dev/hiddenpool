#![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

use hp_domain::command::profiles::{ProfileCreate, ProfilePatch};
use hp_domain::profile::{
    EngineId, GroupName, LabelColor, Note, ProfileName, RouteName, StageName, StartPage, Tag,
    numbered_names,
};
use hp_domain::text::{TextProblem, natural_key, search_key, text_key};
use serde_json::json;

#[test]
fn a_name_is_trimmed_and_measured_in_characters() {
    assert_eq!(ProfileName::new("  Shop 1 ").unwrap().as_str(), "Shop 1");
    assert_eq!(ProfileName::new(" \u{a0} "), Err(TextProblem::Empty));
    // 100 letters of 2 bytes, and 100 emoji of 4 bytes.
    for letter in ["ж", "🦊"] {
        assert!(ProfileName::new(&letter.repeat(100)).is_ok());
        assert_eq!(
            ProfileName::new(&letter.repeat(101)),
            Err(TextProblem::TooLong(100))
        );
    }
    assert_eq!(
        ProfileName::new("two\nlines"),
        Err(TextProblem::Forbidden('\n'))
    );
    assert_eq!(
        StageName::new(&"a".repeat(41)),
        Err(TextProblem::TooLong(40))
    );
}

#[test]
fn a_tag_has_no_comma_and_a_note_may_have_everything() {
    assert_eq!(Tag::new("a,b"), Err(TextProblem::Forbidden(',')));
    assert_eq!(Tag::new(&"a".repeat(33)), Err(TextProblem::TooLong(32)));
    assert_eq!(Note::new(" a,\n b ").unwrap().as_str(), " a,\n b ");
    assert!(Note::new(&"ж".repeat(4000)).is_ok());
    assert!(Note::new(&"ж".repeat(4001)).is_err());
}

#[test]
fn names_that_look_the_same_have_one_key() {
    let key = |name: &str| GroupName::new(name).unwrap().key();
    assert_eq!(key("Группа"), key("ГРУППА"));
    // `й` as one character and as `и` with a breve.
    assert_eq!(text_key("й"), text_key("и\u{306}"));
    assert_ne!(text_key("ещё"), text_key("еще"));
    assert_eq!(search_key("Ещё"), search_key("еще"));
}

#[test]
fn names_sort_the_way_people_count() {
    let mut names = ["Shop 10", "shop 2", "Shop 1", "Shop", "shop 02", "Ads"];
    names.sort_by_cached_key(|name| natural_key(name));
    assert_eq!(
        names,
        ["Ads", "Shop", "Shop 1", "shop 2", "shop 02", "Shop 10"]
    );
    let long = "9".repeat(40);
    assert!(natural_key(&long) < natural_key(&format!("1{long}")));
    assert_eq!(natural_key("Shop 1"), natural_key("shop 1"));
}

#[test]
fn a_batch_is_numbered_and_goes_on_where_the_last_one_ended() {
    let base = ProfileName::new("Shop").unwrap();
    let two = |taken: &[&str]| -> Vec<String> {
        numbered_names(&base, taken.iter().copied())
            .take(2)
            .map(|name| name.to_string())
            .collect()
    };
    assert_eq!(two(&[]), ["Shop 1", "Shop 2"]);
    assert_eq!(two(&["shop 1", "Shop 3"]), ["Shop 2", "Shop 4"]);

    let long = ProfileName::new(&"ж".repeat(100)).unwrap();
    let names: Vec<ProfileName> = numbered_names(&long, []).take(100).collect();
    assert_eq!(names.len(), 100);
    assert!(names[99].as_str().ends_with("ж 100"));
}

#[test]
fn a_taken_name_gets_a_number() {
    let name = |text: &str| RouteName::new(text).unwrap();
    let long = "a".repeat(100);
    let taken = |key: &str| ["de", "de 2", &long].contains(&key);
    assert_eq!(name("NL").unless_taken(taken), name("NL"));
    assert_eq!(name("DE").unless_taken(taken), name("DE 3"));
    let numbered = name(&"A".repeat(100)).unless_taken(taken);
    assert_eq!(numbered, name(&format!("{} 2", "A".repeat(98))));
    // No space is left before the number where the name is cut.
    let parted = name(&format!("{} b", "a".repeat(97)));
    assert_eq!(parted.numbered(2), name(&format!("{} 2", "a".repeat(97))));
}

#[test]
fn a_start_page_is_a_web_address() {
    for good in [
        "https://example.com/a?b=c",
        " http://localhost:8080",
        "about:blank",
    ] {
        assert!(StartPage::new(good).is_ok(), "{good}");
    }
    for bad in [
        "example.com",
        "file:///c:/secret.txt",
        "javascript:alert(1)",
        "about:config",
        "chrome://settings",
        "https://",
        "",
    ] {
        assert!(StartPage::new(bad).is_err(), "{bad}");
    }
}

#[test]
fn engines_and_colours_read_what_they_write() {
    assert_eq!(
        serde_json::to_value(EngineId::CAMOUCAT).unwrap(),
        json!("camoucat")
    );
    assert!(EngineId::try_from("Fury Core".to_owned()).is_err());
    assert!(EngineId::try_from("fury-core".to_owned()).is_ok());
    for color in LabelColor::ALL {
        assert_eq!(LabelColor::parse(color.as_str()), Some(color));
        assert_eq!(serde_json::to_value(color).unwrap(), json!(color.as_str()));
    }
}

#[test]
fn a_patch_tells_a_missing_field_from_null() {
    let read = |value| serde_json::from_value::<ProfilePatch>(value).unwrap();
    assert_eq!(read(json!({})), ProfilePatch::default());
    let cleared = read(json!({ "group_id": null }));
    assert_eq!(cleared.group_id, Some(None));
    assert_eq!(cleared.stage_id, None);
    for patch in [cleared, ProfilePatch::default()] {
        let again = read(serde_json::to_value(&patch).unwrap());
        assert_eq!(again, patch);
    }

    let create = |value| serde_json::from_value::<ProfileCreate>(value).unwrap();
    let short = create(json!({ "name": "A", "engine": "aliasmode" }));
    assert_eq!((short.count, short.stage_id), (1, None));
    let bare = create(json!({ "name": "A", "engine": "aliasmode", "stage_id": null }));
    assert_eq!(bare.stage_id, Some(None));
}
