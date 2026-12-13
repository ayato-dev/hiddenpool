use hp_domain::{ErrorId, ProfileId, RequestId, Secret};

#[test]
fn profile_id_round_trips_as_lowercase_string() {
    let id = ProfileId::new();
    let s = id.to_string();
    assert_eq!(s.len(), 36);
    assert_eq!(s, s.to_lowercase());
    assert_eq!(s.parse::<ProfileId>().unwrap(), id);
}

#[test]
fn request_id_is_uuid_v7() {
    assert_eq!(RequestId::new().0.get_version_num(), 7);
}

#[test]
fn error_id_is_8_base32_chars() {
    let e = ErrorId::random();
    assert_eq!(e.0.len(), 8);
    assert!(
        e.0.chars()
            .all(|c| c.is_ascii_uppercase() || ('2'..='7').contains(&c))
    );
}

#[test]
fn secret_never_prints_its_value() {
    let s = Secret::new(String::from("hunter2"));
    assert_eq!(format!("{s:?}"), "Secret(***)");
    assert_eq!(format!("{s}"), "Secret(***)");
}

#[test]
fn repository_matches_github_repo_constant() {
    let manifest = include_str!("../../../Cargo.toml");
    assert!(manifest.contains(&format!(
        "https://github.com/{}",
        hp_domain::app_id::GITHUB_REPO
    )));
}

#[test]
fn id_serde_uses_the_string_form_and_rejects_wrong_length() {
    let id = ProfileId::new();
    let json = serde_json::to_string(&id).unwrap();
    assert_eq!(json, format!("\"{id}\""));
    assert_eq!(serde_json::from_str::<ProfileId>(&json).unwrap(), id);
    // the simple (32 char) form is valid for `Uuid`, but ids are always hyphenated
    let simple = id.0.simple().to_string();
    assert!(serde_json::from_str::<ProfileId>(&format!("\"{simple}\"")).is_err());
    assert!("not-a-uuid".parse::<ProfileId>().is_err());
}

#[test]
fn secret_exposes_inner_value_on_request() {
    assert_eq!(Secret::new(vec![1u8, 2, 3]).expose(), &vec![1u8, 2, 3]);
}

#[test]
fn clock_is_close_to_real_time() {
    use hp_domain::{Clock, SystemClock};
    let c = SystemClock;
    assert!(c.now_ms() > 1_700_000_000_000);
    let a = c.monotonic();
    assert!(c.monotonic() >= a);
}

#[test]
fn utc_stamp_is_compact_and_sortable() {
    use hp_domain::clock::format_utc_compact;
    assert_eq!(format_utc_compact(0), "19700101T000000Z");
    // 2026-12-13 10:15:30 UTC
    assert_eq!(format_utc_compact(1_797_156_930_000), "20261213T101530Z");
    // a leap day
    assert_eq!(format_utc_compact(951_782_400_000), "20000229T000000Z");
    assert_eq!(format_utc_compact(-1), "19691231T235959Z");
}
