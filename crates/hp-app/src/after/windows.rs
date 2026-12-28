//! A newer version is put into the folder of the program. All of it comes to the disk beside the
//! program first, and then only names change: whenever that is cut off, there is a program.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::Path;

use hp_platform::files::{flush, patiently, remove_folder};

/// Where the files of a newer version wait for their places. The installer has the same folder.
pub const NEW: &str = "hiddenpool.new";
/// Windows does not let anybody write over a program that runs or delete it, but it may be moved:
/// here are the files of the version before. The installer has the same folder.
const OLD: &str = "hiddenpool.old";

/// Puts the files of `from` beside `exe`, all of them or none.
pub fn replace(from: &Path, exe: &Path) -> io::Result<()> {
    let own = exe.parent();
    let own = own.ok_or_else(|| io::Error::other("the program has no folder"))?;
    let (new, old) = (own.join(NEW), own.join(OLD));
    for folder in [&new, &old] {
        remove_folder(folder)?;
        fs::create_dir(folder)?;
    }
    let put = copy(from, &new).and_then(|mut names| {
        // Until the program itself changes, it is the one before.
        names.sort_by_key(|name| Some(&**name) == exe.file_name());
        let put = names.iter().try_for_each(|name| {
            let place = own.join(name);
            if place.exists() {
                fs::rename(&place, old.join(name))?;
            }
            patiently(|| fs::rename(new.join(name), &place))
        });
        put.inspect_err(|_| put_back(&names, own))
    });
    // The program that runs stays until `tidy`.
    for folder in [new, old] {
        let _ = remove_folder(&folder);
    }
    put
}

/// Answers with the names of the files, which are on the disk by then.
fn copy(from: &Path, into: &Path) -> io::Result<Vec<OsString>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            fs::copy(entry.path(), into.join(entry.file_name()))?;
            names.push(entry.file_name());
        }
    }
    let files: Vec<_> = names.iter().map(|name| into.join(name)).collect();
    patiently(|| flush(&files))?;
    Ok(names)
}

fn put_back(names: &[OsString], own: &Path) {
    for name in names {
        let [place, new, old] =
            [own.to_path_buf(), own.join(NEW), own.join(OLD)].map(|folder| folder.join(name));
        let back = if old.exists() {
            fs::rename(old, place)
        } else if new.exists() {
            Ok(())
        } else {
            // The version before has had no such file.
            fs::remove_file(place)
        };
        if let Err(error) = back {
            tracing::error!(%error, "a file of the program does not come back");
        }
    }
}

/// What a newer version has left of the one before, here or by the installer, and what one that was
/// cut off has left of itself. Versions up to 0.2.2 have left files instead of folders. A helper of
/// an agent may still be running from there; then the next start does it.
pub fn tidy(exe: &Path) {
    let folder = exe.parent().map(fs::read_dir);
    let entries = folder.into_iter().flatten().flatten().flatten();
    for path in entries.map(|entry| entry.path()) {
        let is_left = path.extension() == Some(OsStr::new("old")) || path.ends_with(NEW);
        let is_ours = path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("hiddenpool"));
        if is_left && is_ours {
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
    use std::os::windows::fs::OpenOptionsExt as _;

    use hp_platform::test_support::spawn;

    use super::*;

    fn read(folder: &Path, name: &str) -> Option<String> {
        fs::read_to_string(folder.join(name)).ok()
    }

    fn names(folder: &Path) -> Vec<String> {
        let entries = fs::read_dir(folder).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = names.collect();
        names.sort();
        names
    }

    #[test]
    fn a_new_version_takes_the_place_of_the_old_one() {
        let (new, own) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (own, exe) = (own.path(), own.path().join("hiddenpool.exe"));
        for (folder, name, text) in [
            (new.path(), "hiddenpool.exe", "new"),
            (new.path(), "NOTICE", "new"),
            (own, "hiddenpool.exe", "old"),
            (own, "NOTICE", "old"),
            (own, "notes.old", "of the person"),
            (own, "portable.flag", ""),
        ] {
            fs::write(folder.join(name), text).unwrap();
        }
        fs::create_dir(own.join("data")).unwrap();
        // The one before was cut off.
        fs::create_dir(own.join(NEW)).unwrap();
        fs::write(own.join(NEW).join("THIRD_PARTY_LICENSES.txt"), "half").unwrap();
        replace(new.path(), &exe).unwrap();
        assert_eq!(read(own, "hiddenpool.exe").unwrap(), "new");
        assert_eq!(read(own, "NOTICE").unwrap(), "new");
        // Nothing of the old version is left, and what is not ours is there.
        let whole = [
            "NOTICE",
            "data",
            "hiddenpool.exe",
            "notes.old",
            "portable.flag",
        ];
        assert_eq!(names(own), whole);
        // Windows keeps a program that runs. The next start takes it away.
        let aside = own.join(OLD).join("nsa1.tmp");
        for folder in [&aside, &own.join(NEW)] {
            fs::create_dir_all(folder).unwrap();
            fs::write(folder.join("hiddenpool.exe"), "older").unwrap();
        }
        fs::write(own.join("hiddenpool.exe.old"), "of 0.2.2").unwrap();
        tidy(&exe);
        assert_eq!(names(own), whole);
    }

    /// Whoever puts the new version in place is the program itself.
    #[test]
    fn a_program_gives_up_its_place_while_it_runs() {
        let (new, own) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (own, exe) = (own.path(), own.path().join("hiddenpool.exe"));
        let system = std::env::var_os("SystemRoot").unwrap();
        fs::copy(Path::new(&system).join("System32/ping.exe"), &exe).unwrap();
        fs::write(new.path().join("hiddenpool.exe"), "new").unwrap();
        let mut runs = spawn(&exe, &["-n", "60", "127.0.0.1"], &[]).unwrap();
        replace(new.path(), &exe).unwrap();
        assert!(runs.is_running());
        assert_eq!(read(own, "hiddenpool.exe").unwrap(), "new");
        assert_eq!(names(own), ["hiddenpool.exe", OLD]);
        drop(runs);
        let swept = patiently(|| {
            tidy(&exe);
            (names(own) == ["hiddenpool.exe"]).then_some(()).ok_or(())
        });
        assert_eq!(swept, Ok(()));
    }

    #[test]
    fn when_a_file_is_held_the_old_version_stays_whole() {
        let (new, own) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (own, exe) = (own.path(), own.path().join("b.exe"));
        for name in ["a.exe", "b.exe", "only-new"] {
            fs::write(new.path().join(name), "new").unwrap();
        }
        for name in ["a.exe", "b.exe"] {
            fs::write(own.join(name), "old").unwrap();
        }
        let mut options = fs::OpenOptions::new();
        let held = options.read(true).share_mode(1).open(&exe).unwrap();
        assert!(replace(new.path(), &exe).is_err());
        drop(held);
        assert_eq!(names(own), ["a.exe", "b.exe"]);
        assert_eq!(read(own, "a.exe").unwrap(), "old");
        assert_eq!(read(own, "b.exe").unwrap(), "old");
    }
}
