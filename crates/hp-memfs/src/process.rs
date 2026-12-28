//! The process that keeps the files of one folder.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use hp_platform::PlatformError;
use hp_platform::memory::{ASSURED, KIND, Locked, is_scarce};
use hp_platform::os::{memory, space};
use hp_platform::volume::{Security, mount};

use crate::disk::Disk;
use crate::pages::{Memory, PAGE, PIECE};

/// Between two programs that use the folder nobody does.
pub const PATIENCE: Duration = Duration::from_secs(10);
/// A site can fill a folder on purpose. It gets this part of the memory of the computer at most.
const PART: u64 = 4;

/// Keeps the files of `folder` until nobody has used them for as long as `patience`. The folder must
/// not exist: it comes and goes with them.
pub fn keep(folder: &Path, patience: Duration) -> Result<(), PlatformError> {
    let limit = usize::try_from(memory()?.whole / PART).unwrap_or(usize::MAX) / PAGE;
    let is_told = AtomicBool::new(false);
    let source = move || {
        // A little is always there: a browser that cannot write down its cookies is of no use.
        let may_have = Locked::total() < ASSURED || !is_scarce();
        let piece = may_have.then(|| Locked::new(PIECE)).flatten();
        // A browser tries again and again: once is enough, until there is some again.
        if !is_told.swap(piece.is_none(), Ordering::Relaxed) && piece.is_none() {
            tracing::warn!("the computer has no memory to spare");
        }
        piece.map(|piece| Box::new(piece) as Memory)
    };
    // As the disk under it: sites can ask how large a disk is, and this one is no reason to tell
    // the profile from the others.
    let above = folder.parent().unwrap_or(folder).to_path_buf();
    let space = move || space(&above).unwrap_or_default();
    let security = Security::of_this_person()?;
    let disk = Arc::new(Disk::new(limit, source, security, space));
    let mounted = mount(folder, KIND, std::process::id(), Arc::clone(&disk))?;
    tracing::info!("the files of a folder are in memory");
    disk.until_left(patience);
    tracing::info!("nobody uses them any more");
    drop(mounted);
    Ok(())
}
