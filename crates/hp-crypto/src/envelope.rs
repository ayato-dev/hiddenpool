//! The key of a profile, wrapped in a password (09 §3.3).

use aws_lc_rs::hkdf::{HKDF_SHA256, Salt};
use aws_lc_rs::rand;
use zeroize::Zeroizing;

use crate::password::{Effort, SALT_BYTES};
use crate::{CryptoError, KEY_BYTES, Key, Sealed};

pub const ENVELOPE_BYTES: usize = 112;
const MAGIC: &[u8; 4] = b"HPKE";
const VERSION: u16 = 1;
const ARGON2ID: u8 = 1;
/// Everything before the wrapped key. Whoever changes it spoils the wrapping.
const OPEN_BYTES: usize = 52;
const NONCE_BYTES: usize = 12;

/// Which key it is. It tells nothing of the key itself.
pub type KeyId = [u8; 16];

/// Encrypts one profile. Each has its own, whatever its password is.
#[derive(Debug)]
pub struct DataKey {
    pub id: KeyId,
    key: Key,
}

impl DataKey {
    pub fn random() -> Result<Self, CryptoError> {
        let mut id = KeyId::default();
        rand::fill(&mut id).map_err(|_| CryptoError::Failed)?;
        Ok(Self {
            id,
            key: Key::random()?,
        })
    }

    /// `None` when the length is wrong.
    #[must_use]
    pub fn from_bytes(id: KeyId, key: &[u8]) -> Option<Self> {
        let key = Key::from_bytes(key)?;
        Some(Self { id, key })
    }

    /// For wrapping it into another key.
    #[must_use]
    pub fn expose(&self) -> &[u8] {
        self.key.expose()
    }

    /// The key for what the database keeps of the profile.
    pub fn for_settings(&self) -> Result<Key, CryptoError> {
        self.derive(&[], b"hiddenpool v1 settings")
    }

    /// A new one for each archive, so that no nonce can ever meet its key twice.
    pub(crate) fn for_archive(&self, salt: &[u8]) -> Result<Key, CryptoError> {
        self.derive(salt, b"hiddenpool v1 archive")
    }

    fn derive(&self, salt: &[u8], purpose: &[u8]) -> Result<Key, CryptoError> {
        let mut key = Zeroizing::new([0; KEY_BYTES]);
        Salt::new(HKDF_SHA256, salt)
            .extract(self.expose())
            .expand(&[purpose, &self.id], HKDF_SHA256)
            .and_then(|derived| derived.fill(&mut *key))
            .map_err(|_| CryptoError::Failed)?;
        Ok(Key(key))
    }
}

/// Lies in the open. Only the password opens it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    pub effort: Effort,
    pub key_id: KeyId,
    wrapped: Sealed,
}

impl Envelope {
    /// `password`: the key `effort` has made of it.
    pub fn new(effort: Effort, password: &Key, key: &DataKey) -> Result<Self, CryptoError> {
        let open = open_part(&effort, &key.id);
        Ok(Self {
            effort,
            key_id: key.id,
            wrapped: password.seal(open, key.expose())?,
        })
    }

    pub fn open(&self, password: &Key) -> Result<DataKey, CryptoError> {
        let open = open_part(&self.effort, &self.key_id);
        let key = password.open(open, &self.wrapped)?;
        DataKey::from_bytes(self.key_id, &key).ok_or(CryptoError::DoesNotOpen)
    }

    #[must_use]
    pub fn to_bytes(&self) -> [u8; ENVELOPE_BYTES] {
        let mut bytes = [0; ENVELOPE_BYTES];
        let (open, rest) = bytes.split_at_mut(OPEN_BYTES);
        open.copy_from_slice(&open_part(&self.effort, &self.key_id));
        let (nonce, wrapped) = rest.split_at_mut(NONCE_BYTES);
        nonce.copy_from_slice(&self.wrapped.nonce);
        wrapped.copy_from_slice(&self.wrapped.ciphertext);
        bytes
    }

    /// `None`: this is no envelope, or one that asks for more than a computer has.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let bytes: &[u8; ENVELOPE_BYTES] = bytes.try_into().ok()?;
        let number = |at: usize| {
            let mut number = [0; 4];
            number.copy_from_slice(&bytes[at..at + 4]);
            u32::from_le_bytes(number)
        };
        let mut salt = [0; SALT_BYTES];
        salt.copy_from_slice(&bytes[20..36]);
        let effort = Effort {
            memory_kib: number(8),
            passes: number(12),
            lanes: number(16),
            salt,
        };
        let mut key_id = KeyId::default();
        key_id.copy_from_slice(&bytes[36..OPEN_BYTES]);
        // Whatever these say otherwise is not of this version.
        let is_ours = bytes[..OPEN_BYTES] == open_part(&effort, &key_id);
        let mut nonce = [0; NONCE_BYTES];
        nonce.copy_from_slice(&bytes[OPEN_BYTES..OPEN_BYTES + NONCE_BYTES]);
        (is_ours && effort.is_bearable()).then(|| Self {
            effort,
            key_id,
            wrapped: Sealed {
                nonce,
                ciphertext: bytes[OPEN_BYTES + NONCE_BYTES..].to_vec(),
            },
        })
    }
}

fn open_part(effort: &Effort, key_id: &KeyId) -> [u8; OPEN_BYTES] {
    let mut open = [0; OPEN_BYTES];
    open[..4].copy_from_slice(MAGIC);
    open[4..6].copy_from_slice(&VERSION.to_le_bytes());
    open[6] = ARGON2ID;
    open[8..12].copy_from_slice(&effort.memory_kib.to_le_bytes());
    open[12..16].copy_from_slice(&effort.passes.to_le_bytes());
    open[16..20].copy_from_slice(&effort.lanes.to_le_bytes());
    open[20..36].copy_from_slice(&effort.salt);
    open[36..].copy_from_slice(key_id);
    open
}

#[cfg(test)]
mod tests {
    use super::*;

    fn effort() -> Effort {
        Effort {
            memory_kib: 64,
            passes: 1,
            lanes: 1,
            salt: [7; SALT_BYTES],
        }
    }

    #[test]
    fn only_the_password_opens_the_key() {
        let (password, key) = (Key::random().unwrap(), DataKey::random().unwrap());
        let envelope = Envelope::new(effort(), &password, &key).unwrap();
        let read = Envelope::from_bytes(&envelope.to_bytes()).unwrap();
        assert_eq!(read, envelope);
        let opened = read.open(&password).unwrap();
        assert_eq!((opened.id, opened.expose()), (key.id, key.expose()));
        assert!(read.open(&Key::random().unwrap()).is_err());
        let two = Envelope::new(effort(), &password, &key).unwrap();
        assert_ne!(two, envelope, "each wrapping is different");
    }

    #[test]
    fn no_byte_of_it_can_be_changed() {
        let password = Key::random().unwrap();
        let key = DataKey::random().unwrap();
        let bytes = Envelope::new(effort(), &password, &key).unwrap().to_bytes();
        for at in 0..ENVELOPE_BYTES {
            let mut changed = bytes;
            changed[at] ^= 1;
            let opened = Envelope::from_bytes(&changed).map(|envelope| envelope.open(&password));
            assert!(!matches!(opened, Some(Ok(_))), "byte {at}");
        }
        assert_eq!(Envelope::from_bytes(&bytes[1..]), None);
    }

    // Counted by another program.
    const SETTINGS: &str = "09f2f588902c30e6797ee322a2e5d31fce0877417a9eeef9ab1bc8e1766d0d05";
    const ARCHIVE: &str = "f12a0177a08b0a04da1294e51090907f3f1074c8aef06c23c2f083c36ecbf44b";

    #[test]
    fn keys_for_different_things_have_nothing_in_common() {
        let key = DataKey::from_bytes([1; 16], &[2; 32]).unwrap();
        let hex = |key: Key| -> String {
            key.expose()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect()
        };
        assert_eq!(hex(key.for_settings().unwrap()), SETTINGS);
        assert_eq!(hex(key.for_archive(&[3; 32]).unwrap()), ARCHIVE);
        let other = DataKey::from_bytes([9; 16], &[2; 32]).unwrap();
        assert_ne!(hex(other.for_settings().unwrap()), SETTINGS);
        assert!(!format!("{key:?}").contains("2, 2"));
    }
}
