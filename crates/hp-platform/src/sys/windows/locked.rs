//! Memory Windows does not write into its page file.

use std::ffi::c_void;
use std::ops::{Deref, DerefMut};
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::ptr::NonNull;
use std::sync::Mutex;

use ::windows::Win32::Foundation::{HANDLE, LUID};
use ::windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_INC_WORKING_SET_NAME,
    SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
};
use ::windows::Win32::System::Memory::{
    MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, QUOTA_LIMITS_HARDWS_MAX_DISABLE,
    QUOTA_LIMITS_HARDWS_MIN_ENABLE, SetProcessWorkingSetSizeEx, VirtualAlloc, VirtualFree,
    VirtualLock,
};
use ::windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use ::windows::core::PCWSTR;

use super::os_error;
use crate::PlatformError;
use crate::sync::lock;

/// What a process keeps in memory beside these pieces: its stacks, its code and whatever it has
/// taken in the usual way.
const REST: usize = 64 * 1024 * 1024;

/// How much of this process is locked, and whether somebody has been told that it is not all of it.
struct Total {
    bytes: usize,
    is_told: bool,
}

static TOTAL: Mutex<Option<Total>> = Mutex::new(None);

/// A piece of such memory, full of zeros at first.
#[derive(Debug)]
pub struct Locked {
    start: NonNull<u8>,
    size: usize,
}

// SAFETY: the memory belongs to this value alone and to no thread.
unsafe impl Send for Locked {}
// SAFETY: as above; behind a shared reference it is only read.
unsafe impl Sync for Locked {}

impl Locked {
    /// `None`: the computer has none to give. Where Windows does not let it be locked, it is as
    /// good as any other, and the log tells so once.
    #[must_use]
    pub fn new(size: usize) -> Option<Self> {
        // SAFETY: the call takes plain values and gives new memory.
        let start = unsafe { VirtualAlloc(None, size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) };
        let piece = Self {
            start: NonNull::new(start.cast())?,
            size,
        };
        let mut total = lock(&TOTAL);
        let total = total.get_or_insert_with(|| {
            if let Err(error) = take_right() {
                tracing::warn!(%error, "nobody may lock more memory than a little");
            }
            Total {
                bytes: 0,
                is_told: false,
            }
        });
        total.bytes += size;
        let locked = stay_in_memory(total.bytes).and_then(|()| {
            // SAFETY: the piece has just been made, and it is as long as this.
            let locked = unsafe { VirtualLock(piece.address(), size) };
            locked.map_err(|e| os_error("VirtualLock", &e))
        });
        if let Err(error) = locked
            && !std::mem::replace(&mut total.is_told, true)
        {
            tracing::warn!(%error, "Windows may write some of the memory into its page file");
        }
        Some(piece)
    }

    /// How much this process has in all of them.
    #[must_use]
    pub fn total() -> usize {
        lock(&TOTAL).as_ref().map_or(0, |total| total.bytes)
    }

    fn address(&self) -> *mut c_void {
        self.start.as_ptr().cast()
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        // SAFETY: the piece came from `VirtualAlloc` and nobody uses it any more. It is unlocked
        // with that.
        if let Err(error) = unsafe { VirtualFree(self.address(), 0, MEM_RELEASE) } {
            tracing::warn!(%error, "memory is not given back");
        }
        if let Some(total) = &mut *lock(&TOTAL) {
            total.bytes -= self.size;
            // Whoever has more than is needed takes it from the others.
            let _ = stay_in_memory(total.bytes);
        }
    }
}

impl Deref for Locked {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        // SAFETY: the memory is as long as this, Windows has filled it with zeros, and it lives as
        // long as the value.
        unsafe { std::slice::from_raw_parts(self.start.as_ptr(), self.size) }
    }
}

impl DerefMut for Locked {
    fn deref_mut(&mut self) -> &mut [u8] {
        // SAFETY: as above, and nobody else has a reference.
        unsafe { std::slice::from_raw_parts_mut(self.start.as_ptr(), self.size) }
    }
}

/// Lets this process have so many `locked` bytes, and keeps the rest of it in memory as well: names
/// of files are there.
fn stay_in_memory(locked: usize) -> Result<(), PlatformError> {
    let least = locked + REST;
    let how = QUOTA_LIMITS_HARDWS_MIN_ENABLE | QUOTA_LIMITS_HARDWS_MAX_DISABLE;
    // SAFETY: the pseudo handle needs no closing, and the call takes plain values.
    unsafe { SetProcessWorkingSetSizeEx(GetCurrentProcess(), least, least + REST, how) }
        .map_err(|e| os_error("SetProcessWorkingSetSizeEx", &e))
}

/// Every person has the right to keep more in memory, and a program has to ask for it.
fn take_right() -> Result<(), PlatformError> {
    let mut token = HANDLE::default();
    // SAFETY: the pseudo handle needs no closing, and `token` is writable.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &raw mut token) }
        .map_err(|e| os_error("OpenProcessToken", &e))?;
    // SAFETY: the handle was just opened and has no other owner.
    let token = unsafe { OwnedHandle::from_raw_handle(token.0) };
    let mut right = LUID::default();
    // SAFETY: the name is a constant, and `right` is writable.
    unsafe { LookupPrivilegeValueW(PCWSTR::null(), SE_INC_WORKING_SET_NAME, &raw mut right) }
        .map_err(|e| os_error("LookupPrivilegeValueW", &e))?;
    let wanted = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: right,
            Attributes: SE_PRIVILEGE_ENABLED,
        }],
    };
    let token = HANDLE(token.as_raw_handle());
    // SAFETY: the structure tells of one right and outlives the call.
    unsafe { AdjustTokenPrivileges(token, false, Some(&raw const wanted), 0, None, None) }
        .map_err(|e| os_error("AdjustTokenPrivileges", &e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_is_empty_and_keeps_what_is_written() {
        const SIZE: usize = 1024 * 1024;
        let mut pieces: Vec<_> = (0..40).map(|_| Locked::new(SIZE).unwrap()).collect();
        for (number, piece) in pieces.iter_mut().enumerate() {
            assert!(piece.len() == SIZE && piece.iter().all(|byte| *byte == 0));
            piece.fill(u8::try_from(number).unwrap());
        }
        assert!(pieces[7].iter().all(|byte| *byte == 7));
        // On the machines of the tests everybody may do that.
        assert!(!lock(&TOTAL).as_ref().unwrap().is_told);
        assert_eq!(Locked::total(), 40 * SIZE);
        drop(pieces);
        assert_eq!(Locked::total(), 0);
    }
}
