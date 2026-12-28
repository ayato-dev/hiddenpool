//! See [`crate::private`].

use std::fs::{Permissions, set_permissions};
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::Path;

use super::{drive_flags, user};
use crate::PlatformError;

/// The rights of the group and of everybody else.
const OF_OTHERS: u32 = 0o077;

#[allow(clippy::unnecessary_wraps, reason = "Windows may not answer")]
pub fn is_private(folder: &Path) -> Result<bool, PlatformError> {
    // On a disk that comes and goes the system takes everybody for the owner.
    let has_owners = drive_flags(folder)
        .is_some_and(|flags| flags & libc::MNT_IGNORE_OWNERSHIP.unsigned_abs() == 0);
    // Whoever cannot open a folder does not get to what is in it.
    Ok(has_owners && folder.ancestors().any(is_closed))
}

fn is_closed(folder: &Path) -> bool {
    let about = folder.metadata();
    about.is_ok_and(|about| about.uid() == user() && about.mode() & OF_OTHERS == 0)
}

pub fn make_private(folder: &Path) -> Result<(), PlatformError> {
    Ok(set_permissions(folder, Permissions::from_mode(0o700))?)
}

/// For tests: as every new folder is.
#[cfg(feature = "test-support")]
pub fn open_to_everybody(folder: &Path) -> Result<(), PlatformError> {
    Ok(set_permissions(folder, Permissions::from_mode(0o755))?)
}
