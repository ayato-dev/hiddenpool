//! Thin wrappers over Win32. All `unsafe` of the workspace lives here.
#![allow(unsafe_code, reason = "FFI to the OS")]

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, Prefix};

use ::windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use ::windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use ::windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use ::windows::Win32::Storage::FileSystem::GetDriveTypeW;
use ::windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use ::windows::core::{PCWSTR, PWSTR};

use crate::PlatformError;

/// `DRIVE_REMOTE` from `fileapi.h`.
const DRIVE_REMOTE: u32 = 4;

pub(crate) fn os_error(call: &'static str, error: &::windows::core::Error) -> PlatformError {
    PlatformError::Os {
        call,
        message: error.to_string(),
    }
}

fn wide(text: &str) -> Vec<u16> {
    OsStr::new(text).encode_wide().chain(Some(0)).collect()
}

/// Whether the path is on a network drive. Paths without a drive letter report `false`; UNC
/// paths are recognised by the caller.
#[must_use]
pub fn drive_is_remote(path: &Path) -> bool {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    let letter = match prefix.kind() {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => letter,
        Prefix::UNC(..) | Prefix::VerbatimUNC(..) => return true,
        _ => return false,
    };
    let root = wide(&format!("{}:\\", char::from(letter)));
    // SAFETY: `root` is a NUL-terminated UTF-16 string that outlives the call.
    let kind = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) };
    kind == DRIVE_REMOTE
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful `OpenProcessToken` and is closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The user SID of the current process as `S-1-5-…`.
pub fn current_user_sid() -> Result<String, PlatformError> {
    let mut token = HANDLE::default();
    // SAFETY: the pseudo handle from `GetCurrentProcess` needs no closing and `token` is a
    // valid out pointer.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) }
        .map_err(|e| os_error("OpenProcessToken", &e))?;
    let token = Handle(token);

    let mut needed = 0u32;
    // SAFETY: a null buffer with length 0 asks only for the required size; the call is
    // expected to fail with ERROR_INSUFFICIENT_BUFFER, which is ignored.
    let _ = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &raw mut needed) };
    // u64 elements keep the buffer 8-byte aligned for TOKEN_USER.
    let mut buffer = vec![0u64; (needed as usize).div_ceil(8).max(1)];
    // SAFETY: `buffer` holds at least `needed` bytes and is aligned for TOKEN_USER.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            needed,
            &raw mut needed,
        )
    }
    .map_err(|e| os_error("GetTokenInformation", &e))?;

    // SAFETY: the call above filled the buffer with a TOKEN_USER whose SID pointer refers
    // into the same buffer.
    let sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let mut raw = PWSTR::null();
    // SAFETY: `sid` is a valid SID and `raw` is a valid out pointer.
    unsafe { ConvertSidToStringSidW(sid, &raw mut raw) }
        .map_err(|e| os_error("ConvertSidToStringSidW", &e))?;
    // SAFETY: on success `raw` points to a NUL-terminated string allocated by the OS.
    let text = unsafe { raw.to_string() };
    // SAFETY: the string was allocated with LocalAlloc and is freed exactly once.
    let _ = unsafe { LocalFree(Some(HLOCAL(raw.0.cast()))) };
    text.map_err(|e| PlatformError::Os {
        call: "ConvertSidToStringSidW",
        message: e.to_string(),
    })
}

pub mod wer {
    //! Windows Error Reporting settings (01 §11.3).

    use ::windows::Win32::System::ErrorReporting::{WER_FAULT_REPORTING_FLAG_NOHEAP, WerSetFlags};

    use super::os_error;
    use crate::PlatformError;

    /// Keeps the process heap, with keys and secrets, out of Windows crash reports.
    pub fn no_heap_in_reports() -> Result<(), PlatformError> {
        // SAFETY: plain call with a flag constant; affects only the calling process.
        unsafe { WerSetFlags(WER_FAULT_REPORTING_FLAG_NOHEAP) }
            .map_err(|e| os_error("WerSetFlags", &e))
    }
}

pub mod msgbox {
    //! A system message box for errors before any window exists.

    use ::windows::Win32::UI::WindowsAndMessaging::{
        MB_ICONERROR, MB_OK, MESSAGEBOX_STYLE, MessageBoxW,
    };
    use ::windows::core::PCWSTR;

    use super::wide;

    pub fn error(title: &str, text: &str) {
        let title = wide(title);
        let text = wide(text);
        // SAFETY: both strings are NUL-terminated and outlive the call; a null owner window
        // is allowed.
        let _ = unsafe {
            MessageBoxW(
                None,
                PCWSTR(text.as_ptr()),
                PCWSTR(title.as_ptr()),
                MESSAGEBOX_STYLE(MB_OK.0 | MB_ICONERROR.0),
            )
        };
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn local_drive_is_not_remote() {
        let dir = std::env::temp_dir();
        assert!(!drive_is_remote(&dir));
    }

    #[test]
    fn unc_path_is_remote_and_relative_is_not() {
        assert!(drive_is_remote(Path::new(r"\\server\share\x")));
        assert!(!drive_is_remote(Path::new("relative")));
    }

    #[test]
    fn sid_is_converted_and_freed() {
        assert!(current_user_sid().is_ok_and(|s| s.starts_with("S-1-5-")));
    }
}
