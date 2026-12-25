//! How far the installer is. It says nothing while it works, but it has told how large its files
//! are together, and they grow in the folder of the program while it unpacks them.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::PROGRAM;

/// Everything that is large enough to be seen growing.
const FILES: [&str; 3] = [
    PROGRAM,
    "hiddenpool-console.exe",
    "THIRD_PARTY_LICENSES.txt",
];

/// The size of a file and when it was written; `None` while there is no file.
type State = Option<(u64, SystemTime)>;

fn state(file: &Path) -> State {
    let about = fs::metadata(file).ok()?;
    Some((about.len(), about.modified().ok()?))
}

#[derive(Debug)]
struct File {
    path: PathBuf,
    /// The file of the version before, which says nothing about this one.
    before: State,
    is_new: bool,
}

#[derive(Debug)]
pub(super) struct Unpacked {
    files: [File; FILES.len()],
    total: u64,
}

impl Unpacked {
    /// Call before the installer starts. `total`: how many bytes it is going to write.
    pub(super) fn new(folder: &Path, total: u64) -> Self {
        let files = FILES.map(|name| {
            let path = folder.join(name);
            let before = state(&path);
            File {
                path,
                before,
                is_new: false,
            }
        });
        Self { files, total }
    }

    /// The part that has been written, from 0 to 1.
    pub(super) fn share(&mut self) -> f32 {
        let mut written = 0;
        for file in &mut self.files {
            let now = state(&file.path);
            file.is_new |= now != file.before;
            if let (true, Some((size, _))) = (file.is_new, now) {
                written += size;
            }
        }
        #[allow(clippy::cast_precision_loss, reason = "it moves a line on the screen")]
        let share = written as f32 / self.total.max(1) as f32;
        share.min(1.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_installer_has_written_counts() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join(PROGRAM);
        fs::write(&program, [1; 80]).unwrap();
        let mut unpacked = Unpacked::new(folder.path(), 100);
        let mut share_is = |share: f32| assert!((unpacked.share() - share).abs() < 0.001);
        share_is(0.);

        // The installer puts the old program aside and writes the new one bit by bit.
        fs::rename(&program, folder.path().join("hiddenpool.exe.old")).unwrap();
        share_is(0.);
        fs::write(&program, [2; 40]).unwrap();
        share_is(0.4);
        fs::write(&program, [2; 80]).unwrap();
        share_is(0.8);
        fs::write(folder.path().join(FILES[1]), [3; 30]).unwrap();
        share_is(1.);
    }
}
