//! Local time.

use std::mem::MaybeUninit;

/// `None` for a moment the system cannot express.
pub fn utc_offset_ms(unix_ms: i64) -> Option<i64> {
    let seconds = unix_ms.div_euclid(1000);
    let mut local = MaybeUninit::<libc::tm>::uninit();
    // SAFETY: both pointers are valid for the call.
    let told = unsafe { libc::localtime_r(&raw const seconds, local.as_mut_ptr()) };
    if told.is_null() {
        return None;
    }
    // SAFETY: the system has filled the structure.
    Some(unsafe { local.assume_init() }.tm_gmtoff * 1000)
}
