//! What the program asks the operating system about itself and about the computer.

use std::collections::BTreeSet;

use hp_domain::identity::{Computer, Os, OsFamily};

use crate::sys::system;
#[cfg(windows)]
use crate::{PlatformError, volume::Space};

/// The first build of Windows 11.
#[cfg(windows)]
const WINDOWS_11: u32 = 22000;

/// For example `Windows, build 26100` or `macOS 26.1, build 25B78`.
#[must_use]
pub fn description() -> String {
    #[cfg(windows)]
    if let Some(build) = system::desktop::windows_build() {
        return format!("Windows, build {build}");
    }
    #[cfg(target_os = "macos")]
    if let Some((version, build)) = system::computer::version() {
        return format!("macOS {version}, build {build}");
    }
    std::env::consts::OS.to_owned()
}

/// How far the clock on the wall was, or will be, ahead of UTC at `unix_ms`. Daylight saving
/// time makes it differ within a year. Zero when the system does not say.
#[must_use]
pub fn utc_offset_ms(unix_ms: i64) -> i64 {
    system::clock::utc_offset_ms(unix_ms).unwrap_or(0)
}

/// Bytes this person may still write to the disk of `path`, which need not exist yet.
#[must_use]
pub fn free_space(path: &std::path::Path) -> Option<u64> {
    let existing = path.ancestors().find(|path| path.is_dir())?;
    known("the free space", system::free_space(existing))
}

/// How large the disk of the `folder` is for this person. The folder must exist.
#[cfg(windows)]
pub fn space(folder: &std::path::Path) -> Result<Space, PlatformError> {
    system::space(folder)
}

/// The memory of the computer, and what nobody needs of it now.
#[cfg(windows)]
pub fn memory() -> Result<Space, PlatformError> {
    system::computer::memory().map_err(|e| system::os_error("GlobalMemoryStatusEx", &e))
}

/// Reads this computer for a fingerprint. Takes some milliseconds: there may be a thousand
/// fonts.
#[must_use]
pub fn computer() -> Computer {
    let cores = std::thread::available_parallelism()
        .ok()
        .and_then(|cores| u16::try_from(cores.get()).ok())
        .unwrap_or(1);
    let (os, memory_gb, fonts, time_zone) = of_this_system();
    Computer {
        os,
        cores,
        memory_gb,
        monitor: system::computer::main_monitor(),
        fonts,
        language: system::desktop::ui_language(),
        time_zone,
    }
}

type Known = (Os, Option<u16>, BTreeSet<String>, Option<String>);

#[cfg(windows)]
fn of_this_system() -> Known {
    use system::computer;

    let build = system::desktop::windows_build().and_then(|build| build.parse::<u32>().ok());
    let version = match build {
        Some(build) if build < WINDOWS_11 => "10",
        _ => "11",
    };
    let os = Os {
        family: OsFamily::Windows,
        version: version.to_owned(),
    };
    (
        os,
        known("the memory", computer::memory_gb()),
        known("the fonts", computer::font_families()).unwrap_or_default(),
        known("the time zone", computer::time_zone()),
    )
}

#[cfg(target_os = "macos")]
fn of_this_system() -> Known {
    use system::computer;

    let os = Os {
        family: OsFamily::Macos,
        version: computer::version().map_or_else(String::new, |(version, _)| version),
    };
    (
        os,
        computer::memory_gb(),
        computer::font_families(),
        Some(computer::time_zone()),
    )
}

fn known<T, E: std::fmt::Display>(what: &str, read: Result<T, E>) -> Option<T> {
    read.inspect_err(|e| tracing::warn!(error = %e, "cannot read {what} of this computer"))
        .ok()
}

/// The proxy the system tells every program to use, written as Windows does it: `host:port`, or
/// `https=host:port;socks=host:port`. `None`: there is none.
#[must_use]
pub fn system_proxy() -> Option<String> {
    known("the proxy", system::system_proxy()).flatten()
}

/// A text for a program that knows nothing of Unicode, in the letters this system uses for
/// such programs. `None`: they do not have all the letters of the text.
#[must_use]
pub fn for_old_programs(text: &str) -> Option<Vec<u8>> {
    system::for_old_programs(text)
}
