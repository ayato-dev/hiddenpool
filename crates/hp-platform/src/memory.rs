//! Folders whose files are only in the memory of the computer. Nothing of them was ever on the
//! disk, so nothing can be found there later.

#[cfg(target_os = "macos")]
pub use crate::sys::macos::ram::{cover, uncover};

/// Whether this system has such folders. Windows has none without a driver.
pub const IS_OFFERED: bool = cfg!(target_os = "macos");

/// Lays memory over an empty `folder`. `false`: see [`IS_OFFERED`].
#[cfg(not(target_os = "macos"))]
#[allow(clippy::unnecessary_wraps, reason = "a Mac may refuse")]
pub fn cover(_folder: &std::path::Path) -> Result<bool, crate::PlatformError> {
    Ok(false)
}

/// Takes the memory away from the `folder` with everything in it, even while programs use it. The
/// folder itself stays, and one that has none is left alone.
#[cfg(not(target_os = "macos"))]
#[allow(clippy::unnecessary_wraps, reason = "a Mac may refuse")]
pub fn uncover(_folder: &std::path::Path) -> Result<(), crate::PlatformError> {
    Ok(())
}
