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

/// The folders written down. They need not be there any more.
#[cfg(windows)]
pub fn data_folders() -> Result<Vec<PathBuf>, PlatformError> {
    folders_in(KEY)
}

#[cfg(not(windows))]
pub fn data_folders() -> Result<Vec<PathBuf>, PlatformError> {
    Ok(Vec::new())
}

#[cfg(windows)]
fn remember_in(key: &str, folder: &Path, data: &Path) -> Result<(), PlatformError> {
    let Some(place) = registry::read_string(Hive::CurrentUser, key, PLACE)? else {
        return Ok(());
    };
    let [place, folder] = [Path::new(&place), folder].map(|path| canonical_root(path, false));
    let is_installed = matches!((place, folder), (Ok(place), Ok(folder)) if place == folder);
    let mut known = folders_in(key)?;
    if !is_installed || known.iter().any(|known| known == data) {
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
fn folders_in(key: &str) -> Result<Vec<PathBuf>, PlatformError> {
    let folders = registry::read_strings(Hive::CurrentUser, key, FOLDERS)?;
    Ok(folders.into_iter().map(PathBuf::from).collect())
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
    fn only_the_installed_program_writes_down_its_data() {
        let key = Key(format!(r"Software\HiddenPool test {}", std::process::id()));
        let (one, other) = (Path::new(r"D:\Данные"), Path::new(r"E:\My data"));
        let [place, copy] = [(); 2].map(|()| tempfile::tempdir().unwrap());
        let remember = |folder: &Path, data| remember_in(&key.0, folder, data).unwrap();
        // Nothing is installed.
        remember(place.path(), one);
        assert_eq!(folders_in(&key.0).unwrap(), [] as [PathBuf; 0]);

        let spelled = place.path().display().to_string().to_uppercase();
        registry::write_string(Hive::CurrentUser, &key.0, PLACE, &spelled).unwrap();
        remember(copy.path(), one);
        assert_eq!(folders_in(&key.0).unwrap(), [] as [PathBuf; 0]);
        for data in [one, other, one] {
            remember(place.path(), data);
        }
        assert_eq!(folders_in(&key.0).unwrap(), [one, other]);
    }
}
