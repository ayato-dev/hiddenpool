//! A newer version is put into the folder of the program. All of it comes to the disk beside the
//! program first, and then only names change: whenever that is cut off, there is a program.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use hp_platform::files::{flush, patiently, remove_folder};

use super::alone;

/// Where the files of a newer version wait for their places. The installer has the same folder.
pub const NEW: &str = "hiddenpool.new";
/// Windows does not let anybody write over a program that runs or delete it, but it may be moved:
/// here are the files of the version before. The installer has the same folder.
const OLD: &str = "hiddenpool.old";

/// Puts the files of `from` beside `exe`, all of them or none. `data`: the program works with them.
pub fn replace(from: &Path, exe: &Path, data: &Path) -> io::Result<()> {
    let own = exe.parent();
    let own = own.ok_or_else(|| io::Error::other("the program has no folder"))?;
    let (new, old) = (own.join(NEW), own.join(OLD));
    remove_folder(&new)?;
    remove_folder(&old)?;
    let put = copy(from, &new).and_then(|mut names| {
        // Until the program itself changes, it is the one before.
        names.sort_by_key(|name| Some(&**name) == exe.file_name());
        let _alone = alone(data)?;
        fs::create_dir(&old)?;
        exchange(&names, own)
    });
    // The program that runs stays until `tidy`.
    for folder in [new, old] {
        let _ = remove_folder(&folder);
    }
    put
}

/// Answers with the names of the files, which are on the disk by then.
fn copy(from: &Path, into: &Path) -> io::Result<Vec<OsString>> {
    fs::create_dir(into)?;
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

/// The new files take the places of the old ones. If one of them does not, all go back.
fn exchange(names: &[OsString], own: &Path) -> io::Result<()> {
    let mut moved = Vec::new();
    let mut give = |from: PathBuf, to: PathBuf| -> io::Result<()> {
        patiently(|| fs::rename(&from, &to))?;
        moved.push((from, to));
        Ok(())
    };
    let put = names.iter().try_for_each(|name| {
        let place = own.join(name);
        if place.exists() {
            give(place.clone(), own.join(OLD).join(name))?;
        }
        give(own.join(NEW).join(name), place)
    });
    if put.is_err() {
        for (from, to) in moved.iter().rev() {
            if let Err(error) = fs::rename(to, from) {
                tracing::error!(%error, "a file of the program does not come back");
            }
        }
    }
    put
}

/// What a newer version has left of the one before, here or by the installer, and what one that was
/// cut off has left of itself. Versions up to 0.2.2 have left files instead of folders. A helper of
/// an agent may still be running from there; then the next start does it.
pub fn tidy(exe: &Path) {
    let Some(own) = exe.parent() else { return };
    for path in fs::read_dir(own).into_iter().flatten().flatten() {
        let path = path.path();
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        if path.extension() == Some(OsStr::new("old")) && name.starts_with("hiddenpool") {
            let _ = if path.is_dir() {
                fs::remove_dir_all(path)
            } else {
                fs::remove_file(path)
            };
        }
    }
    // Whoever is still filling the folder holds it, and then it keeps its name.
    let old = own.join(OLD);
    if fs::rename(own.join(NEW), &old).is_ok() {
        let _ = remove_folder(&old);
    }
}

#[cfg(test)]
mod tests {
    use std::os::windows::fs::OpenOptionsExt as _;

    use hp_platform::test_support::spawn;

    use super::*;

    /// Nobody else has opened the program.
    fn put(from: &Path, exe: &Path) -> io::Result<()> {
        replace(from, exe, tempfile::tempdir().unwrap().path())
    }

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
        put(new.path(), &exe).unwrap();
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
        put(new.path(), &exe).unwrap();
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
        assert!(put(new.path(), &exe).is_err());
        drop(held);
        assert_eq!(names(own), ["a.exe", "b.exe"]);
        assert_eq!(read(own, "a.exe").unwrap(), "old");
        assert_eq!(read(own, "b.exe").unwrap(), "old");
    }

    #[test]
    fn a_program_that_runs_again_keeps_its_files() {
        let [new, own, data] = [(); 3].map(|()| tempfile::tempdir().unwrap());
        let (own, exe) = (own.path(), own.path().join("hiddenpool.exe"));
        fs::write(new.path().join("hiddenpool.exe"), "new").unwrap();
        fs::write(&exe, "old").unwrap();
        let _runs = alone(data.path()).unwrap();
        assert!(replace(new.path(), &exe, data.path()).is_err());
        assert_eq!(names(own), ["hiddenpool.exe"]);
        assert_eq!(read(own, "hiddenpool.exe").unwrap(), "old");
    }

    /// An antivirus has taken two of the new files away.
    #[test]
    fn without_a_new_file_the_old_version_stays_whole() {
        let folder = tempfile::tempdir().unwrap();
        let own = folder.path();
        for folder in [NEW, OLD] {
            fs::create_dir(own.join(folder)).unwrap();
        }
        fs::write(own.join(NEW).join("a.exe"), "new").unwrap();
        let files = ["a.exe", "b.exe", "c.exe"];
        for name in files {
            fs::write(own.join(name), "old").unwrap();
        }
        assert!(exchange(&files.map(OsString::from), own).is_err());
        for name in files {
            assert_eq!(read(own, name).unwrap(), "old");
        }
    }

    /// Somebody opens the program while a newer one is on its way.
    #[test]
    fn a_version_that_still_comes_is_not_swept() {
        let folder = tempfile::tempdir().unwrap();
        let (own, new) = (folder.path(), folder.path().join(NEW));
        fs::create_dir(&new).unwrap();
        fs::write(new.join("NOTICE"), "new").unwrap();
        let comes = fs::File::create(new.join("hiddenpool.exe")).unwrap();
        tidy(&own.join("hiddenpool.exe"));
        assert_eq!(names(&new), ["NOTICE", "hiddenpool.exe"]);
        // It was cut off.
        drop(comes);
        tidy(&own.join("hiddenpool.exe"));
        assert_eq!(names(own), [] as [&str; 0]);
    }
}
