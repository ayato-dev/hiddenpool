//! The name of the operating system for bug reports.

/// For example `Windows, build 26300`.
#[must_use]
pub fn description() -> String {
    #[cfg(windows)]
    if let Some(build) = crate::sys::windows::desktop::windows_build() {
        return format!("Windows, build {build}");
    }
    std::env::consts::OS.to_owned()
}
