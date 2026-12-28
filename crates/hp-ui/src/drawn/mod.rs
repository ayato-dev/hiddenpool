//! The pictures outside the windows are drawn by the same code as those inside, so they never
//! differ. The tests here compare the files with what is drawn; `UPDATE_PICTURES=1 cargo test -p
//! hp-ui drawn` draws the files anew.
#![allow(clippy::unwrap_used, reason = "a broken helper must fail its test")]

mod app_icon;
mod film;
mod icons;

use std::path::Path;

/// The file at `path` from the root of the repository, drawn anew first when that is asked for.
fn file(path: &str, draw: impl FnOnce() -> Vec<u8>) -> Vec<u8> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let file = root.join(path);
    if std::env::var_os("UPDATE_PICTURES").is_some() {
        std::fs::write(&file, draw()).unwrap();
    }
    std::fs::read(file).unwrap()
}
