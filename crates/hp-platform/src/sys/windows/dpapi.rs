//! See [`crate::bound`].

use ::windows::Win32::Foundation::{HLOCAL, LocalFree};
use ::windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use zeroize::{Zeroize as _, Zeroizing};

use super::os_error;
use crate::PlatformError;

fn blob(bytes: &[u8]) -> Result<CRYPT_INTEGER_BLOB, PlatformError> {
    let length = u32::try_from(bytes.len()).map_err(|_| PlatformError::Os {
        call: "DPAPI",
        message: "too many bytes".to_owned(),
    })?;
    Ok(CRYPT_INTEGER_BLOB {
        cbData: length,
        // Windows only reads what it is given to read.
        pbData: bytes.as_ptr().cast_mut(),
    })
}

/// Copies what Windows has answered and wipes its own copy.
fn taken(answer: CRYPT_INTEGER_BLOB) -> Zeroizing<Vec<u8>> {
    if answer.pbData.is_null() {
        return Zeroizing::new(Vec::new());
    }
    // SAFETY: after a success the blob points to `cbData` bytes that Windows has allocated for
    // us with LocalAlloc; they are read, wiped and freed once.
    unsafe {
        let bytes = std::slice::from_raw_parts_mut(answer.pbData, answer.cbData as usize);
        let copy = Zeroizing::new(bytes.to_vec());
        bytes.zeroize();
        let _ = LocalFree(Some(HLOCAL(answer.pbData.cast())));
        copy
    }
}

pub fn protect(secret: &[u8]) -> Result<Vec<u8>, PlatformError> {
    let (input, mut output) = (blob(secret)?, CRYPT_INTEGER_BLOB::default());
    // SAFETY: `input` points into `secret`, which outlives the call; `output` is written by the
    // call. No window may appear.
    unsafe {
        CryptProtectData(
            &raw const input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &raw mut output,
        )
    }
    .map_err(|e| os_error("CryptProtectData", &e))?;
    Ok(taken(output).to_vec())
}

pub fn unprotect(bound: &[u8]) -> Result<Zeroizing<Vec<u8>>, PlatformError> {
    let (input, mut output) = (blob(bound)?, CRYPT_INTEGER_BLOB::default());
    // SAFETY: as in `protect`.
    unsafe {
        CryptUnprotectData(
            &raw const input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &raw mut output,
        )
    }
    .map_err(|e| os_error("CryptUnprotectData", &e))?;
    Ok(taken(output))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_bound_comes_back_and_a_changed_one_does_not() {
        let bound = protect(b"key of cookies").unwrap();
        assert!(!bound.windows(6).any(|part| part == b"cookie"));
        assert_eq!(&**unprotect(&bound).unwrap(), b"key of cookies");
        let mut changed = bound;
        let last = changed.len() - 1;
        changed[last] ^= 1;
        assert!(unprotect(&changed).is_err());
        assert!(unprotect(b"").is_err());
    }
}
