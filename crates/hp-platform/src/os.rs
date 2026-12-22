//! What the program asks the operating system about itself: its name and its clock.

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
