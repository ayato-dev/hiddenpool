//! What the program asks the operating system about itself and about the computer.

#[cfg(not(windows))]
use std::collections::BTreeSet;

use hp_domain::identity::{Computer, Os, OsFamily};

/// The first build of Windows 11.
#[cfg(windows)]
const WINDOWS_11: u32 = 22000;

/// For example `Windows, build 26300`.
#[must_use]
pub fn description() -> String {
    #[cfg(windows)]
    if let Some(build) = crate::sys::windows::desktop::windows_build() {
        return format!("Windows, build {build}");
    }
    std::env::consts::OS.to_owned()
}

/// How far the clock on the wall was, or will be, ahead of UTC at `unix_ms`. Daylight saving
/// time makes it differ within a year. Zero when the system does not say.
#[must_use]
pub fn utc_offset_ms(unix_ms: i64) -> i64 {
    #[cfg(windows)]
    if let Some(offset) = crate::sys::windows::clock::utc_offset_ms(unix_ms) {
        return offset;
    }
    #[cfg(not(windows))]
    let _ = unix_ms;
    0
}

/// Bytes this person may still write to the disk of `path`, which need not exist yet.
#[must_use]
pub fn free_space(path: &std::path::Path) -> Option<u64> {
    let existing = path.ancestors().find(|path| path.is_dir())?;
    #[cfg(windows)]
    return crate::sys::windows::free_space(existing)
        .inspect_err(|e| tracing::warn!(error = %e, "cannot read the free space"))
        .ok();
    #[cfg(not(windows))]
    None
}

/// Reads this computer for a fingerprint. Takes some milliseconds: there may be a thousand
/// fonts.
#[must_use]
pub fn computer() -> Computer {
    let cores = std::thread::available_parallelism()
        .ok()
        .and_then(|cores| u16::try_from(cores.get()).ok())
        .unwrap_or(1);
    #[cfg(windows)]
    {
        use crate::sys::windows::{computer, desktop};

        let build = desktop::windows_build().and_then(|build| build.parse::<u32>().ok());
        let version = match build {
            Some(build) if build < WINDOWS_11 => "10",
            _ => "11",
        };
        Computer {
            os: Os {
                family: OsFamily::Windows,
                version: version.to_owned(),
            },
            cores,
            memory_gb: known("the memory", computer::memory_gb()),
            monitor: computer::main_monitor(),
            fonts: known("the fonts", computer::font_families()).unwrap_or_default(),
            language: desktop::ui_language(),
            time_zone: known("the time zone", computer::time_zone()),
        }
    }
    #[cfg(not(windows))]
    Computer {
        os: Os {
            family: if cfg!(target_os = "macos") {
                OsFamily::Macos
            } else {
                OsFamily::Linux
            },
            version: String::new(),
        },
        cores,
        memory_gb: None,
        monitor: None,
        fonts: BTreeSet::new(),
        language: None,
        time_zone: None,
    }
}

#[cfg(windows)]
fn known<T>(what: &str, read: ::windows::core::Result<T>) -> Option<T> {
    read.inspect_err(|e| tracing::warn!(error = %e, "cannot read {what} of this computer"))
        .ok()
}

/// The proxy Windows tells every program to use, as it is written in the settings. `None`: there
/// is none.
#[must_use]
pub fn system_proxy() -> Option<String> {
    crate::sys::windows::system_proxy()
        .inspect_err(|e| tracing::warn!(error = %e, "cannot read the proxy of Windows"))
        .ok()
        .flatten()
}

/// A text for a program that knows nothing of Unicode, in the letters this Windows uses for
/// such programs. `None`: they do not have all the letters of the text.
#[must_use]
pub fn for_old_programs(text: &str) -> Option<Vec<u8>> {
    crate::sys::windows::for_old_programs(text)
}
