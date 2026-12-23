//! What the systems do in their own ways. `system` is the one this program is built for.

#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(windows)]
pub mod windows;

#[cfg(target_os = "macos")]
pub(crate) use macos as system;
#[cfg(windows)]
pub(crate) use windows as system;
