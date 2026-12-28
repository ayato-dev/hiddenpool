//! Whether the other accounts of this computer can open a folder. The system closes the home of a
//! person to them, but not the root of a second disk of Windows or the shared folder of a Mac.

use std::path::Path;

use crate::PlatformError;
use crate::sys::system::access;

/// Whether only this person can open the folder, and the administrators, who could take it anyway.
#[must_use]
pub fn is_private(folder: &Path) -> bool {
    access::is_private(folder).unwrap_or_else(|error| {
        tracing::warn!(%error, "nobody can tell who may open a folder");
        false
    })
}

/// Closes the folder to the other accounts of this computer, with all that is in it. It stays as it is
/// where the disk keeps no rights, and on Windows on a drive that people take along: on the next
/// computer the person has another account, and would be shut out with everybody else.
pub fn make_private(folder: &Path) -> Result<(), PlatformError> {
    if is_private(folder) {
        return Ok(());
    }
    access::make_private(folder)
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use super::*;
    use crate::test_support::{open_to_everybody, shared_place};

    #[test]
    fn a_folder_is_closed_to_others_with_all_that_is_in_it() {
        let root = tempfile::tempdir_in(shared_place()).unwrap();
        let folder = root.path().join("data");
        let below = folder.join("profiles/one");
        std::fs::create_dir_all(&below).unwrap();
        std::fs::write(below.join("Cookies"), "x").unwrap();
        open_to_everybody(root.path()).unwrap();
        for place in [&folder, &below, &below.join("Cookies")] {
            assert!(!is_private(place), "{}", place.display());
        }
        make_private(&folder).unwrap();
        std::fs::write(below.join("History"), "x").unwrap();
        for place in ["Cookies", "History"] {
            assert!(is_private(&below.join(place)), "{place}");
        }
        assert!(is_private(&folder) && !is_private(root.path()));
        assert!(!is_private(&root.path().join("missing")));
    }
}
