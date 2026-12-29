//! What a browser says first to a site: a `ClientHello` with the name of the site in it.

use std::io;

use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;

use super::Trick;

/// What a TLS record with a part of a handshake begins with.
const HANDSHAKE: u8 = 22;
/// The kind, the version and the length of a record.
pub const HEAD: usize = 5;
/// No record is longer.
const LONGEST: usize = HEAD + (1 << 14);

#[derive(Debug, Default)]
pub struct Words {
    pub bytes: Vec<u8>,
    /// The middle of the name, counted from the beginning. `None`: there is nothing to hide.
    pub middle: Option<usize>,
}

impl Words {
    /// Reads until the first record is whole. What does not look like TLS is taken as it comes.
    pub async fn read(browser: &mut (impl AsyncRead + Unpin), name: &str) -> io::Result<Self> {
        let mut bytes = Vec::with_capacity(LONGEST);
        while !is_whole(&bytes) {
            if browser.read_buf(&mut bytes).await? == 0 {
                break;
            }
        }
        let middle = record(&bytes).and_then(|record| middle_of(record, name));
        Ok(Self { bytes, middle })
    }

    pub fn has_name(&self) -> bool {
        self.middle.is_some()
    }

    /// Says them to the site, with a `trick` or as they are.
    pub async fn say(&self, site: &mut TcpStream, trick: Option<Trick>) -> io::Result<()> {
        match trick.zip(self.middle) {
            Some((trick, middle)) => trick.play(site, &self.bytes, middle).await,
            None => site.write_all(&self.bytes).await,
        }
    }
}

/// The length of the first record together with its head, once it is known.
pub fn length(bytes: &[u8]) -> Option<usize> {
    let length = bytes.get(3..HEAD)?;
    Some(HEAD + usize::from(u16::from_be_bytes([length[0], length[1]])))
}

fn is_whole(bytes: &[u8]) -> bool {
    match bytes.first() {
        None => false,
        Some(&HANDSHAKE) => length(bytes).is_some_and(|length| bytes.len() >= length.min(LONGEST)),
        Some(_) => true,
    }
}

/// The first record, if it is whole and belongs to a handshake.
fn record(bytes: &[u8]) -> Option<&[u8]> {
    if bytes.first() != Some(&HANDSHAKE) {
        return None;
    }
    bytes.get(..length(bytes)?)
}

/// The middle of the longest part of the name: that is what a filter looks for, and no rule about
/// the rest of it finds anything either.
fn middle_of(record: &[u8], name: &str) -> Option<usize> {
    let name = name.as_bytes();
    if name.is_empty() {
        return None;
    }
    let begin = record
        .windows(name.len())
        .position(|part| part.eq_ignore_ascii_case(name))?;
    let mut parts = name.split(|byte| *byte == b'.');
    let mut at = 0;
    let mut longest = (0, 0);
    for part in parts.by_ref() {
        if part.len() > longest.1 {
            longest = (at, part.len());
        }
        at += part.len() + 1;
    }
    Some(begin + longest.0 + longest.1.div_ceil(2))
}
