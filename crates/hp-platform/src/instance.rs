//! One instance per data root (08 §1.5).

use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::PlatformError;

/// Holds `instance.lock` for as long as it lives; the OS drops the lock on process death.
#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
}

impl InstanceLock {
    /// `None` when another process already holds the lock.
    pub fn try_acquire(data_root: &Path) -> Result<Option<Self>, PlatformError> {
        std::fs::create_dir_all(data_root)?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(data_root.join("instance.lock"))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self { _file: file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e.into()),
        }
    }
}

/// Whether a program works with the data in this folder now.
#[must_use]
pub fn is_in_use(data_root: &Path) -> bool {
    data_root.is_dir() && matches!(InstanceLock::try_acquire(data_root), Ok(None))
}

/// First 16 hex characters of SHA-256 over `<user>|<data root, lower case>`.
#[must_use]
pub fn instance_id(user: &str, data_root: &Path) -> String {
    let path = data_root.to_string_lossy().to_lowercase();
    short_hash(&format!("{user}|{path}"))
}

pub(crate) fn short_hash(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    let mut head = [0u8; 8];
    head.copy_from_slice(&digest[..8]);
    format!("{:016x}", u64::from_be_bytes(head))
}

/// Who this program works for: a SID on Windows, a number on a Mac. The first input of
/// [`instance_id`].
pub fn current_user_id() -> Result<String, PlatformError> {
    crate::sys::system::current_user_id()
}
