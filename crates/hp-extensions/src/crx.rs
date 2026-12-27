//! CRX3, the package of Chromium (05 §5.3): a header with signatures and a ZIP.

use std::fmt;

use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_ASN1, RSA_PKCS1_1024_8192_SHA256_FOR_LEGACY_USE_ONLY, UnparsedPublicKey,
    VerificationAlgorithm,
};
use hp_domain::extension::PackageProblem;
use sha2::{Digest as _, Sha256};

const MAGIC: &[u8] = b"Cr24";
const LONGEST_HEADER: usize = 4 << 20;
const SIGNED: &[u8] = b"CRX3 SignedData\x00";
/// Of the key the Chrome Web Store signs everything with: `kPublisherKeyHash` of Chromium.
const STORE: [u8; 32] = [
    0x61, 0xf7, 0xf2, 0xa6, 0xbf, 0xcf, 0x74, 0xcd, 0x0b, 0xc1, 0xfe, 0x24, 0x97, 0xcc, 0x9b, 0x04,
    0x25, 0x4c, 0x65, 0x8f, 0x79, 0xf2, 0x14, 0x53, 0x92, 0x86, 0x7e, 0xa8, 0x36, 0x63, 0x67, 0xcf,
];

/// 32 letters from `a` to `p`: the beginning of the hash of the key of the developer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChromeId([u8; 16]);

impl ChromeId {
    #[must_use]
    pub fn of_key(key: &[u8]) -> Self {
        let mut id = [0; 16];
        id.copy_from_slice(&Sha256::digest(key)[..16]);
        Self(id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.0
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let letters: Vec<u8> = text
            .bytes()
            .map(|letter| matches!(letter, b'a'..=b'p').then(|| letter - b'a'))
            .collect::<Option<_>>()?;
        let bytes: Vec<u8> = letters
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| pair[0] << 4 | pair[1])
            .collect();
        (letters.len() == 32).then_some(Self(bytes.try_into().ok()?))
    }
}

impl fmt::Display for ChromeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            for half in [byte >> 4, byte & 15] {
                write!(f, "{}", char::from(b'a' + half))?;
            }
        }
        Ok(())
    }
}

/// A package whose every signature fits.
#[derive(Debug)]
pub struct Crx<'a> {
    pub id: ChromeId,
    /// Of the developer. It goes into the manifest, for the identifier follows from it.
    pub key: Vec<u8>,
    pub is_from_store: bool,
    pub zip: &'a [u8],
}

impl<'a> Crx<'a> {
    /// `None`: this is no CRX at all.
    pub fn open(file: &'a [u8]) -> Option<Result<Self, PackageProblem>> {
        file.starts_with(MAGIC).then(|| Self::read(file))
    }

    fn read(file: &'a [u8]) -> Result<Self, PackageProblem> {
        const BROKEN: PackageProblem = PackageProblem::Signature;
        let number = |at: usize| {
            let bytes = file.get(at..at + 4)?;
            Some(u32::from_le_bytes(bytes.try_into().ok()?))
        };
        if number(4).ok_or(BROKEN)? != 3 {
            return Err(PackageProblem::OldFormat);
        }
        let length = usize::try_from(number(8).ok_or(BROKEN)?).map_err(|_| BROKEN)?;
        if length > LONGEST_HEADER {
            return Err(BROKEN);
        }
        let header = file.get(12..12 + length).ok_or(BROKEN)?;
        let zip = &file[12 + length..];
        let header = fields(header).ok_or(BROKEN)?;
        let field = |number: u64| header.iter().filter(move |field| field.0 == number);
        let signed_data = field(10_000).next().ok_or(BROKEN)?.1;
        let id = fields(signed_data).ok_or(BROKEN)?;
        let id = id.iter().find(|field| field.0 == 1).ok_or(BROKEN)?.1;
        let id = ChromeId(id.try_into().map_err(|_| BROKEN)?);

        let size = u32::try_from(signed_data.len()).map_err(|_| BROKEN)?;
        let message = [SIGNED, &size.to_le_bytes(), signed_data, zip].concat();
        // Authors of old extensions have short keys, and the identifier hangs on the key. What comes
        // from the store is proved by the key of the store.
        let rsa: &dyn VerificationAlgorithm = &RSA_PKCS1_1024_8192_SHA256_FOR_LEGACY_USE_ONLY;
        let proofs = [(2, rsa), (3, &ECDSA_P256_SHA256_ASN1)];
        let (mut key, mut is_from_store) = (None, false);
        for (number, algorithm) in proofs {
            for (_, proof) in field(number) {
                let proof = fields(proof).ok_or(BROKEN)?;
                let part = |number: u64| proof.iter().find(|field| field.0 == number);
                let public = part(1).ok_or(BROKEN)?.1;
                let signature = part(2).ok_or(BROKEN)?.1;
                // One bad signature spoils the package, as in Chromium.
                UnparsedPublicKey::new(algorithm, public)
                    .verify(&message, signature)
                    .map_err(|_| BROKEN)?;
                is_from_store |= Sha256::digest(public)[..] == STORE;
                if ChromeId::of_key(public) == id {
                    key = Some(public.to_vec());
                }
            }
        }
        Ok(Self {
            id,
            key: key.ok_or(BROKEN)?,
            is_from_store,
            zip,
        })
    }
}

/// The fields of a message of protocol buffers that hold bytes, with their numbers. `None`: it
/// is no message.
fn fields(mut message: &[u8]) -> Option<Vec<(u64, &[u8])>> {
    let mut fields = Vec::new();
    while !message.is_empty() {
        let tag = varint(&mut message)?;
        // The kind of the field: a number, eight bytes, bytes with their length, four bytes.
        match tag & 7 {
            0 => {
                varint(&mut message)?;
            }
            1 => message = message.get(8..)?,
            2 => {
                let length = usize::try_from(varint(&mut message)?).ok()?;
                let (field, rest) = message.split_at_checked(length)?;
                fields.push((tag >> 3, field));
                message = rest;
            }
            5 => message = message.get(4..)?,
            _ => return None,
        }
    }
    Some(fields)
}

/// Seven bits in a byte, the lowest first.
fn varint(message: &mut &[u8]) -> Option<u64> {
    let mut number = 0;
    for shift in (0..64).step_by(7) {
        let (byte, rest) = message.split_first()?;
        *message = rest;
        number |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(number);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;

    #[test]
    fn an_identifier_is_the_beginning_of_a_hash_in_letters() {
        let text = "ddkjiahejlhfcafbddmgiahcphecmpfh";
        assert_eq!(ChromeId::parse(text).unwrap().to_string(), text);
        for text in [
            "",
            "ddkjiahejlhfcafbddmgiahcphecmpf",
            "zdkjiahejlhfcafbddmgiahcphecmpfh",
        ] {
            assert_eq!(ChromeId::parse(text), None, "{text}");
        }
    }

    #[test]
    fn a_package_is_good_only_as_it_was_signed() {
        let zip = b"PK\x03\x04 and so on";
        let author = sample::Author::new();
        let good = author.crx(zip);
        let crx = Crx::open(&good).unwrap().unwrap();
        assert_eq!((crx.zip, crx.id), (&zip[..], author.id()));
        assert_eq!(ChromeId::of_key(&crx.key), crx.id);
        assert!(!crx.is_from_store);

        let refused = |file: &[u8]| Crx::open(file).unwrap().unwrap_err();
        let mut changed = good.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert_eq!(refused(&changed), PackageProblem::Signature);
        for length in [4, 11, 12, 40, 200] {
            assert_eq!(refused(&good[..length]), PackageProblem::Signature);
        }
        let mut old = good.clone();
        old[4] = 2;
        assert_eq!(refused(&old), PackageProblem::OldFormat);
        // Signed by somebody else than its identifier says.
        let stranger = sample::Author::new().crx_named(zip, author.id());
        assert_eq!(refused(&stranger), PackageProblem::Signature);
        assert!(Crx::open(zip).is_none());
    }

    /// Signed with 1024 bits of RSA. No library makes such a key any more, so the package is a file.
    #[test]
    fn a_short_key_of_an_old_author_is_good_too() {
        let mut file = include_bytes!("short-key.crx").to_vec();
        let crx = Crx::open(&file).unwrap().unwrap();
        assert_eq!(crx.id.to_string(), "molgjmmfpfjapmmbhjibdlodkjghodeo");
        assert_eq!(ChromeId::of_key(&crx.key), crx.id);
        assert!(!crx.is_from_store);
        *file.last_mut().unwrap() ^= 1;
        let changed = Crx::open(&file).unwrap();
        assert_eq!(changed.unwrap_err(), PackageProblem::Signature);
    }
}
