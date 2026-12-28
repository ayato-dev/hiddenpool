//! The place where the system keeps the secrets of a person: the Credential Manager of Windows,
//! the login keychain of a Mac.

use hp_domain::Secret;

use crate::PlatformError;
#[cfg(target_os = "macos")]
use crate::sys::macos::keychain as sys;
#[cfg(windows)]
use crate::sys::windows::credentials as sys;

/// Keeps short secrets under their names. Tests have one of their own.
pub trait Keychain: Send + Sync + std::fmt::Debug {
    /// `None` when there is nothing under this name.
    fn read(&self, name: &str) -> Result<Option<Secret<Vec<u8>>>, PlatformError>;
    fn write(&self, name: &str, secret: &Secret<Vec<u8>>) -> Result<(), PlatformError>;
    /// Of everything whose name begins so.
    fn names(&self, beginning: &str) -> Result<Vec<String>, PlatformError>;
    /// Removing what is not there is fine.
    fn remove(&self, name: &str) -> Result<(), PlatformError>;
}

/// The one of the system.
#[derive(Debug, Clone, Copy)]
pub struct SystemKeychain;

impl Keychain for SystemKeychain {
    fn read(&self, name: &str) -> Result<Option<Secret<Vec<u8>>>, PlatformError> {
        sys::read(name)
    }

    fn write(&self, name: &str, secret: &Secret<Vec<u8>>) -> Result<(), PlatformError> {
        sys::write(name, secret)
    }

    fn names(&self, beginning: &str) -> Result<Vec<String>, PlatformError> {
        sys::names(beginning)
    }

    fn remove(&self, name: &str) -> Result<(), PlatformError> {
        sys::remove(name)
    }
}
