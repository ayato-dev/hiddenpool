//! How far the installer is. It says nothing while it works, but it has told how large its files
//! are together, and they grow in a folder of their own beside the program while it unpacks them.

use std::fs;
use std::path::Path;

use crate::after::NEW;

/// The part of the `total` bytes that is there, from 0 to 1. `folder`: that of the program.
pub(super) fn share(folder: &Path, total: u64) -> f32 {
    let files = fs::read_dir(folder.join(NEW));
    let files = files.into_iter().flatten().flatten();
    // The folder itself does not know how large a file is that somebody still writes.
    let sizes = files.filter_map(|file| Some(fs::metadata(file.path()).ok()?.len()));
    let written: u64 = sizes.sum();
    #[allow(clippy::cast_precision_loss, reason = "it moves a line on the screen")]
    let share = written as f32 / total.max(1) as f32;
    share.min(1.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_installer_has_written_counts() {
        let folder = tempfile::tempdir().unwrap();
        let share_is = |wanted: f32| {
            let share = share(folder.path(), 100);
            assert!((share - wanted).abs() < 0.001, "{share}");
        };
        // The version before.
        fs::write(folder.path().join("hiddenpool.exe"), [1; 80]).unwrap();
        share_is(0.);
        let new = folder.path().join(NEW);
        fs::create_dir(&new).unwrap();
        fs::write(new.join("hiddenpool.exe"), [2; 40]).unwrap();
        share_is(0.4);
        fs::write(new.join("hiddenpool-console.exe"), [3; 80]).unwrap();
        share_is(1.);
    }
}
