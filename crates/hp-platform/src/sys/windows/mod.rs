//! Thin wrappers over Win32. All `unsafe` of the workspace lives in this crate.
#![allow(unsafe_code, reason = "FFI to the OS")]

pub mod access;
pub mod autostart;
pub mod browsers;
pub mod clock;
pub mod computer;
pub mod credentials;
pub mod desktop;
pub(crate) mod dpapi;
#[cfg(feature = "test-support")]
pub mod fake_window;
pub mod locked;
pub mod pipe;
pub mod process;
pub mod ram;
pub(crate) mod registry;
pub mod start;
pub mod taskbar;
pub mod winfsp;

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::{Component, Path, Prefix};

use ::windows::Win32::Foundation::{HANDLE, HLOCAL, LocalFree, WIN32_ERROR};
use ::windows::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertSidToStringSidW,
    ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, GetSecurityInfo,
    SDDL_REVISION_1, SE_FILE_OBJECT, SE_KERNEL_OBJECT, SetNamedSecurityInfoW,
};
use ::windows::Win32::Security::{
    DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetSecurityDescriptorOwner,
    GetTokenInformation, OBJECT_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
    TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use ::windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW};
use ::windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use ::windows::core::{BOOL, PCWSTR, PWSTR};

use crate::PlatformError;
use crate::volume::Space;

/// `DRIVE_REMOTE` from `fileapi.h`.
const DRIVE_REMOTE: u32 = 4;

pub(crate) fn os_error(call: &'static str, error: &::windows::core::Error) -> PlatformError {
    PlatformError::Os {
        call,
        message: error.to_string(),
    }
}

/// `folder` must exist.
pub fn free_space(folder: &Path) -> Result<u64, PlatformError> {
    Ok(space(folder)?.free)
}

/// How large the disk of the `folder` is for this person. The folder must exist.
pub fn space(folder: &Path) -> Result<Space, PlatformError> {
    let folder = wide_os(folder.as_os_str());
    let Space {
        mut whole,
        mut free,
    } = Space::default();
    // SAFETY: the path is NUL-terminated and outlives the call; both numbers are writable.
    unsafe {
        GetDiskFreeSpaceExW(
            PCWSTR(folder.as_ptr()),
            Some(&raw mut free),
            Some(&raw mut whole),
            None,
        )
    }
    .map_err(|e| os_error("GetDiskFreeSpaceExW", &e))?;
    Ok(Space { whole, free })
}

fn wide(text: &str) -> Vec<u16> {
    wide_os(OsStr::new(text))
}

fn wide_os(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(Some(0)).collect()
}

/// Windows runs a program from wherever it is.
#[must_use]
pub fn is_not_moved(_folder: &Path) -> bool {
    false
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

/// The user SID of the current process as `S-1-5-…`.
pub fn current_user_id() -> Result<String, PlatformError> {
    let mut token = HANDLE::default();
    // SAFETY: the pseudo handle from `GetCurrentProcess` needs no closing and `token` is a
    // valid out pointer.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) }
        .map_err(|e| os_error("OpenProcessToken", &e))?;
    // SAFETY: the handle was just opened and has no other owner.
    let token = unsafe { OwnedHandle::from_raw_handle(token.0) };
    let handle = HANDLE(token.as_raw_handle());

    let mut needed = 0u32;
    // SAFETY: a null buffer with length 0 asks only for the required size; the call is
    // expected to fail with ERROR_INSUFFICIENT_BUFFER, which is ignored.
    let _ = unsafe { GetTokenInformation(handle, TokenUser, None, 0, &raw mut needed) };
    // u64 elements keep the buffer 8-byte aligned for TOKEN_USER.
    let mut buffer = vec![0u64; (needed as usize).div_ceil(8).max(1)];
    // SAFETY: `buffer` holds at least `needed` bytes and is aligned for TOKEN_USER.
    unsafe {
        GetTokenInformation(
            handle,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            needed,
            &raw mut needed,
        )
    }
    .map_err(|e| os_error("GetTokenInformation", &e))?;

    // SAFETY: the call above filled the buffer with a TOKEN_USER whose SID pointer refers
    // into the same buffer.
    sid_text(unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid })
}

/// `S-1-5-…`, never shortened. The caller vouches that `sid` is a live SID.
fn sid_text(sid: PSID) -> Result<String, PlatformError> {
    let mut raw = PWSTR::null();
    // SAFETY: `sid` is a valid SID and `raw` is a valid out pointer.
    unsafe { ConvertSidToStringSidW(sid, &raw mut raw) }
        .map_err(|e| os_error("ConvertSidToStringSidW", &e))?;
    // SAFETY: the call succeeded.
    unsafe { taken_text("ConvertSidToStringSidW", raw) }
}

/// Copies and frees what the `call` has written.
///
/// # Safety
///
/// `raw` is a NUL-terminated string allocated with `LocalAlloc`, and nobody uses it afterwards.
unsafe fn taken_text(call: &'static str, raw: PWSTR) -> Result<String, PlatformError> {
    // SAFETY: the caller vouches for the string.
    let text = unsafe { raw.to_string() };
    // SAFETY: the string was allocated with LocalAlloc and is freed exactly once.
    let _ = unsafe { LocalFree(Some(HLOCAL(raw.0.cast()))) };
    text.map_err(|e| PlatformError::Os {
        call,
        message: e.to_string(),
    })
}

/// For the calls that answer with a number instead of leaving one behind.
fn done(call: &'static str, status: WIN32_ERROR) -> Result<(), PlatformError> {
    status.ok().map_err(|e| os_error(call, &e))
}

/// Who something belongs to, and who may use it.
const TOLD: OBJECT_SECURITY_INFORMATION =
    OBJECT_SECURITY_INFORMATION(OWNER_SECURITY_INFORMATION.0 | DACL_SECURITY_INFORMATION.0);

/// A security descriptor allocated by the OS, freed on drop.
#[derive(Debug)]
pub(crate) struct SecurityDescriptor(PSECURITY_DESCRIPTOR);

// SAFETY: the descriptor is plain memory owned by this value and never mutated after creation.
unsafe impl Send for SecurityDescriptor {}

impl SecurityDescriptor {
    /// Parses an SDDL string such as `O:<SID>D:P(A;;GA;;;<SID>)`.
    pub(crate) fn from_sddl(sddl: &str) -> Result<Self, PlatformError> {
        let text = wide(sddl);
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: `text` is NUL-terminated and outlives the call; `descriptor` is a valid out
        // pointer.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(text.as_ptr()),
                SDDL_REVISION_1,
                &raw mut descriptor,
                None,
            )
        }
        .map_err(|e| os_error("ConvertStringSecurityDescriptorToSecurityDescriptorW", &e))?;
        Ok(Self(descriptor))
    }

    /// Attributes that borrow this descriptor; they must not outlive `self`.
    pub(crate) fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).unwrap_or(0),
            lpSecurityDescriptor: self.0.0,
            bInheritHandle: false.into(),
        }
    }

    /// That of a kernel object: who it belongs to and who may use it.
    pub(crate) fn of_object(
        handle: std::os::windows::io::RawHandle,
    ) -> Result<Self, PlatformError> {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: `handle` is a live kernel handle owned by the caller; the out pointer is valid.
        let status = unsafe {
            GetSecurityInfo(
                HANDLE(handle),
                SE_KERNEL_OBJECT,
                TOLD,
                None,
                None,
                None,
                None,
                Some(&raw mut descriptor),
            )
        };
        done("GetSecurityInfo", status)?;
        Ok(Self(descriptor))
    }

    /// That of a folder or a file.
    pub(crate) fn of_folder(path: &Path) -> Result<Self, PlatformError> {
        let path = wide_os(path.as_os_str());
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the path is NUL-terminated and outlives the call; the out pointer is valid.
        let status = unsafe {
            GetNamedSecurityInfoW(
                PCWSTR(path.as_ptr()),
                SE_FILE_OBJECT,
                TOLD,
                None,
                None,
                None,
                None,
                &raw mut descriptor,
            )
        };
        done("GetNamedSecurityInfoW", status)?;
        Ok(Self(descriptor))
    }

    /// The folder has this owner from now on, and nobody but those this one lets in gets into it, nor
    /// to what is in it and has no rights of its own. Windows begins with that and ends with the
    /// folder, so it is open until everything is done.
    pub(crate) fn give_to(&self, folder: &Path) -> Result<(), PlatformError> {
        let folder = wide_os(folder.as_os_str());
        let (mut is_there, mut is_default) = (BOOL::default(), BOOL::default());
        let mut rights = std::ptr::null_mut();
        // SAFETY: the descriptor is alive, and all out pointers are valid.
        unsafe {
            GetSecurityDescriptorDacl(
                self.0,
                &raw mut is_there,
                &raw mut rights,
                &raw mut is_default,
            )
        }
        .map_err(|e| os_error("GetSecurityDescriptorDacl", &e))?;
        let owner = self.owner_sid()?;
        let change = |what, owner, rights| {
            // SAFETY: the path is NUL-terminated; the owner and the rights lie inside the descriptor.
            // All of them outlive the call.
            let status = unsafe {
                SetNamedSecurityInfoW(
                    PCWSTR(folder.as_ptr()),
                    SE_FILE_OBJECT,
                    what,
                    owner,
                    None,
                    rights,
                    None,
                )
            };
            done("SetNamedSecurityInfoW", status)
        };
        let closed = DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION;
        change(closed, None, Some(rights.cast_const()))?;
        // Only the rights from above may allow this.
        change(OWNER_SECURITY_INFORMATION, Some(owner), None)
    }

    /// Lies inside the descriptor.
    fn owner_sid(&self) -> Result<PSID, PlatformError> {
        let (mut sid, mut is_default) = (PSID::default(), BOOL::default());
        // SAFETY: the descriptor is alive, and both out pointers are valid.
        unsafe { GetSecurityDescriptorOwner(self.0, &raw mut sid, &raw mut is_default) }
            .map_err(|e| os_error("GetSecurityDescriptorOwner", &e))?;
        Ok(sid)
    }

    /// The SID of the owner in full. The text of a whole descriptor would shorten those Windows
    /// has a word for, such as `LA` for the built-in administrator.
    pub(crate) fn owner(&self) -> Result<String, PlatformError> {
        sid_text(self.owner_sid()?)
    }

    /// `O:<SID>D:<rights>`, with the short words Windows has for some of them.
    pub(crate) fn to_sddl(&self) -> Result<String, PlatformError> {
        const CALL: &str = "ConvertSecurityDescriptorToStringSecurityDescriptorW";
        let mut raw = PWSTR::null();
        // SAFETY: the descriptor is alive; `raw` is a valid out pointer.
        unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                self.0,
                SDDL_REVISION_1,
                TOLD,
                &raw mut raw,
                None,
            )
        }
        .map_err(|e| os_error(CALL, &e))?;
        // SAFETY: the call succeeded.
        unsafe { taken_text(CALL, raw) }
    }
}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        // SAFETY: the descriptor was allocated with LocalAlloc by the conversion call.
        let _ = unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

pub mod dumps {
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
    //! A system message box for errors and questions before any window exists.

    use ::windows::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_ICONERROR, MB_ICONWARNING, MB_OK, MB_YESNO, MESSAGEBOX_RESULT, MESSAGEBOX_STYLE,
        MessageBoxW,
    };
    use ::windows::core::PCWSTR;

    use super::wide;

    pub(super) const STYLE: u32 = MB_OK.0 | MB_ICONERROR.0;
    pub(super) const QUESTION: u32 = MB_YESNO.0 | MB_ICONWARNING.0;

    /// Modal: a test cannot run this call without a person (or a UI driver) to close the
    /// window. The strings it hands to Windows and the style are covered by the tests below;
    /// the call itself is checked by hand.
    pub fn error(title: &str, text: &str) {
        show(title, text, STYLE);
    }

    /// Whether the person says yes. Windows has words of its own for the buttons.
    pub fn ask(title: &str, text: &str, _words: [&str; 2]) -> bool {
        show(title, text, QUESTION) == IDYES
    }

    fn show(title: &str, text: &str, style: u32) -> MESSAGEBOX_RESULT {
        let title = wide(title);
        let text = wide(text);
        // SAFETY: both strings are NUL-terminated and outlive the call; a null owner window
        // is allowed.
        unsafe {
            MessageBoxW(
                None,
                PCWSTR(text.as_ptr()),
                PCWSTR(title.as_ptr()),
                MESSAGEBOX_STYLE(style),
            )
        }
    }
}

/// See [`crate::os::system_proxy`].
pub fn system_proxy() -> Result<Option<String>, PlatformError> {
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
    let is_on = registry::read_number(registry::Hive::CurrentUser, KEY, "ProxyEnable")?;
    if is_on.unwrap_or(0) == 0 {
        return Ok(None);
    }
    registry::read_string(registry::Hive::CurrentUser, KEY, "ProxyServer")
}

/// See [`crate::os::for_old_programs`].
pub fn for_old_programs(text: &str) -> Option<Vec<u8>> {
    use ::windows::Win32::Globalization::{
        CP_ACP, CP_UTF8, GetACP, WC_NO_BEST_FIT_CHARS, WideCharToMultiByte,
    };
    use ::windows::core::BOOL;

    // SAFETY: takes nothing and only answers.
    if text.is_ascii() || unsafe { GetACP() } == CP_UTF8 {
        return Some(text.as_bytes().to_vec());
    }
    let wide: Vec<u16> = text.encode_utf16().collect();
    // Two bytes a letter are the most these alphabets take.
    let mut narrow = vec![0; wide.len() * 2];
    let mut has_strangers = BOOL(0);
    // SAFETY: both buffers live until the call returns and their lengths come with them.
    let length = unsafe {
        WideCharToMultiByte(
            CP_ACP,
            WC_NO_BEST_FIT_CHARS,
            &wide,
            Some(&mut narrow),
            ::windows::core::PCSTR::null(),
            Some(&raw mut has_strangers),
        )
    };
    narrow.truncate(usize::try_from(length).ok()?);
    (length > 0 && !has_strangers.as_bool()).then_some(narrow)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn message_box_strings_are_nul_terminated_utf16_and_the_style_is_ok_with_error_icon() {
        let text = wide("Не удалось: файл");
        assert_eq!(text.last(), Some(&0));
        assert_eq!(text.iter().filter(|&&unit| unit == 0).count(), 1);
        assert_eq!(
            String::from_utf16(&text[..text.len() - 1]).unwrap(),
            "Не удалось: файл"
        );
        assert_eq!((msgbox::STYLE, msgbox::QUESTION), (0x10, 0x34));
    }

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
        assert!(current_user_id().is_ok_and(|s| s.starts_with("S-1-5-")));
    }

    #[test]
    fn security_descriptor_round_trips() {
        let sid = current_user_id().unwrap();
        let sd = SecurityDescriptor::from_sddl(&format!("O:{sid}D:P(A;;GA;;;{sid})")).unwrap();
        let attributes = sd.attributes();
        assert!(!attributes.lpSecurityDescriptor.is_null());
        assert_eq!(sd.owner().unwrap(), sid);
        assert!(SecurityDescriptor::from_sddl("not sddl").is_err());
    }

    #[test]
    fn an_owner_windows_has_a_word_for_is_told_in_full() {
        let administrators = SecurityDescriptor::from_sddl("O:S-1-5-32-544D:P").unwrap();
        assert!(administrators.to_sddl().unwrap().starts_with("O:BA"));
        assert_eq!(administrators.owner().unwrap(), "S-1-5-32-544");
    }
}
