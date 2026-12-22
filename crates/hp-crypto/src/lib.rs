//! How secrets are kept (08 §3): AES-256-GCM under one key, with a random nonce for every value
//! and the place of the value bound to it. On top of it, what a profile with a password needs
//! (09): a key made of the password, an envelope for the key of the data, and an archive.

pub mod archive;
pub mod envelope;
pub mod folder;
pub mod password;

use std::fmt::Write as _;

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::{hmac, rand};
use zeroize::Zeroizing;

pub const KEY_BYTES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CryptoError {
    /// Another key, another place or changed bytes: they cannot be told apart.
    #[error("the value does not open with this key")]
    DoesNotOpen,
    #[error("encryption failed")]
    Failed,
}

/// Keeps every secret of one database. It is wiped from the memory when dropped.
pub struct Key(Zeroizing<[u8; KEY_BYTES]>);

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key")
    }
}

/// An encrypted value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sealed {
    pub nonce: [u8; NONCE_LEN],
    /// With the tag of 16 bytes at the end.
    pub ciphertext: Vec<u8>,
}

impl Key {
    /// A new key from the random numbers of the system.
    pub fn random() -> Result<Self, CryptoError> {
        let mut bytes = Zeroizing::new([0; KEY_BYTES]);
        rand::fill(&mut *bytes).map_err(|_| CryptoError::Failed)?;
        Ok(Self(bytes))
    }

    /// `None` when the length is wrong.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        bytes
            .try_into()
            .ok()
            .map(|bytes| Self(Zeroizing::new(bytes)))
    }

    #[must_use]
    pub fn expose(&self) -> &[u8] {
        self.0.as_slice()
    }

    fn cipher(&self) -> Result<LessSafeKey, CryptoError> {
        let key = UnboundKey::new(&AES_256_GCM, self.expose());
        key.map(LessSafeKey::new).map_err(|_| CryptoError::Failed)
    }

    /// `place` says where the value belongs. It does not open anywhere else.
    pub fn seal(&self, place: impl AsRef<[u8]>, value: &[u8]) -> Result<Sealed, CryptoError> {
        let mut nonce = [0; NONCE_LEN];
        rand::fill(&mut nonce).map_err(|_| CryptoError::Failed)?;
        let mut ciphertext = value.to_vec();
        let (unique, place) = (Nonce::assume_unique_for_key(nonce), Aad::from(place));
        self.cipher()?
            .seal_in_place_append_tag(unique, place, &mut ciphertext)
            .map_err(|_| CryptoError::Failed)?;
        Ok(Sealed { nonce, ciphertext })
    }

    pub fn open(
        &self,
        place: impl AsRef<[u8]>,
        sealed: &Sealed,
    ) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
        let mut value = Zeroizing::new(sealed.ciphertext.clone());
        let nonce = Nonce::assume_unique_for_key(sealed.nonce);
        let length = self
            .cipher()?
            .open_in_place(nonce, Aad::from(place), &mut value)
            .map_err(|_| CryptoError::DoesNotOpen)?
            .len();
        value.truncate(length);
        Ok(value)
    }

    /// The same text gives the same mark, and the mark tells nothing about the text to
    /// whoever does not have the key.
    #[must_use]
    pub fn mark(&self, text: &[u8]) -> String {
        let key = hmac::Key::new(hmac::HMAC_SHA256, self.expose());
        digits(hmac::sign(&key, text).as_ref())
    }
}

/// The bytes in hexadecimal digits.
#[must_use]
pub fn digits(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        // Writing into a String cannot fail.
        let _ = write!(text, "{byte:02x}");
        text
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_opens_only_with_its_key_in_its_place() {
        let key = Key::random().unwrap();
        let sealed = key.seal("route/1/password", "s3cret".as_bytes()).unwrap();
        assert_eq!(sealed.ciphertext.len(), 6 + 16);
        assert_eq!(
            key.open("route/1/password", &sealed).unwrap().as_slice(),
            b"s3cret"
        );

        let refused = Err(CryptoError::DoesNotOpen);
        let opened = |key: &Key, place, sealed: &Sealed| key.open(place, sealed).map(|_| ());
        assert_eq!(opened(&key, "route/2/password", &sealed), refused);
        assert_eq!(
            opened(&Key::random().unwrap(), "route/1/password", &sealed),
            refused
        );
        let mut changed = sealed.clone();
        changed.ciphertext[0] ^= 1;
        assert_eq!(opened(&key, "route/1/password", &changed), refused);
        assert_ne!(key.seal("route/1/password", b"s3cret").unwrap(), sealed);
    }

    #[test]
    fn a_mark_depends_on_the_text_and_on_the_key() {
        // Counted by another program.
        let key = Key::from_bytes(&[7; 32]).unwrap();
        assert_eq!(
            key.mark(b"Hi There"),
            "db4691259ca0714059cf917fffab03d172c9c1850cb13bb69f799e23ede09160"
        );
        assert_ne!(key.mark(b"a"), key.mark(b"b"));
        assert!(Key::from_bytes(&[7; 31]).is_none());
        assert_eq!(format!("{key:?}"), "Key");
    }
}
