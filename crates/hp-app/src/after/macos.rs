//! A newer version takes the place of the whole `HiddenPool.app`: the signature of the system
//! is over all of it, so it is never mixed from two versions.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use hp_platform::desktop::bundle_of;
use hp_platform::files::{flush, remove_folder};

use super::alone;

/// `from` is what the new `HiddenPool.app` has in it. Either all of it comes or nothing
/// changes: the new one is made beside the old one, and once it is on the disk, the names are given
/// over. `data`: the program works with them.
pub fn replace(from: &Path, exe: &Path, data: &Path) -> io::Result<()> {
    let own = bundle_of(exe).ok_or_else(|| io::Error::other("the program is not in a bundle"))?;
    let [new, old] = [beside(&own, "new"), beside(&own, "old")];
    let program = exe.strip_prefix(&own).map_err(io::Error::other)?;
    if !from.join(program).is_file() {
        return Err(io::Error::other("the new version has no program in it"));
    }
    remove_folder(&new)?;
    remove_folder(&old)?;
    let mut files = Vec::new();
    let put = copy(from, &new, &mut files)
        .and_then(|()| flush(&files))
        .and_then(|()| {
            let _alone = alone(data)?;
            fs::rename(&own, &old)?;
            fs::rename(&new, &own).inspect_err(|_| {
                if let Err(error) = fs::rename(&old, &own) {
                    tracing::error!(%error, "the program does not come back to its place");
                }
            })
        });
    // What runs from there goes on to its end without the files.
    let _ = remove_folder(if put.is_ok() { &old } else { &new });
    put
}

/// What an update that was cut off has left.
pub fn tidy(exe: &Path) {
    if let Some(own) = bundle_of(exe) {
        for name in ["new", "old"] {
            let _ = remove_folder(&beside(&own, name));
        }
    }
}

/// `.HiddenPool.app.new`: Finder does not show it.
fn beside(own: &Path, kind: &str) -> PathBuf {
    let name = own.file_name().unwrap_or_default().to_string_lossy();
    own.with_file_name(format!(".{name}.{kind}"))
}

/// Files keep the permission to be run. There are no links in the program.
fn copy(from: &Path, into: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    fs::create_dir(into)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let place = into.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &place, files)?;
        } else {
            fs::copy(entry.path(), &place)?;
            files.push(place);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    const PROGRAM: &str = "Contents/MacOS/hiddenpool";

    fn fill(bundle: &Path, text: &str) -> PathBuf {
        let program = bundle.join(PROGRAM);
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::write(&program, text).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(bundle.join("Contents").join("Info.plist"), text).unwrap();
        program
    }

    /// Nobody else has opened the program.
    fn put(from: &Path, exe: &Path) -> io::Result<()> {
        replace(from, exe, tempfile::tempdir().unwrap().path())
    }

    fn names(folder: &Path) -> Vec<String> {
        let entries = fs::read_dir(folder).unwrap();
        entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    #[test]
    fn a_new_version_takes_the_place_of_the_old_one() {
        let (new, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        fill(new.path(), "new");
        let own = folder.path().join("HiddenPool.app");
        let program = fill(&own, "old");
        fs::write(own.join("Contents").join("not-needed"), "").unwrap();
        // The one before was cut off.
        fs::create_dir(folder.path().join(".HiddenPool.app.new")).unwrap();
        put(new.path(), &program).unwrap();
        assert_eq!(fs::read_to_string(&program).unwrap(), "new");
        let mode = program.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
        assert!(!own.join("Contents").join("not-needed").exists());
        assert_eq!(names(folder.path()), ["HiddenPool.app"]);
    }

    #[test]
    fn without_a_program_in_the_new_version_the_old_one_stays() {
        let (new, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        fs::write(new.path().join("NOTICE"), "new").unwrap();
        let program = fill(&folder.path().join("HiddenPool.app"), "old");
        assert!(put(new.path(), &program).is_err());
        assert_eq!(fs::read_to_string(&program).unwrap(), "old");
        assert_eq!(names(folder.path()), ["HiddenPool.app"]);
    }

    #[test]
    fn a_program_that_runs_again_keeps_its_files() {
        let [new, folder, data] = [(); 3].map(|()| tempfile::tempdir().unwrap());
        fill(new.path(), "new");
        let program = fill(&folder.path().join("HiddenPool.app"), "old");
        let _runs = alone(data.path()).unwrap();
        assert!(replace(new.path(), &program, data.path()).is_err());
        assert_eq!(fs::read_to_string(&program).unwrap(), "old");
        assert_eq!(names(folder.path()), ["HiddenPool.app"]);
    }

    #[test]
    fn a_folder_nobody_may_write_to_keeps_the_old_version() {
        let (new, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        fill(new.path(), "new");
        let program = fill(&folder.path().join("HiddenPool.app"), "old");
        let allow = |mode| {
            let mode = fs::Permissions::from_mode(mode);
            fs::set_permissions(folder.path(), mode).unwrap();
        };
        allow(0o555);
        let replaced = put(new.path(), &program);
        allow(0o755);
        assert!(replaced.is_err());
        assert_eq!(fs::read_to_string(&program).unwrap(), "old");
    }

    #[test]
    fn leftovers_are_swept_and_nothing_else() {
        let folder = tempfile::tempdir().unwrap();
        let program = fill(&folder.path().join("HiddenPool.app"), "own");
        for name in [".HiddenPool.app.old", ".HiddenPool.app.new", "Other.app"] {
            fs::create_dir(folder.path().join(name)).unwrap();
        }
        tidy(&program);
        let mut left = names(folder.path());
        left.sort();
        assert_eq!(left, ["HiddenPool.app", "Other.app"]);
    }
}
