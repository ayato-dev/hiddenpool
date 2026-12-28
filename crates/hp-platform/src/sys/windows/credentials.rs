//! The Credential Manager. What is written stays on this computer and opens only for this
//! person.

use ::windows::Win32::Foundation::ERROR_NOT_FOUND;
use ::windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredEnumerateW,
    CredFree, CredReadW, CredWriteW,
};
use ::windows::core::{PCWSTR, PWSTR};
use hp_domain::Secret;

use super::{os_error, wide};
use crate::PlatformError;

/// Shown next to the entry in the Credential Manager.
const OWNER: &str = "HiddenPool";

pub fn read(name: &str) -> Result<Option<Secret<Vec<u8>>>, PlatformError> {
    let name = wide(name);
    let mut found = std::ptr::null_mut();
    // SAFETY: the name is NUL-terminated and `found` is writable.
    let read = unsafe {
        CredReadW(
            PCWSTR(name.as_ptr()),
            CRED_TYPE_GENERIC,
            None,
            &raw mut found,
        )
    };
    match read {
        Ok(()) => {}
        Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => return Ok(None),
        Err(e) => return Err(os_error("CredReadW", &e)),
    }
    // SAFETY: the call succeeded, so `found` points to a credential whose blob has the size it
    // tells. Both live until `CredFree`, and the bytes are copied before it.
    let secret = unsafe {
        let credential = &*found;
        let size = credential.CredentialBlobSize as usize;
        let blob = if size == 0 {
            Vec::new()
        } else {
            std::slice::from_raw_parts(credential.CredentialBlob, size).to_vec()
        };
        CredFree(found.cast());
        Secret::new(blob)
    };
    Ok(Some(secret))
}

pub fn write(name: &str, secret: &Secret<Vec<u8>>) -> Result<(), PlatformError> {
    let (mut name, mut owner) = (wide(name), wide(OWNER));
    let mut blob = Secret::new(secret.expose().clone());
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_mut_ptr()),
        CredentialBlobSize: u32::try_from(blob.expose().len()).unwrap_or(u32::MAX),
        CredentialBlob: blob.expose_mut().as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: PWSTR(owner.as_mut_ptr()),
        ..CREDENTIALW::default()
    };
    // SAFETY: every pointer in the credential leads to a buffer that outlives the call, the
    // strings are NUL-terminated and the blob has the size it tells.
    unsafe { CredWriteW(&raw const credential, 0) }.map_err(|e| os_error("CredWriteW", &e))
}

pub fn names(beginning: &str) -> Result<Vec<String>, PlatformError> {
    let filter = wide(&format!("{beginning}*"));
    let (mut count, mut found) = (0, std::ptr::null_mut());
    // SAFETY: the filter is NUL-terminated, and both places for the answer are writable.
    let listed = unsafe {
        CredEnumerateW(
            PCWSTR(filter.as_ptr()),
            None,
            &raw mut count,
            &raw mut found,
        )
    };
    match listed {
        Ok(()) => {}
        Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => return Ok(Vec::new()),
        Err(e) => return Err(os_error("CredEnumerateW", &e)),
    }
    // SAFETY: the call succeeded, so `found` points to `count` credentials, each with a
    // NUL-terminated name. All of them live until `CredFree`, and the names are copied before it.
    let names = unsafe {
        let credentials = std::slice::from_raw_parts(found, count as usize);
        let names = credentials.iter().map(|one| (**one).TargetName.to_string());
        let names: Vec<_> = names.filter_map(Result::ok).collect();
        CredFree(found.cast());
        names
    };
    Ok(names)
}

pub fn remove(name: &str) -> Result<(), PlatformError> {
    let name = wide(name);
    // SAFETY: the name is NUL-terminated.
    match unsafe { CredDeleteW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None) } {
        Err(e) if e.code() != ERROR_NOT_FOUND.to_hresult() => Err(os_error("CredDeleteW", &e)),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_kept_replaced_and_removed() {
        let name = format!("HiddenPool test {}", uuid::Uuid::new_v4());
        assert!(read(&name).unwrap().is_none());
        for bytes in [vec![7_u8; 32], vec![0, 1, 2]] {
            write(&name, &Secret::new(bytes.clone())).unwrap();
            assert_eq!(*read(&name).unwrap().unwrap().expose(), bytes);
        }
        assert_eq!(names(&name[..name.len() - 1]).unwrap(), [&*name]);
        remove(&name).unwrap();
        assert_eq!(names(&name).unwrap(), [] as [&str; 0]);
        assert!(read(&name).unwrap().is_none());
        remove(&name).unwrap();
    }
}
