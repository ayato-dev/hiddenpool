//! Values of the Windows registry: read, write and delete by full key path.

use std::ffi::c_void;

use ::windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
#[cfg(test)]
use ::windows::Win32::System::Registry::REG_BINARY;
use ::windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_ROUTINE_FLAGS, REG_SZ, REG_VALUE_TYPE,
    RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
    RegSetKeyValueW,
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

/// The bytes of a value of this kind.
fn read(
    hive: Hive,
    key: &str,
    name: &str,
    kind: REG_ROUTINE_FLAGS,
) -> Result<Option<Vec<u8>>, PlatformError> {
    let (key, name) = (wide(key), wide(name));
    let mut size = 0_u32;
    let mut get = |buffer: Option<*mut c_void>| {
        // SAFETY: both strings are NUL-terminated and outlive the call; without a buffer it only
        // tells the size, and with one it fails instead of writing more than `size` bytes.
        let status = unsafe {
            RegGetValueW(
                hive.handle(),
                PCWSTR(key.as_ptr()),
                PCWSTR(name.as_ptr()),
                kind,
                None,
                buffer,
                Some(&raw mut size),
            )
        };
        found("RegGetValueW", status).map(|is_there| is_there.then_some(size as usize))
    };
    let Some(size) = get(None)? else {
        return Ok(None);
    };
    let mut bytes = vec![0; size];
    let Some(size) = get(Some(bytes.as_mut_ptr().cast()))? else {
        return Ok(None);
    };
    bytes.truncate(size);
    Ok(Some(bytes))
}

pub(crate) fn read_bytes(
    hive: Hive,
    key: &str,
    name: &str,
) -> Result<Option<Vec<u8>>, PlatformError> {
    read(hive, key, name, RRF_RT_REG_BINARY)
}

pub(crate) fn read_number(hive: Hive, key: &str, name: &str) -> Result<Option<u32>, PlatformError> {
    let bytes = read(hive, key, name, RRF_RT_REG_DWORD)?;
    Ok(bytes.and_then(|bytes| Some(u32::from_le_bytes(bytes.try_into().ok()?))))
}

pub(crate) fn read_string(
    hive: Hive,
    key: &str,
    name: &str,
) -> Result<Option<String>, PlatformError> {
    let bytes = read(hive, key, name, RRF_RT_REG_SZ)?;
    Ok(bytes.map(|bytes| {
        let units = bytes.as_chunks().0.iter().copied().map(u16::from_le_bytes);
        let text: Vec<u16> = units.take_while(|unit| *unit != 0).collect();
        String::from_utf16_lossy(&text)
    }))
}

/// Creates the key if it does not exist.
fn write(
    hive: Hive,
    key: &str,
    name: &str,
    REG_VALUE_TYPE(kind): REG_VALUE_TYPE,
    value: &[u8],
) -> Result<(), PlatformError> {
    let (key, name) = (wide(key), wide(name));
    // SAFETY: both strings are NUL-terminated and outlive the call; the size is that of `value`.
    unsafe {
        RegSetKeyValueW(
            hive.handle(),
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            kind,
            Some(value.as_ptr().cast()),
            u32::try_from(value.len()).unwrap_or(u32::MAX),
        )
    }
    .ok()
    .map_err(|e| os_error("RegSetKeyValueW", &e))
}

pub(crate) fn write_string(
    hive: Hive,
    key: &str,
    name: &str,
    value: &str,
) -> Result<(), PlatformError> {
    let value: Vec<u8> = wide(value).into_iter().flat_map(u16::to_le_bytes).collect();
    write(hive, key, name, REG_SZ, &value)
}

#[cfg(test)]
pub(crate) fn write_bytes(
    hive: Hive,
    key: &str,
    name: &str,
    value: &[u8],
) -> Result<(), PlatformError> {
    write(hive, key, name, REG_BINARY, value)
}

/// Deleting a value that is not there succeeds.
pub(crate) fn delete_value(hive: Hive, key: &str, name: &str) -> Result<(), PlatformError> {
    let (key, name) = (wide(key), wide(name));
    // SAFETY: both strings are NUL-terminated and outlive the call.
    let status =
        unsafe { RegDeleteKeyValueW(hive.handle(), PCWSTR(key.as_ptr()), PCWSTR(name.as_ptr())) };
    found("RegDeleteKeyValueW", status).map(|_| ())
}
