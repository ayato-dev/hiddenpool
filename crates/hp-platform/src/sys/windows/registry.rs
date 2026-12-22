//! Values of the Windows registry: read, write and delete by full key path.

use ::windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use ::windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_SZ, REG_VALUE_TYPE, RRF_RT_REG_DWORD,
    RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use ::windows::core::PCWSTR;

use super::{os_error, wide};
use crate::PlatformError;

#[derive(Debug, Clone, Copy)]
pub(crate) enum Hive {
    CurrentUser,
    LocalMachine,
}

impl Hive {
    fn handle(self) -> HKEY {
        match self {
            Self::CurrentUser => HKEY_CURRENT_USER,
            Self::LocalMachine => HKEY_LOCAL_MACHINE,
        }
    }
}

/// A missing key or value is `None`, any other failure is an error.
fn found(call: &'static str, status: WIN32_ERROR) -> Result<bool, PlatformError> {
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(false);
    }
    status.ok().map_err(|e| os_error(call, &e))?;
    Ok(true)
}

pub(crate) fn read_number(hive: Hive, key: &str, name: &str) -> Result<Option<u32>, PlatformError> {
    let (key, name) = (wide(key), wide(name));
    let mut number = 0_u32;
    let mut bytes = 4_u32;
    // SAFETY: both strings are NUL-terminated and outlive the call, and `number` holds the four
    // bytes the call is told about.
    let status = unsafe {
        RegGetValueW(
            hive.handle(),
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut number).cast()),
            Some(&raw mut bytes),
        )
    };
    Ok(found("RegGetValueW", status)?.then_some(number))
}

pub(crate) fn read_string(
    hive: Hive,
    key: &str,
    name: &str,
) -> Result<Option<String>, PlatformError> {
    let (key, name) = (wide(key), wide(name));
    let mut bytes = 0u32;
    // SAFETY: both strings are NUL-terminated and outlive the call; without a buffer the call
    // only reports the size, terminator included.
    let status = unsafe {
        RegGetValueW(
            hive.handle(),
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&raw mut bytes),
        )
    };
    if !found("RegGetValueW", status)? {
        return Ok(None);
    }
    let mut buffer = vec![0u16; (bytes as usize).div_ceil(2)];
    // SAFETY: as above; `buffer` holds the `bytes` bytes the first call asked for, and the
    // call fails instead of overrunning it if the value has grown since.
    let status = unsafe {
        RegGetValueW(
            hive.handle(),
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&raw mut bytes),
        )
    };
    if !found("RegGetValueW", status)? {
        return Ok(None);
    }
    let end = buffer.iter().position(|&unit| unit == 0);
    Ok(Some(String::from_utf16_lossy(
        &buffer[..end.unwrap_or(buffer.len())],
    )))
}

/// Creates the key if it does not exist.
pub(crate) fn write_string(
    hive: Hive,
    key: &str,
    name: &str,
    value: &str,
) -> Result<(), PlatformError> {
    let (key, name, value) = (wide(key), wide(name), wide(value));
    let REG_VALUE_TYPE(kind) = REG_SZ;
    // SAFETY: all three strings are NUL-terminated and outlive the call; the size covers
    // exactly the `value` buffer.
    unsafe {
        RegSetKeyValueW(
            hive.handle(),
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            kind,
            Some(value.as_ptr().cast()),
            u32::try_from(size_of_val(value.as_slice())).unwrap_or(u32::MAX),
        )
    }
    .ok()
    .map_err(|e| os_error("RegSetKeyValueW", &e))
}

/// Deleting a value that is not there succeeds.
pub(crate) fn delete_value(hive: Hive, key: &str, name: &str) -> Result<(), PlatformError> {
    let (key, name) = (wide(key), wide(name));
    // SAFETY: both strings are NUL-terminated and outlive the call.
    let status =
        unsafe { RegDeleteKeyValueW(hive.handle(), PCWSTR(key.as_ptr()), PCWSTR(name.as_ptr())) };
    found("RegDeleteKeyValueW", status).map(|_| ())
}
