//! Packages of extensions (05): whether they may be trusted, what they say of themselves, and
//! how they get into the folder of a profile. No network here; all of it is work with the disk
//! or with bytes.

mod archive;
pub mod catalogue;
mod crx;
mod install;
mod manifest;
mod package;
#[cfg(any(test, feature = "test-support"))]
#[allow(clippy::unwrap_used, reason = "a broken helper must fail its test")]
pub mod sample;
mod second;
pub mod store;

pub use crx::{ChromeId, Crx};
pub use install::{
    Foreign, Installed, foreign_with_proxy, forget_data, has_files, install, put_by_hand,
};
pub use package::{Asked, Files, Prepared, UNPACKED, XPI, is_picture, prepare};
