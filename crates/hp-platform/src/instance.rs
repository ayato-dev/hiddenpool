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

/// First 16 hex characters of SHA-256 over `<SID>|<data root, lower case>`.
#[must_use]
pub fn instance_id(sid: &str, data_root: &Path) -> String {
    let path = data_root.to_string_lossy().to_lowercase();
    let digest = Sha256::digest(format!("{sid}|{path}").as_bytes());
    let mut head = [0u8; 8];
    head.copy_from_slice(&digest[..8]);
    format!("{:016x}", u64::from_be_bytes(head))
}

/// The SID of the current user; the second input of [`instance_id`].
#[cfg(windows)]
pub use crate::sys::windows::current_user_sid;
