//! What a file is allowed to be.

use std::io;
use std::path::Path;

/// The system may run the file from now on. On Windows its name says so.
#[cfg(windows)]
pub fn make_executable(_path: &Path) -> io::Result<()> {
    Ok(())
}

/// The system may run the file from now on.
#[cfg(target_os = "macos")]
pub fn make_executable(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}
