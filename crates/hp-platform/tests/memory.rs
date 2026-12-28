//! Real folders in memory.
#![cfg(target_os = "macos")]
#![allow(clippy::unwrap_used, reason = "helpers of integration tests")]

use std::fs;

use hp_platform::memory::{cover, uncover};
use hp_platform::process::SpawnSpec;

#[tokio::test]
async fn what_lies_in_memory_is_gone_with_it() {
    let folder = tempfile::tempdir().unwrap();
    // As every folder of the program on a Mac: with a space, and for people from everywhere.
    let place = folder.path().join("Данные of a profile");
    uncover(&place).unwrap();
    fs::create_dir(&place).unwrap();
    uncover(&place).unwrap();
    assert!(place.is_dir());

    cover(&place, SpawnSpec::default()).await.unwrap();
    fs::create_dir(place.join("browser")).unwrap();
    fs::write(place.join("browser").join("Cookies"), "secret").unwrap();
    // A browser that does not end keeps nothing alive.
    let open = fs::File::open(place.join("browser").join("Cookies")).unwrap();
    uncover(&place).unwrap();
    drop(open);
    assert_eq!(fs::read_dir(&place).unwrap().count(), 0);
    fs::remove_dir(&place).unwrap();
}

#[tokio::test]
async fn two_folders_have_nothing_in_common() {
    let folder = tempfile::tempdir().unwrap();
    let places = ["a", "b"].map(|name| folder.path().join(name));
    for place in &places {
        fs::create_dir(place).unwrap();
        cover(place, SpawnSpec::default()).await.unwrap();
        fs::write(place.join("mine"), place.as_os_str().as_encoded_bytes()).unwrap();
    }
    uncover(&places[0]).unwrap();
    assert!(places[1].join("mine").is_file());
    uncover(&places[1]).unwrap();
}
