//! Local time.

use ::windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use ::windows::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
};

/// Milliseconds from 1601, where `FILETIME` starts, to 1970.
const EPOCH_GAP_MS: i64 = 11_644_473_600_000;
/// A `FILETIME` counts steps of 100 ns.
const STEPS_PER_MS: i64 = 10_000;

/// `None` for a moment Windows cannot express.
pub fn utc_offset_ms(unix_ms: i64) -> Option<i64> {
    let steps = u64::try_from(
        unix_ms
            .checked_add(EPOCH_GAP_MS)?
            .checked_mul(STEPS_PER_MS)?,
    )
    .ok()?;
    let utc = FILETIME {
        dwLowDateTime: u32::try_from(steps & 0xffff_ffff).ok()?,
        dwHighDateTime: u32::try_from(steps >> 32).ok()?,
    };
    let mut utc_fields = SYSTEMTIME::default();
    // SAFETY: both pointers are valid for the call.
    unsafe { FileTimeToSystemTime(&raw const utc, &raw mut utc_fields) }.ok()?;
    let mut local_fields = SYSTEMTIME::default();
    // SAFETY: without a time zone the call uses the one of the system; the pointers are valid.
    unsafe { SystemTimeToTzSpecificLocalTime(None, &raw const utc_fields, &raw mut local_fields) }
        .ok()?;
    let mut local = FILETIME::default();
    // SAFETY: both pointers are valid for the call.
    unsafe { SystemTimeToFileTime(&raw const local_fields, &raw mut local) }.ok()?;
    let local = (i64::from(local.dwHighDateTime) << 32) | i64::from(local.dwLowDateTime);
    Some(local / STEPS_PER_MS - EPOCH_GAP_MS - unix_ms)
}
