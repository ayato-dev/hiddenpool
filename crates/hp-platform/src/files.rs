//! What a file is allowed to be, what it may be called, and how it gives way to a newer one.

use std::fs;
use std::io::{self, Write as _};
use std::path::Path;

/// The system may run the file from now on. On Windows its name says so.
#[cfg(windows)]
pub fn make_executable(_path: &Path) -> io::Result<()> {
    Ok(())
}

/// The system may run the file from now on.
#[cfg(target_os = "macos")]
pub fn make_executable(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}

/// Whether a file or a folder may be called so on every kind of Windows. An archive from elsewhere
/// may name its files as it likes.
#[must_use]
pub fn is_safe_name(name: &str) -> bool {
    const DEVICES: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_ascii_uppercase();
    let numbered = |device: &str| {
        stem.strip_prefix(device)
            .is_some_and(|number| number.chars().count() == 1 && number != "0")
    };
    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name.contains(|c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        && !DEVICES.contains(&stem.as_str())
        && !numbered("COM")
        && !numbered("LPT")
}

/// Replaces the file at once or leaves it as it was.
pub fn replace(path: &Path, content: &[u8]) -> io::Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".hp-new");
    let new = path.with_file_name(name);
    let mut file = fs::File::create(&new)?;
    file.write_all(content)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&new, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_lead_away_or_confuse_windows_are_refused() {
        for name in [
            "",
            ".",
            "..",
            "a/b",
            r"a\b",
            "a:b",
            "a\nb",
            "x\0y",
            "a.",
            "a ",
            " ",
            "CON",
            "con.js",
            "nul.txt",
            "NUL .txt",
            "com1.dll",
            "LPT9",
            "COM\u{b9}",
        ] {
            assert!(!is_safe_name(name), "{name:?}");
        }
        for name in [
            "console.dll",
            "com.js",
            "com10.dll",
            "COM0",
            ".hidden",
            "a b.txt",
            "компьютер.js",
        ] {
            assert!(is_safe_name(name), "{name}");
        }
    }
}
