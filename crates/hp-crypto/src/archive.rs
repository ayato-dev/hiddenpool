//! A file only its key opens, written and read as a stream (09 §4): a header with the envelope of
//! the key, then pieces of AES-256-GCM in the order of STREAM. Cutting, swapping or changing
//! any of them is noticed.

use std::io::{self, Read, Write};

use aws_lc_rs::aead::{Aad, LessSafeKey, NONCE_LEN, Nonce};
use aws_lc_rs::rand;
use zeroize::Zeroizing;

use crate::CryptoError;
use crate::envelope::{DataKey, ENVELOPE_BYTES, Envelope};

/// As in PNG: a transfer that takes the file for a text spoils the first bytes.
const MAGIC: &[u8; 8] = b"\x89HPA\r\n\x1a\n";
const VERSION: u16 = 1;
pub const HEADER_BYTES: usize = 192;
const SALT_BYTES: usize = 32;
const PREFIX_BYTES: usize = 7;
const PIECE: usize = 64 * 1024;
const TAG: usize = 16;

/// Where the parts of the header begin.
mod at {
    pub const VERSION: usize = 8;
    pub const GENERATION: usize = 16;
    pub const SEALED_AT: usize = 24;
    pub const SALT: usize = 32;
    pub const PREFIX: usize = 64;
    pub const ENVELOPE: usize = 72;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ArchiveProblem {
    #[error("this is no archive of a profile")]
    NotOne,
    #[error("the archive was written by a newer version of the program")]
    Newer,
    #[error("the archive belongs to another key")]
    OtherKey,
    /// Cut, changed or badly read; how many bytes were good.
    #[error("the archive is damaged after {good} bytes")]
    Damaged { good: u64 },
}

/// So that whoever reads through `Read` can tell what is wrong with the archive.
impl From<ArchiveProblem> for io::Error {
    fn from(problem: ArchiveProblem) -> Self {
        Self::new(io::ErrorKind::InvalidData, problem)
    }
}

/// The problem of the archive in an error of reading, if it is one.
#[must_use]
pub fn problem_in(error: &io::Error) -> Option<ArchiveProblem> {
    error.get_ref()?.downcast_ref().copied()
}

/// Whether these are the first bytes of an archive.
#[must_use]
pub fn is_one(start: &[u8]) -> bool {
    start.starts_with(MAGIC)
}

/// What an archive says of itself in the open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub envelope: Envelope,
    /// Each new archive of a profile has the next number.
    pub generation: u64,
    /// Unix milliseconds.
    pub sealed_at: i64,
}

impl Header {
    /// Reads and checks the open part; the key is not needed.
    pub fn read(from: &mut impl Read) -> io::Result<(Self, [u8; HEADER_BYTES])> {
        let mut bytes = [0; HEADER_BYTES];
        from.read_exact(&mut bytes)
            .map_err(|error| match error.kind() {
                io::ErrorKind::UnexpectedEof => ArchiveProblem::NotOne.into(),
                _ => error,
            })?;
        if !bytes.starts_with(MAGIC) {
            return Err(ArchiveProblem::NotOne.into());
        }
        if bytes[at::VERSION..at::GENERATION] != version_part() {
            return Err(ArchiveProblem::Newer.into());
        }
        let number = |at: usize| {
            let mut number = [0; 8];
            number.copy_from_slice(&bytes[at..at + 8]);
            number
        };
        let envelope = &bytes[at::ENVELOPE..at::ENVELOPE + ENVELOPE_BYTES];
        let envelope = Envelope::from_bytes(envelope);
        let header = Self {
            envelope: envelope.ok_or(ArchiveProblem::Damaged { good: 0 })?,
            generation: u64::from_le_bytes(number(at::GENERATION)),
            sealed_at: i64::from_le_bytes(number(at::SEALED_AT)),
        };
        Ok((header, bytes))
    }
}

/// The version and what belongs to it: the cipher, the size of the pieces, and zeros.
fn version_part() -> [u8; 8] {
    let mut part = [0; 8];
    part[..2].copy_from_slice(&VERSION.to_le_bytes());
    part[2] = 1;
    part[3] = 16;
    part
}

fn failed(_: CryptoError) -> io::Error {
    io::Error::other(CryptoError::Failed)
}

/// Gives every piece its nonce: the prefix of the archive, the number of the piece, and
/// whether it is the last.
struct Pieces {
    key: LessSafeKey,
    header: [u8; HEADER_BYTES],
    next: u32,
}

impl Pieces {
    fn new(key: &DataKey, header: [u8; HEADER_BYTES]) -> Result<Self, CryptoError> {
        let salt = &header[at::SALT..at::SALT + SALT_BYTES];
        Ok(Self {
            key: key.for_archive(salt)?.cipher()?,
            header,
            next: 0,
        })
    }

    fn nonce(&mut self, is_last: bool) -> io::Result<Nonce> {
        let mut nonce = [0; NONCE_LEN];
        let prefix = &self.header[at::PREFIX..at::PREFIX + PREFIX_BYTES];
        nonce[..PREFIX_BYTES].copy_from_slice(prefix);
        nonce[PREFIX_BYTES..NONCE_LEN - 1].copy_from_slice(&self.next.to_be_bytes());
        nonce[NONCE_LEN - 1] = u8::from(is_last);
        // At 64 KiB each this is 256 TiB.
        let next = self.next.checked_add(1);
        self.next = next.ok_or_else(|| io::Error::from(io::ErrorKind::FileTooLarge))?;
        Ok(Nonce::assume_unique_for_key(nonce))
    }
}

/// Encrypts what is written into it. Without `finish` there is no archive.
pub struct Writer<W: Write> {
    into: W,
    pieces: Pieces,
    piece: Zeroizing<Vec<u8>>,
}

impl<W: Write> std::fmt::Debug for Writer<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Writer")
    }
}

impl<W: Write> Writer<W> {
    pub fn new(mut into: W, header: &Header, key: &DataKey) -> io::Result<Self> {
        if header.envelope.key_id != key.id {
            return Err(ArchiveProblem::OtherKey.into());
        }
        let mut bytes = [0; HEADER_BYTES];
        bytes[..MAGIC.len()].copy_from_slice(MAGIC);
        bytes[at::VERSION..at::GENERATION].copy_from_slice(&version_part());
        bytes[at::GENERATION..at::SEALED_AT].copy_from_slice(&header.generation.to_le_bytes());
        bytes[at::SEALED_AT..at::SALT].copy_from_slice(&header.sealed_at.to_le_bytes());
        rand::fill(&mut bytes[at::SALT..at::PREFIX + PREFIX_BYTES])
            .map_err(|_| failed(CryptoError::Failed))?;
        bytes[at::ENVELOPE..at::ENVELOPE + ENVELOPE_BYTES]
            .copy_from_slice(&header.envelope.to_bytes());
        into.write_all(&bytes)?;
        Ok(Self {
            into,
            pieces: Pieces::new(key, bytes).map_err(failed)?,
            piece: Zeroizing::new(Vec::with_capacity(PIECE + TAG)),
        })
    }

    fn put(&mut self, is_last: bool) -> io::Result<()> {
        let nonce = self.pieces.nonce(is_last)?;
        let header = Aad::from(&self.pieces.header[..]);
        self.pieces
            .key
            .seal_in_place_append_tag(nonce, header, &mut *self.piece)
            .map_err(|_| failed(CryptoError::Failed))?;
        self.into.write_all(&self.piece)?;
        self.piece.clear();
        Ok(())
    }

    /// The last piece is always shorter than the others, even if nothing is in it.
    pub fn finish(mut self) -> io::Result<W> {
        self.put(true)?;
        self.into.flush()?;
        Ok(self.into)
    }
}

impl<W: Write> Write for Writer<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let taken = bytes.len().min(PIECE - self.piece.len());
        self.piece.extend_from_slice(&bytes[..taken]);
        if self.piece.len() == PIECE {
            self.put(false)?;
        }
        Ok(taken)
    }

    /// What is left goes out in `finish`: a short piece would be the end.
    fn flush(&mut self) -> io::Result<()> {
        self.into.flush()
    }
}

/// Gives out only what has been checked.
pub struct Reader<R: Read> {
    from: R,
    pieces: Pieces,
    piece: Zeroizing<Vec<u8>>,
    /// How much of the piece has been given out.
    given: usize,
    good: u64,
    is_over: bool,
}

impl<R: Read> std::fmt::Debug for Reader<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Reader")
    }
}

impl<R: Read> Reader<R> {
    pub fn new(mut from: R, key: &DataKey) -> io::Result<(Header, Self)> {
        let (header, bytes) = Header::read(&mut from)?;
        if header.envelope.key_id != key.id {
            return Err(ArchiveProblem::OtherKey.into());
        }
        let reader = Self {
            from,
            pieces: Pieces::new(key, bytes).map_err(failed)?,
            piece: Zeroizing::new(Vec::with_capacity(PIECE + TAG)),
            given: 0,
            good: HEADER_BYTES as u64,
            is_over: false,
        };
        Ok((header, reader))
    }

    fn take_piece(&mut self) -> io::Result<()> {
        self.piece.clear();
        self.given = 0;
        let most = (PIECE + TAG) as u64;
        let length = (&mut self.from).take(most).read_to_end(&mut self.piece)?;
        self.is_over = length < PIECE + TAG;
        let nonce = self.pieces.nonce(self.is_over)?;
        let header = Aad::from(&self.pieces.header[..]);
        let opened = self
            .pieces
            .key
            .open_in_place(nonce, header, &mut self.piece);
        let opened = opened.map(|opened| opened.len());
        let opened = opened.map_err(|_| ArchiveProblem::Damaged { good: self.good })?;
        self.piece.truncate(opened);
        self.good += length as u64;
        Ok(())
    }
}

impl<R: Read> Read for Reader<R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        while self.given == self.piece.len() {
            if self.is_over {
                return Ok(0);
            }
            self.take_piece()?;
        }
        let ready = &self.piece[self.given..];
        let length = ready.len().min(into.len());
        into[..length].copy_from_slice(&ready[..length]);
        self.given += length;
        Ok(length)
    }
}

#[cfg(test)]
mod tests {
    use aead_stream::{DecryptorBE32, aead::KeyInit as _, aead::Payload};
    use aes_gcm::Aes256Gcm;

    use super::*;
    use crate::Key;
    use crate::password::Effort;

    fn sealed(content: &[u8]) -> (DataKey, Vec<u8>) {
        let (key, password) = (DataKey::random().unwrap(), Key::random().unwrap());
        let effort = Effort {
            memory_kib: 64,
            passes: 1,
            lanes: 1,
            salt: [7; 16],
        };
        let header = Header {
            envelope: Envelope::new(effort, &password, &key).unwrap(),
            generation: 3,
            sealed_at: 1_797_975_000_000,
        };
        let mut writer = Writer::new(Vec::new(), &header, &key).unwrap();
        writer.write_all(content).unwrap();
        (key, writer.finish().unwrap())
    }

    fn open(key: &DataKey, archive: &[u8]) -> Result<Vec<u8>, ArchiveProblem> {
        let problem = |error: io::Error| problem_in(&error).unwrap();
        let (_, mut reader) = Reader::new(archive, key).map_err(problem)?;
        let mut content = Vec::new();
        reader.read_to_end(&mut content).map_err(problem)?;
        Ok(content)
    }

    fn content(length: usize) -> Vec<u8> {
        (0..=250).cycle().take(length).collect()
    }

    #[test]
    fn any_length_comes_back_whole() {
        for length in [0, 1, PIECE - 1, PIECE, PIECE + 1, 3 * PIECE, 3 * PIECE + 5] {
            let content = content(length);
            let (key, archive) = sealed(&content);
            assert!(open(&key, &archive).unwrap() == content, "{length} bytes");
            let pieces = length / PIECE + 1;
            assert_eq!(archive.len(), HEADER_BYTES + length + pieces * TAG);
        }
    }

    /// The archive is not only readable by ourselves: another implementation of STREAM takes it.
    #[test]
    fn the_pieces_are_those_of_stream() {
        let content = content(2 * PIECE + 100);
        let (key, archive) = sealed(&content);
        let (header, pieces) = archive.split_at(HEADER_BYTES);
        let key = key.for_archive(&header[at::SALT..at::PREFIX]).unwrap();
        let cipher = Aes256Gcm::new_from_slice(key.expose()).unwrap();
        let prefix = &header[at::PREFIX..at::PREFIX + PREFIX_BYTES];
        let mut stream = DecryptorBE32::from_aead(cipher, prefix.try_into().unwrap());
        let piece = |msg| Payload { msg, aad: header };
        let (first, rest) = pieces.split_at(PIECE + TAG);
        let (second, last) = rest.split_at(PIECE + TAG);
        let mut read = stream.decrypt_next(piece(first)).unwrap();
        read.extend(stream.decrypt_next(piece(second)).unwrap());
        read.extend(stream.decrypt_last(piece(last)).unwrap());
        assert!(read == content);
    }

    #[test]
    fn a_changed_or_cut_archive_does_not_open() {
        let (key, archive) = sealed(&content(2 * PIECE + 100));
        for at in [
            at::GENERATION,
            at::SEALED_AT,
            at::SALT,
            at::PREFIX,
            at::ENVELOPE + ENVELOPE_BYTES,
            HEADER_BYTES,
            HEADER_BYTES + PIECE + TAG,
            archive.len() - 1,
        ] {
            let mut changed = archive.clone();
            changed[at] ^= 1;
            let problem = open(&key, &changed).unwrap_err();
            assert!(matches!(problem, ArchiveProblem::Damaged { .. }), "{at}");
        }
        let whole = HEADER_BYTES + PIECE + TAG;
        for length in [HEADER_BYTES, whole, whole + 7, archive.len() - 1] {
            let problem = open(&key, &archive[..length]).unwrap_err();
            assert!(
                matches!(problem, ArchiveProblem::Damaged { .. }),
                "{length}"
            );
        }
        let longer = [&archive[..], b"more"].concat();
        assert!(open(&key, &longer).is_err());
        // The two whole pieces change places.
        let (head, pieces) = archive.split_at(HEADER_BYTES);
        let (one, rest) = pieces.split_at(PIECE + TAG);
        let (two, last) = rest.split_at(PIECE + TAG);
        let swapped = [head, two, one, last].concat();
        assert_eq!(
            open(&key, &swapped),
            Err(ArchiveProblem::Damaged {
                good: HEADER_BYTES as u64
            })
        );
    }

    #[test]
    fn a_stranger_is_told_apart_from_damage() {
        let (key, archive) = sealed(b"content");
        let other = DataKey::random().unwrap();
        assert_eq!(open(&other, &archive), Err(ArchiveProblem::OtherKey));
        assert_eq!(open(&key, b"short"), Err(ArchiveProblem::NotOne));
        assert_eq!(open(&key, &[0; 300]), Err(ArchiveProblem::NotOne));
        let mut newer = archive;
        newer[at::VERSION] = 2;
        assert_eq!(open(&key, &newer), Err(ArchiveProblem::Newer));
    }
}
