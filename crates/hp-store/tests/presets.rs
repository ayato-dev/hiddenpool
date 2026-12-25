//! Devices the person has put aside.
#![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

use std::sync::Arc;

use hp_domain::backup::CopyKind;
use hp_domain::identity::{DeviceKind, DeviceParts, Gpu, Preset, ScreenSize};
use hp_domain::profile::{EngineId, PresetName};
use hp_domain::{PresetId, SystemClock};
use hp_store::{Store, StoreError};
use rusqlite::Connection;

fn name(name: &str) -> PresetName {
    PresetName::new(name).unwrap()
}

fn preset(called: &str) -> Preset {
    Preset {
        id: PresetId::new(),
        name: name(called),
        engine: EngineId::ALIASMODE,
        parts: DeviceParts {
            device: Some(DeviceKind::Windows),
            system: Some("11".to_owned()),
            gpu: Some(Gpu {
                vendor: "Google Inc. (AMD)".to_owned(),
                renderer: "ANGLE (AMD, AMD Radeon RX 6600 (0x000073FF) Direct3D11)".to_owned(),
            }),
            cores: Some(12),
            memory: Some(16),
            screen: Some(ScreenSize {
                width: 1920,
                height: 1080,
            }),
            density: Some(10_000),
            battery: Some(0),
            noise: Some(true),
            ..DeviceParts::default()
        },
    }
}

async fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), Arc::new(SystemClock))
        .await
        .unwrap();
    (dir, store)
}

#[tokio::test]
async fn a_preset_is_kept_renamed_and_deleted() {
    let (_dir, store) = store().await;
    let presets = store.presets();
    let (work, home) = (preset("Work"), preset("Home"));
    assert_eq!(presets.add(work.clone()).await.unwrap(), work);
    presets.add(home.clone()).await.unwrap();
    assert_eq!(presets.list().await.unwrap(), [work.clone(), home.clone()]);
    assert_eq!(presets.get(home.id).await.unwrap(), home);

    let taken = presets.add(preset("work")).await;
    assert!(matches!(taken, Err(StoreError::NameTaken(_))), "{taken:?}");
    let taken = presets.rename(home.id, name("WORK")).await;
    assert!(matches!(taken, Err(StoreError::NameTaken(_))), "{taken:?}");
    // Its own name in other letters is free.
    let renamed = presets.rename(work.id, name("WORK")).await.unwrap();
    assert_eq!((renamed.name, renamed.parts), (name("WORK"), work.parts));

    presets.delete(work.id).await.unwrap();
    assert_eq!(presets.list().await.unwrap(), [home]);
    let gone = presets.rename(work.id, name("Again")).await;
    assert!(matches!(gone, Err(StoreError::PresetGone)), "{gone:?}");
    let gone = presets.get(work.id).await;
    assert!(matches!(gone, Err(StoreError::PresetGone)), "{gone:?}");
}

#[tokio::test]
async fn presets_are_in_the_daily_copy() {
    let (dir, store) = store().await;
    store.presets().add(preset("Work")).await.unwrap();
    store.back_up(dir.path(), CopyKind::Daily).await.unwrap();
    let folder = dir.path().join("backups").join(CopyKind::Daily.as_str());
    let copy = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|end| end == "db"));
    let conn = Connection::open(copy.unwrap()).unwrap();
    let kept: String = conn
        .query_row("SELECT name FROM preset", [], |row| row.get(0))
        .unwrap();
    assert_eq!(kept, "Work");
}
