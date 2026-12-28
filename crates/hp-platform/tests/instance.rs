use std::path::Path;

use hp_platform::instance::{InstanceLock, instance_id, is_in_use};

#[test]
fn second_lock_on_same_root_is_refused_until_drop() {
    let d = tempfile::tempdir().unwrap();
    let first = InstanceLock::try_acquire(d.path()).unwrap();
    assert!(first.is_some());
    assert!(InstanceLock::try_acquire(d.path()).unwrap().is_none());
    assert!(is_in_use(d.path()));
    drop(first);
    assert!(!is_in_use(d.path()));
    assert!(InstanceLock::try_acquire(d.path()).unwrap().is_some());
}

#[test]
fn whoever_asks_about_data_that_are_gone_makes_no_folder_for_them() {
    let d = tempfile::tempdir().unwrap();
    let gone = d.path().join("gone");
    assert!(!is_in_use(&gone));
    assert!(!gone.exists());
}

#[test]
fn instance_id_is_16_hex_and_case_insensitive_on_path() {
    let a = instance_id(
        "S-1-5-21-1",
        Path::new("C:\\Users\\Иван\\AppData\\Local\\HiddenPool"),
    );
    let b = instance_id(
        "S-1-5-21-1",
        Path::new("c:\\users\\иван\\appdata\\local\\hiddenpool"),
    );
    assert_eq!(a, b);
    assert_eq!(a.len(), 16);
    assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn instance_id_matches_the_documented_formula() {
    // sha256("S-1-5-21-1|c:\\x"), first 16 hex characters, computed outside Rust.
    assert_eq!(
        instance_id("S-1-5-21-1", Path::new("C:\\X")),
        "8cfd7854fb13b83a"
    );
}

#[test]
fn different_users_get_different_ids() {
    let p = Path::new("C:\\x");
    assert_ne!(instance_id("S-1-5-21-1", p), instance_id("S-1-5-21-2", p));
}

#[cfg(windows)]
#[test]
fn current_sid_looks_like_a_sid() {
    assert!(
        hp_platform::instance::current_user_id()
            .unwrap()
            .starts_with("S-1-5-")
    );
}

#[test]
fn crash_reports_can_do_without_the_heap() {
    hp_platform::dumps::no_heap_in_reports().unwrap();
}
