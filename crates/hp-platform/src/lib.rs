//! Operating-system boundary: data roots, instance lock, protected named pipes. The only crate
//! that may contain `unsafe` (every block carries a `// SAFETY:` comment and a test).

pub mod autostart;
#[cfg(windows)]
pub mod bound;
mod error;
pub mod instance;
pub mod keychain;
pub mod mapped;
pub mod net;
pub mod os;
pub mod paths;
#[cfg(windows)]
pub mod pipe;
#[cfg(windows)]
pub mod process;
#[cfg(windows)]
pub mod sys;
#[cfg(feature = "test-support")]
pub mod test_support;

pub use error::PlatformError;
#[cfg(windows)]
pub use sys::windows::{desktop, msgbox, wer};
