//! Unpacking an archive nobody has to trust (02 §5.8). Blocking work.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest as _, Sha256};
use tokio_util::sync::CancellationToken;
use zip::ZipArchive;

use super::Failure;
use super::receipt::InstalledFile;

const BUFFER: usize = 256 * 1024;

/// What the list of versions says is inside.
#[derive(Debug, Clone, Copy)]
pub struct Contents {
    pub entries: usize,
    pub bytes: u64,
}

/// Unpacks into the empty folder `into` and lists the files.
pub fn unpack(
    archive: &Path,
    into: &Path,
    expected: Contents,
    stop: &CancellationToken,
    on_progress: impl Fn(u64),
) -> Result<Vec<InstalledFile>, Failure> {
    // The long form of the path: without it Windows stops at 260 characters.
    let into = fs::canonicalize(into)?;
    let mut archive = ZipArchive::new(BufReader::new(File::open(archive)?))?;
    if archive.len() != expected.entries {
        return Err(Failure::UnsafeArchive("the number of entries"));
    }
    let mut files = Vec::with_capacity(archive.len());
    let mut done = 0;
    let mut buffer = vec![0; BUFFER];
    for ix in 0..archive.len() {
        if stop.is_cancelled() {
            return Err(Failure::Stopped);
        }
        let mut entry = archive.by_index(ix)?;
        if entry.is_symlink() {
            return Err(Failure::UnsafeArchive("a link"));
        }
        let name = safe_name(&entry.name()?).ok_or(Failure::UnsafeArchive("a name"))?;
        let path = into.join(&name);
        if entry.is_dir() {
            fs::create_dir_all(&path)?;
            continue;
        }
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        // The folder was empty: a file that is there already has come twice.
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        let mut hash = Sha256::new();
        let mut size = 0;
        loop {
            let read = entry.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            size += read as u64;
            done += read as u64;
            if done > expected.bytes {
                return Err(Failure::UnsafeArchive("the size"));
            }
            hash.update(&buffer[..read]);
            file.write_all(&buffer[..read])?;
        }
        on_progress(done);
        files.push(InstalledFile {
            path: name.to_string_lossy().replace('\\', "/"),
            size,
            sha256: hex(&hash.finalize()),
        });
    }
    Ok(files)
}

/// The path of an entry, if it stays inside the folder on every kind of Windows.
fn safe_name(name: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = name
        .trim_end_matches(['/', '\\'])
        .split(['/', '\\'])
        .collect();
    parts
        .iter()
        .all(|part| is_safe_part(part))
        .then(|| parts.iter().collect())
}

fn is_safe_part(part: &str) -> bool {
    const DEVICES: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];
    let stem = part.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_ascii_uppercase();
    let numbered = |device: &str| {
        stem.strip_prefix(device)
            .is_some_and(|number| number.chars().count() == 1 && number != "0")
    };
    !part.is_empty()
        && !part.ends_with(['.', ' '])
        && !part.contains(|c: char| c.is_control() || r#"<>:"|?*"#.contains(c))
        && !DEVICES.contains(&stem.as_str())
        && !numbered("COM")
        && !numbered("LPT")
}

pub fn hash_of(path: &Path, stop: &CancellationToken) -> Result<String, Failure> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; BUFFER];
    loop {
        if stop.is_cancelled() {
            return Err(Failure::Stopped);
        }
        match file.read(&mut buffer) {
            Ok(0) => return Ok(hex(&hash.finalize())),
            Ok(read) => hash.update(&buffer[..read]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, byte| {
        // Writing into a String cannot fail.
        let _ = write!(text, "{byte:02x}");
        text
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_leave_the_folder_or_confuse_windows_are_refused() {
        for name in [
            "../x",
            "a/../../x",
            "/etc/x",
            r"\x",
            r"C:\x",
            "C:x",
            r"\\server\x",
            "a//b",
            "a:b",
            "a/CON",
            "nul.txt",
            "com1.dll",
            "LPT9",
            "a.",
            "a ",
            "a/ /b",
            "x\0y",
            "",
            "/",
        ] {
            assert_eq!(safe_name(name), None, "{name:?}");
        }
        assert_eq!(safe_name("a/b.dll"), Some(["a", "b.dll"].iter().collect()));
        assert_eq!(safe_name(r"a\b\"), Some(["a", "b"].iter().collect()));
        for name in [
            "console.dll",
            "com.dll",
            "com10.dll",
            "COM0",
            ".hidden",
            "a b.txt",
        ] {
            assert!(safe_name(name).is_some(), "{name}");
        }
    }
}
