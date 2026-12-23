//! Tells the program which commit it was built from and when, and gives it its icon, name and
//! version for Windows (08 §6.6). Nothing here depends on the clock, so equal sources give equal
//! builds.

use std::path::Path;

fn main() {
    println!("cargo:rerun-if-env-changed=HP_GIT_SHA");
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    let commit = std::env::var("HP_GIT_SHA")
        .ok()
        .or_else(|| commit_of(Path::new("../../.git")))
        .unwrap_or_default();
    let short: String = commit.trim().chars().take(7).collect();
    println!("cargo:rustc-env=HP_COMMIT={short}");
    let epoch = std::env::var("SOURCE_DATE_EPOCH").unwrap_or_default();
    println!("cargo:rustc-env=HP_BUILD_EPOCH={epoch}");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|system| system == "windows") {
        describe_to_windows();
    }
}

fn describe_to_windows() {
    for file in ["rc", "ico"] {
        println!("cargo:rerun-if-changed=resources/hiddenpool.{file}");
    }
    let [major, minor, patch] = [
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH"),
    ];
    let macros = [
        format!("VERSION_NUMBERS={major},{minor},{patch},0"),
        format!("VERSION_TEXT=\"{}\"", env!("CARGO_PKG_VERSION")),
    ];
    if let Err(e) = embed_resource::compile("resources/hiddenpool.rc", &macros).manifest_optional()
    {
        // The build goes on: only the looks in Windows suffer.
        println!("cargo:warning=no icon and version in the program: {e}");
    }
}

/// The commit `HEAD` points at, read from the files of git.
fn commit_of(git: &Path) -> Option<String> {
    let head = git.join("HEAD");
    println!("cargo:rerun-if-changed={}", head.display());
    let text = std::fs::read_to_string(&head).ok()?;
    let Some(branch) = text.trim().strip_prefix("ref: ") else {
        return Some(text);
    };
    let file = git.join(branch);
    println!("cargo:rerun-if-changed={}", file.display());
    std::fs::read_to_string(file).ok()
}
