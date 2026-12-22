//! Bytes bound to the person who is signed in to Windows (DPAPI). Nobody else can read them, on
//! this computer or on another.

use zeroize::Zeroizing;

use crate::PlatformError;

/// Whoever is signed in now can [`free`] it later.
pub fn bind(secret: &[u8]) -> Result<Vec<u8>, PlatformError> {
    crate::sys::windows::dpapi::protect(secret)
}

/// Fails for what somebody else has bound.
pub fn free(bound: &[u8]) -> Result<Zeroizing<Vec<u8>>, PlatformError> {
    crate::sys::windows::dpapi::unprotect(bound)
}
