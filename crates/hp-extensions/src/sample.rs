//! Packages made on the spot.

use std::io::{Cursor, Write as _};

use aws_lc_rs::encoding::{AsDer as _, PublicKeyX509Der};
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair as _};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::crx::ChromeId;

/// An archive with these files.
#[must_use]
pub fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    for (path, content) in files {
        archive
            .start_file(*path, SimpleFileOptions::default())
            .unwrap();
        archive.write_all(content.as_bytes()).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

/// Somebody who signs packages for Chromium.
#[derive(Debug)]
pub struct Author {
    key: EcdsaKeyPair,
    public: Vec<u8>,
}

impl Default for Author {
    fn default() -> Self {
        Self::new()
    }
}

impl Author {
    #[must_use]
    pub fn new() -> Self {
        let key = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).unwrap();
        let public: PublicKeyX509Der<'_> = key.public_key().as_der().unwrap();
        let public = public.as_ref().to_vec();
        Self { key, public }
    }

    #[must_use]
    pub fn id(&self) -> ChromeId {
        ChromeId::of_key(&self.public)
    }

    #[must_use]
    pub fn crx(&self, zip: &[u8]) -> Vec<u8> {
        self.crx_named(zip, self.id())
    }

    /// With any identifier.
    #[must_use]
    pub fn crx_named(&self, zip: &[u8], id: ChromeId) -> Vec<u8> {
        let id = field(1, id.bytes());
        let size = u32::try_from(id.len()).unwrap().to_le_bytes();
        let message = [b"CRX3 SignedData\x00", &size[..], &id, zip].concat();
        let signature = self.key.sign(&SystemRandom::new(), &message).unwrap();
        let proof = [field(1, &self.public), field(2, signature.as_ref())].concat();
        let header = [field(3, &proof), field(10_000, &id)].concat();
        let length = u32::try_from(header.len()).unwrap().to_le_bytes();
        [b"Cr24", &3_u32.to_le_bytes()[..], &length, &header, zip].concat()
    }
}

/// A field of a message of protocol buffers.
fn field(number: u64, content: &[u8]) -> Vec<u8> {
    let mut field = Vec::new();
    for mut value in [number << 3 | 2, content.len() as u64] {
        while value > 0x7f {
            field.push(u8::try_from(value & 0x7f).unwrap() | 0x80);
            value >>= 7;
        }
        field.push(u8::try_from(value).unwrap());
    }
    field.extend(content);
    field
}
