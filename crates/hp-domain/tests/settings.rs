use hp_domain::settings::{
    DirectPolicy, FileSettings, ListOrder, MAX_WINDOW_PLACEMENTS, MIN_WINDOW_SIZE, Settings, Theme,
};
use serde_json::json;

#[test]
fn defaults_match_spec() {
    let s = Settings::default();
    assert!(!s.mcp_enabled);
    assert_eq!(s.launch_direct_policy, DirectPolicy::Ask);
    assert_eq!(s.trash_retention_days, Some(30));
    let f = FileSettings::default();
    assert_eq!(
        (f.limits.parallel_launches, f.limits.launch_pause_seconds),
        (4, 0)
    );
    assert_eq!(f.app.close_to_tray, None);
}

#[test]
fn out_of_range_limits_are_clamped_and_reported() {
    let mut f = FileSettings::default();
    f.limits.parallel_launches = 99;
    f.limits.launch_pause_seconds = 600;
    let (f, fixes) = f.clamped();
    assert_eq!(
        (f.limits.parallel_launches, f.limits.launch_pause_seconds),
        (16, 60)
    );
    assert_eq!(fixes.len(), 2);
    assert_eq!(fixes[0].key, "limits.parallel_launches");
    assert_eq!(fixes[0].value, "16");
}

#[test]
fn only_differences_from_default_are_stored() {
    let s = Settings {
        mcp_enabled: true,
        ..Settings::default()
    };
    let diff = s.diff_from_default();
    assert_eq!(diff.len(), 1);
    assert_eq!(diff["mcp.enabled"], json!(true));
}

#[test]
fn unknown_db_keys_are_ignored() {
    let s = Settings::from_entries([("future.key".into(), json!(1))]).unwrap();
    assert_eq!(s, Settings::default());
}

#[test]
fn entries_round_trip_through_diff() {
    let s = Settings {
        launch_direct_policy: DirectPolicy::Deny,
        trash_retention_days: None,
        index_extra_urls: vec!["https://example.test/index.json".into()],
        ..Settings::default()
    };
    let back = Settings::from_entries(s.diff_from_default()).unwrap();
    assert_eq!(back, s);
}

#[test]
fn json_keys_use_dots() {
    let v = serde_json::to_value(Settings::default()).unwrap();
    for key in [
        "mcp.enabled",
        "launch.direct_policy",
        "trash.retention_days",
        "backup.daily",
        "updates.auto_check",
        "updates.skipped_version",
        "index.auto_refresh",
        "index.extra_urls",
        "index.testing_channel",
    ] {
        assert!(v.get(key).is_some(), "missing {key}");
    }
}

#[test]
fn wrong_type_or_unlisted_retention_is_an_error() {
    assert!(Settings::from_entries([("mcp.enabled".into(), json!("yes"))]).is_err());
    assert!(Settings::from_entries([("trash.retention_days".into(), json!(5))]).is_err());
    assert!(Settings::from_entries([("trash.retention_days".into(), json!(90))]).is_ok());
}

#[test]
fn negative_limit_is_clamped_to_the_minimum() {
    let f: FileSettings =
        serde_json::from_value(json!({"limits": {"parallel_checks": -3}})).unwrap();
    let (f, fixes) = f.clamped();
    assert_eq!(f.limits.parallel_checks, 1);
    assert_eq!(fixes.len(), 1);
}

#[test]
fn missing_sections_take_defaults() {
    let f: FileSettings = serde_json::from_value(json!({"format": 1})).unwrap();
    assert_eq!(f, FileSettings::default());
}

#[test]
fn sounds_are_on_until_they_are_turned_off() {
    assert!(FileSettings::default().ui.sounds);
    let (settings, _) = FileSettings::from_value(json!({ "ui": { "sounds": false } })).unwrap();
    assert!(!settings.ui.sounds);
}

fn window(display: &str, width: u32, height: u32) -> serde_json::Value {
    json!({
        "display": display, "x": -10, "y": 20,
        "width": width, "height": height, "maximized": true
    })
}

#[test]
fn window_places_are_read_back_as_written() {
    let written = json!({ "ui": { "windows": [window("a", 1000, 700), window("b", 1280, 800)] } });
    let (settings, fixes) = FileSettings::from_value(written.clone()).unwrap();
    assert!(fixes.is_empty(), "{fixes:?}");
    let read = serde_json::to_value(&settings).unwrap();
    assert_eq!(read["ui"]["windows"], written["ui"]["windows"]);
}

#[test]
fn damaged_window_places_never_cost_the_file() {
    let places = [
        json!(5),
        json!({ "display": "a" }),
        window("small", 100, 100),
    ];
    let many = (0..12).map(|ix| window(&format!("d{ix}"), 1000, 700));
    let file = json!({ "ui": { "theme": "dark", "windows": places.into_iter().chain(many).collect::<Vec<_>>() } });
    let (settings, fixes) = FileSettings::from_value(file).unwrap();
    assert_eq!(settings.ui.theme, Theme::Dark);
    assert_eq!(settings.ui.windows.len(), MAX_WINDOW_PLACEMENTS);
    let first = &settings.ui.windows[0];
    assert_eq!((first.width, first.height), MIN_WINDOW_SIZE);
    assert!(fixes.iter().any(|fix| fix.key == "ui.windows"));

    let (settings, fixes) = FileSettings::from_value(json!({ "ui": { "windows": 7 } })).unwrap();
    assert!(settings.ui.windows.is_empty() && fixes.len() == 1);
}

#[test]
fn an_unknown_order_of_the_list_costs_only_itself() {
    let file = json!({ "ui": { "profiles": {
        "order": "colour", "dense": true, "saved_searches": ["tag:ads"],
    } } });
    let (settings, fixes) = FileSettings::from_value(file).unwrap();
    let list = settings.ui.profiles;
    assert_eq!(list.order, ListOrder::Name);
    assert!(list.dense);
    assert_eq!(list.saved_searches, ["tag:ads"]);
    assert_eq!(fixes.len(), 1);
    assert_eq!(fixes[0].key, "ui.profiles.order");
    assert_eq!(fixes[0].value, "name");
}
