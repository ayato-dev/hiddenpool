//! What is written down of an installed program for its uninstaller, which begins without the
//! arguments and the environment the person has started the program with. On a Mac the program takes
//! itself away and knows them.

use std::path::{Path, PathBuf};

use crate::PlatformError;
#[cfg(windows)]
use crate::paths::canonical_root;
#[cfg(windows)]
use crate::sys::windows::registry::{self, Hive};

/// What the installer tells Windows of the program, see `installer/hiddenpool.nsi`. It goes with the
/// program.
#[cfg(windows)]
const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\HiddenPool";
#[cfg(windows)]
const PLACE: &str = "InstallLocation";
#[cfg(windows)]
const FOLDERS: &str = "DataFolders";

/// The program in this `folder` works with `data`, for which the person has chosen a place. Nobody
/// takes away a copy that is not installed, so nothing is written down for it.
#[cfg(windows)]
pub fn remember_data(folder: &Path, data: &Path) -> Result<(), PlatformError> {
    remember_in(KEY, folder, data)
}

#[cfg(not(windows))]
pub fn remember_data(_: &Path, _: &Path) -> Result<(), PlatformError> {
    Ok(())
}

/// The folders written down for the program in this `folder`. They need not be there any more. A copy
/// that is not installed has none: it must not take away the data of the one that is.
#[cfg(windows)]
pub fn data_folders(folder: &Path) -> Result<Vec<PathBuf>, PlatformError> {
    folders_in(KEY, folder)
}

#[cfg(not(windows))]
pub fn data_folders(_: &Path) -> Result<Vec<PathBuf>, PlatformError> {
    Ok(Vec::new())
}

#[cfg(windows)]
fn remember_in(key: &str, folder: &Path, data: &Path) -> Result<(), PlatformError> {
    if !is_installed(key, folder)? {
        return Ok(());
    }
    let mut known = folders_in(key, folder)?;
    if known.iter().any(|known| known == data) {
        return Ok(());
    }
    known.push(data.to_path_buf());
    let known: Vec<String> = known
        .iter()
        .map(|known| known.display().to_string())
        .collect();
    registry::write_strings(Hive::CurrentUser, key, FOLDERS, &known)
}

#[cfg(windows)]
fn folders_in(key: &str, folder: &Path) -> Result<Vec<PathBuf>, PlatformError> {
    if !is_installed(key, folder)? {
        return Ok(Vec::new());
    }
    let folders = registry::read_strings(Hive::CurrentUser, key, FOLDERS)?;
    Ok(folders.into_iter().map(PathBuf::from).collect())
}

#[cfg(windows)]
fn is_installed(key: &str, folder: &Path) -> Result<bool, PlatformError> {
    let Some(place) = registry::read_string(Hive::CurrentUser, key, PLACE)? else {
        return Ok(false);
    };
    let [place, folder] = [Path::new(&place), folder].map(|path| canonical_root(path, false));
    Ok(matches!((place, folder), (Ok(place), Ok(folder)) if place == folder))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Takes the key away even when the test fails.
    struct Key(String);

    impl Drop for Key {
        fn drop(&mut self) {
            let _ = registry::delete_key(Hive::CurrentUser, &self.0);
        }
    }

    #[test]
    fn data_are_written_down_for_the_installed_program_alone() {
        let key = Key(format!(r"Software\HiddenPool test {}", std::process::id()));
        let (one, other) = (Path::new(r"D:\Данные"), Path::new(r"E:\My data"));
        let [place, copy] = [(); 2].map(|()| tempfile::tempdir().unwrap());
        let remember = |folder: &Path, data| remember_in(&key.0, folder, data).unwrap();
        let known = |folder: &Path| folders_in(&key.0, folder).unwrap();
        let install = |folder: &Path| {
            let spelled = folder.display().to_string().to_uppercase();
            registry::write_string(Hive::CurrentUser, &key.0, PLACE, &spelled).unwrap();
        };
        // Nothing is installed.
        remember(place.path(), one);
        install(place.path());
        remember(copy.path(), one);
        assert_eq!(known(place.path()), [] as [PathBuf; 0]);
        for data in [one, other, one] {
            remember(place.path(), data);
        }
        assert_eq!(known(place.path()), [one, other]);
        assert_eq!(known(copy.path()), [] as [PathBuf; 0]);
        // The installer has moved the program.
        install(copy.path());
        assert_eq!(known(copy.path()), [one, other]);
    }
}
