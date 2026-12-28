//! What a file is allowed to be, what it may be called, and how it gives way to a newer one.

use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long somebody waits for another program to let go of a file.
const PATIENCE: Duration = Duration::from_secs(5);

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

/// Lets this process and its children have as many files open as the system allows. Only a Mac
/// begins with few.
#[cfg(not(target_os = "macos"))]
pub fn open_as_many_as_allowed() -> io::Result<()> {
    Ok(())
}

#[cfg(target_os = "macos")]
pub use crate::sys::macos::open_as_many_as_allowed;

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
    put(path, content, File::sync_all, PATIENCE)
}

/// The same without waiting for the disk, and not for long for another program: for a file that is
/// written in the middle of other work and means nothing after a power failure.
pub fn replace_unflushed(path: &Path, content: &[u8]) -> io::Result<()> {
    put(path, content, |_| Ok(()), PATIENCE / 5)
}

fn put(
    path: &Path,
    content: &[u8],
    flush: fn(&File) -> io::Result<()>,
    patience: Duration,
) -> io::Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".hp-new");
    let new = path.with_file_name(name);
    let mut file = File::create(&new)?;
    file.write_all(content)?;
    flush(&file)?;
    drop(file);
    try_for(patience, || fs::rename(&new, path))
}

/// Deletes the folder with all that is in it. One that is not there is as good.
pub fn remove_folder(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Deletes the file, or the folder as [`remove_folder`] does. One that is not there is as good.
pub fn remove(path: &Path) -> io::Result<()> {
    if path.is_dir() {
        return remove_folder(path);
    }
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Waits until the file, or every file in the folder, is on the disk: what the system has only in its
/// memory goes with the power.
pub fn flush(path: &Path) -> io::Result<()> {
    /// The disk does the work of several at once.
    const AT_ONCE: usize = 8;
    let files = if path.metadata()?.is_dir() {
        files_in(path)?
    } else {
        vec![path.to_path_buf()]
    };
    let open = |file: &PathBuf| patiently(|| File::options().write(true).open(file));
    let part = files.len().div_ceil(AT_ONCE).max(1);
    std::thread::scope(|scope| {
        let write = |files: &[PathBuf]| files.iter().try_for_each(|file| write_out(&open(file)?));
        let parts = files.chunks(part);
        let parts: Vec<_> = parts.map(|part| scope.spawn(move || write(part))).collect();
        parts.into_iter().try_for_each(|part| match part.join() {
            Ok(written) => written,
            Err(panic) => std::panic::resume_unwind(panic),
        })
    })?;
    // Whatever the disk has in its own memory goes with the last one.
    files.last().map_or(Ok(()), |last| open(last)?.sync_all())
}

/// With those of the folders in it. A link leads to a file of somebody else.
fn files_in(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let (mut files, mut rest) = (Vec::new(), vec![folder.to_path_buf()]);
    while let Some(folder) = rest.pop() {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                rest.push(entry.path());
            } else if kind.is_file() {
                files.push(entry.path());
            }
        }
    }
    Ok(files)
}

/// Gives the disk what the system still has of the file.
#[cfg(not(target_os = "macos"))]
fn write_out(file: &File) -> io::Result<()> {
    file.sync_all()
}

/// Gives the disk what the system still has of the file. For `sync_all` a Mac empties the memory of
/// the disk each time, which takes many times longer.
#[cfg(target_os = "macos")]
use crate::sys::macos::write_out;

/// Tries again for a while. An antivirus may be looking at the files, and Windows holds those of a
/// program a moment longer than it runs.
pub fn patiently<T, E>(work: impl FnMut() -> Result<T, E>) -> Result<T, E> {
    try_for(PATIENCE, work)
}

fn try_for<T, E>(patience: Duration, mut work: impl FnMut() -> Result<T, E>) -> Result<T, E> {
    const PAUSE: Duration = Duration::from_millis(250);
    let since = Instant::now();
    loop {
        match work() {
            Err(_) if since.elapsed() < patience => std::thread::sleep(PAUSE),
            done => return done,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_replaced_and_nothing_is_left_beside_it() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("state.json");
        for (content, put) in [
            ("one", replace as fn(&Path, &[u8]) -> _),
            ("two", replace_unflushed),
        ] {
            put(&file, content.as_bytes()).unwrap();
            assert_eq!(fs::read_to_string(&file).unwrap(), content);
            assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
        }
    }

    /// As an antivirus or a backup does it: others may read the file, and nobody may replace it.
    #[cfg(windows)]
    #[test]
    fn a_file_that_is_looked_at_is_replaced_a_moment_later() {
        use std::os::windows::fs::OpenOptionsExt as _;

        const READ: u32 = 1;
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("state.json");
        for put in [replace, replace_unflushed] {
            fs::write(&file, "one").unwrap();
            let held = File::options().read(true).share_mode(READ).open(&file);
            let looks = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(400));
                drop(held.unwrap());
            });
            put(&file, b"two").unwrap();
            assert_eq!(fs::read_to_string(&file).unwrap(), "two");
            looks.join().unwrap();
        }
    }

    #[test]
    fn a_file_and_a_folder_go_and_a_missing_one_is_no_trouble() {
        let root = tempfile::tempdir().unwrap();
        let (file, folder) = (root.path().join("a"), root.path().join("b"));
        fs::write(&file, "").unwrap();
        fs::create_dir_all(folder.join("c")).unwrap();
        for path in [&file, &folder, &folder] {
            remove(path).unwrap();
            assert!(!path.exists());
        }
    }

    #[test]
    fn whatever_is_held_for_a_moment_is_tried_again() {
        let mut tries = 0;
        let done = patiently(|| {
            tries += 1;
            if tries == 3 { Ok(tries) } else { Err(()) }
        });
        assert_eq!(done, Ok(3));
    }

    #[test]
    fn a_folder_is_flushed_with_all_that_is_in_it() {
        let folder = tempfile::tempdir().unwrap();
        let below = folder.path().join("a/b");
        flush(folder.path()).unwrap();
        fs::create_dir_all(&below).unwrap();
        for ix in 0..20 {
            let place = if ix % 2 == 0 { folder.path() } else { &below };
            fs::write(place.join(ix.to_string()), "x").unwrap();
        }
        assert_eq!(files_in(folder.path()).unwrap().len(), 20);
        for path in [folder.path(), &below.join("1")] {
            flush(path).unwrap();
        }
        let missing = flush(&folder.path().join("missing")).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
    }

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
