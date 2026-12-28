//! Operating-system boundary: data roots, instance lock, protected channels, processes, secrets.
//! The only crate that may contain `unsafe` (every block carries a `// SAFETY:` comment and a
//! test).

pub mod autostart;
#[cfg(windows)]
pub mod bound;
pub mod digits;
mod error;
pub mod files;
pub mod held;
pub mod installed;
pub mod instance;
pub mod keychain;
pub mod mapped;
pub mod memory;
pub mod net;
pub mod os;
pub mod paths;
pub mod pipe;
pub mod private;
pub mod process;
pub mod sync;
pub mod sys;
#[cfg(feature = "test-support")]
pub mod test_support;
pub mod traces;
pub mod volume;

pub use error::PlatformError;
#[cfg(target_os = "macos")]
pub use sys::macos::{bundle, desktop, dumps, event_loop, msgbox};
#[cfg(windows)]
pub use sys::windows::{desktop, dumps, msgbox, taskbar};
