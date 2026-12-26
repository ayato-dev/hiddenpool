//! A newer version is put into the folder of the program, file by file.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Windows does not let anybody write over a program that runs, but it may get another name.
const OLD: &str = "old";

/// Puts the files of `from` beside `exe`, all of them or none.
pub fn replace(from: &Path, exe: &Path) -> io::Result<()> {
    let into = exe.parent();
    put(
        from,
        into.ok_or_else(|| io::Error::other("the program has no folder"))?,
    )
}

fn put(from: &Path, into: &Path) -> io::Result<()> {
    let mut moved: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    let done = (|| {
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let place = into.join(entry.file_name());
            let old = place.exists().then(|| old_name(&place));
            if let Some(old) = &old {
                if old.exists() {
                    fs::remove_file(old)?;
                }
                fs::rename(&place, old)?;
            }
            moved.push((place.clone(), old));
            fs::copy(entry.path(), place)?;
        }
        Ok(())
    })();
    if done.is_ok() {
        // The program that runs stays until `tidy`.
        for old in moved.iter().filter_map(|(_, old)| old.as_ref()) {
            let _ = fs::remove_file(old);
        }
    } else {
        for (place, old) in moved.into_iter().rev() {
            let _ = fs::remove_file(&place);
            if let Some(old) = old
                && let Err(error) = fs::rename(&old, &place)
            {
                tracing::error!(%error, "a file of the program does not come back");
            }
        }
    }
    done
}

fn old_name(place: &Path) -> PathBuf {
    let mut name = place.as_os_str().to_owned();
    name.push(".");
    name.push(OLD);
    name.into()
}

/// What a newer version has left of the one before, here or by the installer: files, or a folder
/// with them. A helper of an agent may still be running from there; then the next start does it.
pub fn tidy(exe: &Path) {
    let folder = exe.parent().map(fs::read_dir);
    let entries = folder.into_iter().flatten().flatten().flatten();
    for path in entries.map(|entry| entry.path()) {
        let is_ours = path.extension() == Some(OsStr::new(OLD))
            && path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("hiddenpool"));
        if is_ours {
            let _ = if path.is_dir() {
                fs::remove_dir_all(path)
            } else {
                fs::remove_file(path)
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(folder: &Path, name: &str) -> Option<String> {
        fs::read_to_string(folder.join(name)).ok()
    }

    #[test]
    fn a_new_version_takes_the_place_of_the_old_one() {
        let (new, own) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for (folder, name, text) in [
            (&new, "hiddenpool.exe", "new"),
            (&new, "NOTICE", "new"),
            (&own, "hiddenpool.exe", "old"),
            (&own, "hiddenpool.exe.old", "older"),
            (&own, "NOTICE", "old"),
            (&own, "notes.old", "of the person"),
            (&own, "portable.flag", ""),
        ] {
            fs::write(folder.path().join(name), text).unwrap();
        }
        fs::create_dir(own.path().join("data")).unwrap();
        replace(new.path(), &own.path().join("hiddenpool.exe")).unwrap();
        assert_eq!(read(own.path(), "hiddenpool.exe").unwrap(), "new");
        assert_eq!(read(own.path(), "NOTICE").unwrap(), "new");
        // Nothing of the old version is left, and what is not ours is there.
        let names = || {
            let entries = fs::read_dir(own.path()).unwrap();
            let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
            let mut names: Vec<_> = names.collect();
            names.sort();
            names
        };
        let whole = [
            "NOTICE",
            "data",
            "hiddenpool.exe",
            "notes.old",
            "portable.flag",
        ];
        assert_eq!(names(), whole);
        // Windows keeps a program that runs. The next start takes it away.
        fs::write(own.path().join("hiddenpool.exe.old"), "old").unwrap();
        let aside = own.path().join("hiddenpool.old").join("nsa1.tmp");
        fs::create_dir_all(&aside).unwrap();
        fs::write(aside.join("hiddenpool.exe"), "older").unwrap();
        tidy(&own.path().join("hiddenpool.exe"));
        assert_eq!(names(), whole);
    }

    #[test]
    fn when_a_file_is_held_the_old_version_stays_whole() {
        use std::os::windows::fs::OpenOptionsExt as _;

        let (new, own) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for name in ["a.exe", "b.exe"] {
            fs::write(new.path().join(name), "new").unwrap();
            fs::write(own.path().join(name), "old").unwrap();
        }
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(own.path().join("b.exe"))
            .unwrap();
        assert!(replace(new.path(), &own.path().join("hiddenpool.exe")).is_err());
        drop(held);
        assert_eq!(read(own.path(), "a.exe").unwrap(), "old");
        assert_eq!(read(own.path(), "b.exe").unwrap(), "old");
    }
}
