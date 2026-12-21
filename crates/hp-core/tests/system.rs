//! Commands about the program itself: the report, the space on the disk, the start with Windows.
#![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

mod common;

use common::{TestCore, test_core};
use hp_domain::command::app::{AppAutostartGet, AppAutostartSet, AutostartView};
use hp_domain::command::system::{FolderKind, StorageUsage, SystemReport};
use hp_domain::command::{Caller, Command, CommandBus, Envelope, Reply, Request};
use hp_domain::id::RequestId;

async fn call<R: Request + Into<Command>>(core: &TestCore, request: R) -> R::Output {
    let envelope = Envelope {
        request_id: RequestId::new(),
        caller: Caller::Ui,
        command: request.into(),
        confirmed: true,
    };
    match core.dispatch(envelope).await.unwrap() {
        Reply::Done(value) => serde_json::from_value(value).unwrap(),
        started @ Reply::Started(_) => unreachable_reply(&started),
    }
}

#[allow(clippy::panic, reason = "a wrong answer fails the test")]
fn unreachable_reply(reply: &Reply) -> ! {
    panic!("an immediate command answered {reply:?}")
}

#[tokio::test]
async fn a_portable_program_never_starts_with_windows() {
    let core = test_core().await;
    let off = AutostartView {
        available: false,
        enabled: false,
    };
    assert_eq!(call(&core, AppAutostartGet {}).await, off);
    assert_eq!(call(&core, AppAutostartSet { enabled: true }).await, off);
}

#[tokio::test]
async fn the_report_names_the_version_and_the_last_crash_but_not_the_person() {
    let core = test_core().await;
    let crashes = core.dir.path().join("logs").join("crash");
    std::fs::create_dir_all(&crashes).unwrap();
    for name in [
        "20261201T000000Z-1.txt",
        "20261202T000000Z-1.txt",
        "announced",
    ] {
        std::fs::write(crashes.join(name), "x").unwrap();
    }
    let report = call(&core, SystemReport {}).await.text;
    assert!(
        report.starts_with("HiddenPool: 1.2.3, abc1234, 2026-12-22\n"),
        "{report}"
    );
    assert!(
        report.contains("Last crash report: 20261202T000000Z-1.txt"),
        "{report}"
    );
    let home = std::env::home_dir().unwrap();
    if core.dir.path().starts_with(&home) {
        assert!(report.contains("%USERPROFILE%"), "{report}");
        assert!(!report.contains(home.to_str().unwrap()), "{report}");
    }
}

#[tokio::test]
async fn storage_counts_every_folder_once_and_leaves_out_missing_ones() {
    let core = test_core().await;
    let profiles = core.dir.path().join("profiles");
    std::fs::create_dir_all(profiles.join("a")).unwrap();
    for file in ["one", "a/two", "a/three"] {
        std::fs::write(profiles.join(file), [0u8; 1000]).unwrap();
    }
    let folders = call(&core, StorageUsage {}).await.folders;
    let bytes = |kind| {
        folders
            .iter()
            .find(|folder| folder.kind == kind)
            .map(|folder| folder.bytes)
    };
    assert_eq!(bytes(FolderKind::Profiles), Some(3000));
    // The database is in the data folder, the profiles inside it are counted on their own.
    let data = bytes(FolderKind::Data).unwrap();
    std::fs::write(profiles.join("four"), vec![0u8; 50_000]).unwrap();
    let again = call(&core, StorageUsage {}).await.folders;
    let data_again = again
        .iter()
        .find(|folder| folder.kind == FolderKind::Data)
        .unwrap()
        .bytes;
    assert!(data > 0 && data_again < data + 50_000);
    // By default the components live in the data folder itself.
    assert_eq!(bytes(FolderKind::Components), None);
}
