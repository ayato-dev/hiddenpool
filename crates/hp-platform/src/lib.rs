//! Operating-system boundary: data roots, instance lock, protected named pipes. The only crate
//! that may contain `unsafe` (every block carries a `// SAFETY:` comment and a test).

mod error;
pub mod instance;
pub mod paths;
#[cfg(windows)]
pub mod pipe;
#[cfg(windows)]
pub mod sys;

pub use error::PlatformError;
#[cfg(windows)]
pub use sys::windows::{msgbox, wer};
