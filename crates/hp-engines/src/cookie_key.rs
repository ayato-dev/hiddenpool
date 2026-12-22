//! The key of the cookies of a browser. Chromium binds it to the person who is signed in to
//! Windows, so on another computer their cookies would be lost. Firefox keeps its own beside
//! them, and nothing has to be done for it.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use hp_platform::bound;
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::launch::files;

/// What Chromium writes before a key that is bound with DPAPI.
const MARK: &[u8] = b"DPAPI";
const PLACE: &str = "os_crypt.encrypted_key";
/// A key of AES-256.
const LENGTH: usize = 32;

/// `folder`: that of the profile.
fn state(folder: &Path) -> PathBuf {
    folder.join("browser").join("Local State")
}

/// The key of the cookies in this folder. `None`: there is none, or it belongs to somebody else.
#[must_use]
pub fn cookie_key(folder: &Path) -> Option<Zeroizing<Vec<u8>>> {
    let state: Value = serde_json::from_slice(&std::fs::read(state(folder)).ok()?).ok()?;
    let text = state["os_crypt"]["encrypted_key"].as_str()?;
    let bytes = BASE64_STANDARD.decode(text).ok()?;
    let key = bound::free(bytes.strip_prefix(MARK)?);
    let key = key.inspect_err(|error| tracing::warn!(%error, "the key of cookies does not open"));
    let key = key.ok()?;
    (key.len() == LENGTH).then_some(key)
}

/// The cookies in this folder have come from somewhere else and open with this `key`.
pub fn bind_cookie_key(folder: &Path, key: &[u8]) -> std::io::Result<()> {
    if cookie_key(folder).is_some_and(|own| **own == *key) {
        return Ok(());
    }
    let bound = bound::bind(key).map_err(std::io::Error::other)?;
    let text = BASE64_STANDARD.encode([MARK, &bound].concat());
    files::patch_json(&state(folder), &[(PLACE, json!(text))])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_gets_used_to_another_place() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir(folder.path().join("browser")).unwrap();
        assert!(cookie_key(folder.path()).is_none());
        // As it comes from the computer of somebody else.
        let strange = json!({
            "os_crypt": { "audit_enabled": true, "encrypted_key": "RFBBUEkBAAAA" },
            "browser": { "kept": 1 },
        });
        std::fs::write(state(folder.path()), strange.to_string()).unwrap();
        assert!(cookie_key(folder.path()).is_none());
        bind_cookie_key(folder.path(), &[7; LENGTH]).unwrap();
        assert_eq!(&**cookie_key(folder.path()).unwrap(), [7; LENGTH]);
        let read = std::fs::read(state(folder.path())).unwrap();
        let read: Value = serde_json::from_slice(&read).unwrap();
        assert_eq!(read["browser"]["kept"], 1);
        assert_eq!(read["os_crypt"]["audit_enabled"], true);
    }
}
