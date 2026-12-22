//! The place where the system keeps the secrets of a person: the Credential Manager of Windows.

use hp_domain::Secret;

use crate::PlatformError;

/// Keeps short secrets under their names. Tests have one of their own.
pub trait Keychain: Send + Sync + std::fmt::Debug {
    /// `None` when there is nothing under this name.
    fn read(&self, name: &str) -> Result<Option<Secret<Vec<u8>>>, PlatformError>;
    fn write(&self, name: &str, secret: &Secret<Vec<u8>>) -> Result<(), PlatformError>;
    /// Removing what is not there is fine.
    fn remove(&self, name: &str) -> Result<(), PlatformError>;
}

/// The one of the system.
#[cfg(windows)]
#[derive(Debug, Clone, Copy)]
pub struct SystemKeychain;

#[cfg(windows)]
impl Keychain for SystemKeychain {
    fn read(&self, name: &str) -> Result<Option<Secret<Vec<u8>>>, PlatformError> {
        crate::sys::windows::credentials::read(name)
    }

    fn write(&self, name: &str, secret: &Secret<Vec<u8>>) -> Result<(), PlatformError> {
        crate::sys::windows::credentials::write(name, secret)
    }

    fn remove(&self, name: &str) -> Result<(), PlatformError> {
        crate::sys::windows::credentials::remove(name)
    }
}
