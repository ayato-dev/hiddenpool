//! How Chromium closes a value on each of the systems. It writes a mark of three letters before
//! it that tells the key.

use std::io;

use aws_lc_rs::aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey};
use aws_lc_rs::cipher::{
    AES_128, DecryptionContext, EncryptionContext, PaddedBlockDecryptingKey,
    PaddedBlockEncryptingKey, UnboundCipherKey,
};
use aws_lc_rs::iv::FixedLength;
use zeroize::Zeroizing;

const MARK: usize = 3;
/// Chromium begins with it on a Mac each time.
const SPACES: [u8; 16] = [b' '; 16];

#[derive(Clone, PartialEq, Eq)]
pub enum Lock {
    Windows(Zeroizing<Vec<u8>>),
    /// Without the keychain.
    Mac,
}

impl Lock {
    pub const WINDOWS_KEY: usize = 32;
    /// PBKDF2 with SHA-1, 1003 times, of `mock_password`: here with the salt `pepper`.
    pub const MAC_KEY: [u8; 16] = 0x0bf2_d5c2_7596_5870_7359_6c47_81fa_dd5a_u128.to_be_bytes();
    /// The same with the salt `saltysalt`, for the mark `v10`.
    const OLD_MAC_KEY: [u8; 16] = 0xaf0f_762a_af6d_7d11_581b_7aa8_ce72_18de_u128.to_be_bytes();

    /// The lengths tell the systems apart.
    pub fn of(key: &[u8]) -> io::Result<Self> {
        if key == Self::MAC_KEY {
            Ok(Self::Mac)
        } else if key.len() == Self::WINDOWS_KEY {
            Ok(Self::Windows(Zeroizing::new(key.to_vec())))
        } else {
            Err(io::Error::other("this is not a key of cookies"))
        }
    }

    #[cfg(windows)]
    pub fn new_key() -> io::Result<Zeroizing<Vec<u8>>> {
        let mut key = Zeroizing::new(vec![0; Self::WINDOWS_KEY]);
        aws_lc_rs::rand::fill(&mut key).map_err(io::Error::other)?;
        Ok(key)
    }

    /// `None`: somebody else has closed it.
    pub fn open(&self, value: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
        let (mark, closed) = value.split_at_checked(MARK)?;
        match self {
            Self::Windows(key) => {
                let (nonce, closed) = closed.split_at_checked(NONCE_LEN)?;
                let key = RandomizedNonceKey::new(&AES_256_GCM, key).ok()?;
                let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
                let mut plain = Zeroizing::new(closed.to_vec());
                let length = key.open_in_place(nonce, Aad::empty(), &mut plain).ok()?;
                let length = length.len();
                plain.truncate(length);
                Some(plain)
            }
            Self::Mac => {
                let key = match mark {
                    b"v10" => Self::OLD_MAC_KEY,
                    b"v11" => Self::MAC_KEY,
                    _ => return None,
                };
                let key = UnboundCipherKey::new(&AES_128, &key).ok()?;
                let key = PaddedBlockDecryptingKey::cbc_pkcs7(key).ok()?;
                let begin = DecryptionContext::Iv128(FixedLength::from(SPACES));
                let mut plain = Zeroizing::new(closed.to_vec());
                let length = key.decrypt(&mut plain, begin).ok()?.len();
                plain.truncate(length);
                Some(plain)
            }
        }
    }

    pub fn close(&self, plain: &[u8]) -> Option<Vec<u8>> {
        let mut closed = plain.to_vec();
        match self {
            Self::Windows(key) => {
                let key = RandomizedNonceKey::new(&AES_256_GCM, key).ok()?;
                let nonce = key.seal_in_place_append_tag(Aad::empty(), &mut closed);
                Some([&b"v10"[..], nonce.ok()?.as_ref(), &closed[..]].concat())
            }
            Self::Mac => {
                let key = UnboundCipherKey::new(&AES_128, &Self::MAC_KEY).ok()?;
                let key = PaddedBlockEncryptingKey::cbc_pkcs7(key).ok()?;
                let begin = EncryptionContext::Iv128(FixedLength::from(SPACES));
                key.less_safe_encrypt(&mut closed, begin).ok()?;
                Some([b"v11", closed.as_slice()].concat())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Written by Chromium 159 on a Mac: a hash of the site, then the value.
    #[test]
    fn what_a_browser_has_written_opens() {
        let value = "763131abf1012a7addeef97683014a3529b1c85ebf54f45aeb0bd6b44dffa91138493ed5\
                     f22addf295378b7352c3c406d00bc25ef89d91d25de1adb886421f192645b3";
        let byte = |ix| u8::from_str_radix(&value[ix..ix + 2], 16).unwrap();
        let value: Vec<u8> = (0..value.len()).step_by(2).map(byte).collect();
        let plain = Lock::Mac.open(&value).unwrap();
        assert_eq!(&plain[32..], b"value-favicon.ico");
        // It begins the same way each time.
        assert_eq!(Lock::Mac.close(&plain).unwrap(), value);
    }

    #[test]
    fn a_value_opens_only_with_its_own_key() {
        let [one, two] = [1, 2].map(|byte| Lock::of(&[byte; Lock::WINDOWS_KEY]).unwrap());
        let closed = one.close(b"secret").unwrap();
        assert_eq!(one.open(&closed).unwrap().as_slice(), b"secret");
        assert!(two.open(&closed).is_none());
        assert!(Lock::Mac.open(&closed).is_none());
        for short in [&b""[..], b"v1", b"v10", b"v11", b"v10short"] {
            assert!(one.open(short).is_none() && Lock::Mac.open(short).is_none());
        }
    }
}
