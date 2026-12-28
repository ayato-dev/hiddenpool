//! A folder whose files are only in memory. Windows has no such folders of its own: this process
//! keeps the files, and the driver WinFsp shows them to everybody else.
//!
//! The folder lives as long as somebody has something in it open. So it needs nobody to look after
//! it: it outlives `HiddenPool`, stays as long as the browser and goes a little after both.

mod disk;
mod pages;
#[cfg(windows)]
mod process;
mod tree;

pub use disk::{Disk, Opening};
pub use pages::{Memory, PAGE, PIECE};
#[cfg(windows)]
pub use process::{PATIENCE, keep};
