//! See [`crate::memory`]. A disk in memory needs no rights of an administrator here. What the
//! system moves out of memory it encrypts with a key that is gone after a restart.

use std::ffi::{CStr, CString, OsStr};
use std::io;
use std::mem::MaybeUninit;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;
use std::process::Command;

use super::computer::memory_gb;
use crate::PlatformError;

/// A disk is as long as so many of these, in bytes.
const SECTOR: u64 = 512;
/// When the computer does not tell how much memory it has.
const LITTLE_GB: u16 = 8;

/// Lays memory over an empty `folder`: up to half of what the computer has, and taken only as
/// files come. `false`: see [`crate::memory::IS_OFFERED`].
pub fn cover(folder: &Path) -> Result<bool, PlatformError> {
    let half = u64::from(memory_gb().unwrap_or(LITTLE_GB)) << 29;
    let sectors = format!("ram://{}", half / SECTOR);
    let told = run(
        "/usr/bin/hdiutil",
        &["attach", "-nomount", &sectors].map(OsStr::new),
    )?;
    let device = told.split_whitespace().next();
    let device = device.filter(|device| device.starts_with("/dev/disk"));
    let device = device.ok_or_else(|| PlatformError::Os {
        call: "hdiutil",
        message: told.clone(),
    })?;
    let laid = lay(device, folder);
    if laid.is_err() {
        let _ = detach(device);
    }
    laid.map(|()| true)
}

fn lay(device: &str, folder: &Path) -> Result<(), PlatformError> {
    // The system would keep what goes to the other name of the disk in memory a second time.
    let raw = device.replacen("/dev/", "/dev/r", 1);
    run(
        "/sbin/newfs_hfs",
        &["-v", "HiddenPool", &raw].map(OsStr::new),
    )?;
    // The Finder does not show it, and nothing on it runs with the rights of somebody else.
    let how = ["-t", "hfs", "-o", "nobrowse,nodev,nosuid", device].map(OsStr::new);
    let args: Vec<_> = how.into_iter().chain([folder.as_os_str()]).collect();
    run("/sbin/mount", &args).map(drop)
}

/// Takes the memory away from the `folder` with everything in it, even while programs use it. The
/// folder itself stays, and one that has none is left alone.
pub fn uncover(folder: &Path) -> Result<(), PlatformError> {
    device_over(folder)?.map_or(Ok(()), |device| detach(&device))
}

fn detach(device: &str) -> Result<(), PlatformError> {
    run(
        "/usr/bin/hdiutil",
        &["detach", "-force", device].map(OsStr::new),
    )
    .map(drop)
}

/// The disk that begins right at the `folder`.
fn device_over(folder: &Path) -> Result<Option<String>, PlatformError> {
    let folder = match folder.canonicalize() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        folder => folder?,
    };
    let path = CString::new(folder.as_os_str().as_bytes()).map_err(io::Error::from)?;
    let mut found = MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: the path ends with a zero and outlives the call; `found` is writable.
    if unsafe { libc::statfs(path.as_ptr(), found.as_mut_ptr()) } != 0 {
        return Err(super::process::last_error("statfs"));
    }
    // SAFETY: the system has filled the structure.
    let found = unsafe { found.assume_init() };
    // SAFETY: the system ends both texts with a zero.
    let [at, device] = [&found.f_mntonname, &found.f_mntfromname]
        .map(|text| unsafe { CStr::from_ptr(text.as_ptr()) });
    let is_here = Path::new(OsStr::from_bytes(at.to_bytes())) == folder;
    Ok(is_here.then(|| device.to_string_lossy().into_owned()))
}

/// What the program has said.
#[allow(
    clippy::disallowed_methods,
    reason = "a tool of the system that ends at once has no job"
)]
fn run(program: &'static str, args: &[&OsStr]) -> Result<String, PlatformError> {
    let done = Command::new(program).args(args).output()?;
    if done.status.success() {
        return Ok(String::from_utf8_lossy(&done.stdout).into_owned());
    }
    Err(PlatformError::Os {
        call: program,
        message: String::from_utf8_lossy(&done.stderr).trim().to_owned(),
    })
}
