//! `AmneziaWG`: the packets of `WireGuard` in clothes a censor does not know (03 §5.6).
//!
//! The core speaks plain `WireGuard`. Its packets are dressed on their way out and undressed
//! on their way in. A changed kind makes the first of the two checksums of a handshake wrong,
//! so it is counted anew. The second one is needed only by a server under load, which sends a
//! cookie for it; the cookie is kept here, because the core would count with other bytes.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use blake2::digest::consts::U16;
use blake2::digest::{Digest as _, KeyInit, Mac as _};
use blake2::{Blake2s256, Blake2sMac};
use chacha20poly1305::aead::{Aead as _, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hp_domain::route::tunnel::{Kind, Mask, Piece, Signature};

use super::random;

const INIT: usize = 148;
const RESPONSE: usize = 92;
const COOKIE: usize = 64;
const DATA: usize = 32;
const MAC: usize = 16;
const COOKIE_LIVES: Duration = Duration::from_secs(120);

const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";

type Checksum = [u8; MAC];

/// Dresses the packets of one server.
pub struct Wardrobe {
    mask: Mask,
    /// `BLAKE2s("mac1----" || key)` of the server and of ours.
    theirs: [u8; 32],
    ours: [u8; 32],
    cookie_key: [u8; 32],
    cookie: Option<(Checksum, Instant)>,
    /// The first checksum of the last handshake we have sent: a cookie answers to it.
    last_mac: Checksum,
}

impl Wardrobe {
    pub fn new(mask: Mask, server: &[u8; 32], own: &[u8; 32]) -> Self {
        Self {
            mask,
            theirs: labelled(b"mac1----", server),
            ours: labelled(b"mac1----", own),
            cookie_key: labelled(b"cookie--", server),
            cookie: None,
            last_mac: [0; MAC],
        }
    }

    /// What to send instead of `packet`, one datagram after another.
    pub fn dress(&mut self, packet: &[u8]) -> Vec<Vec<u8>> {
        let mut datagrams = Vec::new();
        let kind = packet.first().copied().unwrap_or_default();
        let Some(ix) = usize::from(kind).checked_sub(1).filter(|ix| *ix < 4) else {
            return datagrams;
        };
        if kind == 1 {
            datagrams.extend(self.mask.signatures.iter().map(made_up));
            let (least, most) = (self.mask.junk_least, self.mask.junk_most);
            let junk = (0..self.mask.junk_count).map(|_| rubbish(between(least, most)));
            datagrams.extend(junk.filter(|junk| !junk.is_empty()));
        }
        let mut dressed = rubbish(self.mask.padding[ix]);
        let start = dressed.len();
        dressed.extend(packet);
        let packet = &mut dressed[start..];
        let Kind(first, last) = self.mask.kinds[ix];
        packet[..4].copy_from_slice(&between(first, last).to_le_bytes());
        match kind {
            1 => self.last_mac = self.sign(packet, INIT),
            2 => self.last_mac = self.sign(packet, RESPONSE),
            _ => {}
        }
        datagrams.push(dressed);
        datagrams
    }

    /// Counts both checksums at the end of a handshake. Returns the first one.
    fn sign(&self, packet: &mut [u8], length: usize) -> Checksum {
        let (first, second) = (length - 2 * MAC, length - MAC);
        if packet.len() != length {
            return [0; MAC];
        }
        let mac = checksum(&self.theirs, &packet[..first]);
        packet[first..second].copy_from_slice(&mac);
        let fresh = self
            .cookie
            .filter(|(_, since)| since.elapsed() < COOKIE_LIVES);
        let second_mac = fresh.map_or([0; MAC], |(cookie, _)| checksum(&cookie, &packet[..second]));
        packet[second..].copy_from_slice(&second_mac);
        mac
    }

    /// The packet of plain `WireGuard` inside `datagram`. `None` when there is none, or when
    /// it was only for us.
    pub fn undress(&mut self, datagram: &mut [u8]) -> Option<(usize, usize)> {
        let length = datagram.len();
        let is = |ix: usize| {
            let start = usize::from(self.mask.padding[ix]);
            let kind = datagram.get(start..start + 4)?.try_into().ok()?;
            self.mask.kinds[ix]
                .contains(u32::from_le_bytes(kind))
                .then_some(start)
        };
        // A response, a cookie and a greeting are told by their exact lengths.
        let exact = [(1, RESPONSE), (2, COOKIE), (0, INIT)];
        let found = exact.into_iter().find_map(|(ix, size)| {
            (length == usize::from(self.mask.padding[ix]) + size)
                .then(|| is(ix))
                .flatten()
                .map(|start| (ix, start))
        });
        let data = || {
            (length >= usize::from(self.mask.padding[3]) + DATA)
                .then(|| is(3))
                .flatten()
                .map(|start| (3, start))
        };
        let (ix, start) = found.or_else(data)?;
        let packet = &mut datagram[start..];
        let kind = u32::try_from(ix + 1).ok()?;
        packet[..4].copy_from_slice(&kind.to_le_bytes());
        if ix == 2 {
            self.take_cookie(packet);
            return None;
        }
        if ix < 2 {
            // The core checks the first checksum of whatever begins a talk.
            let first = packet.len() - 2 * MAC;
            let mac = checksum(&self.ours, &packet[..first]);
            packet[first..first + MAC].copy_from_slice(&mac);
        }
        Some((start, length))
    }

    /// kind(4) receiver(4) nonce(24) cookie(16 + 16)
    fn take_cookie(&mut self, packet: &[u8]) {
        let sealed = Payload {
            msg: &packet[32..],
            aad: &self.last_mac,
        };
        let key = XChaCha20Poly1305::new(&self.cookie_key.into());
        if let Ok(cookie) = key.decrypt(XNonce::from_slice(&packet[8..32]), sealed)
            && let Ok(cookie) = cookie.try_into()
        {
            self.cookie = Some((cookie, Instant::now()));
        }
    }
}

fn labelled(label: &[u8], key: &[u8; 32]) -> [u8; 32] {
    Blake2s256::new()
        .chain_update(label)
        .chain_update(key)
        .finalize()
        .into()
}

fn checksum(key: &[u8], bytes: &[u8]) -> Checksum {
    // Keys of 16 and 32 bytes both fit.
    let mac = <Blake2sMac<U16> as KeyInit>::new_from_slice(key);
    mac.map_or([0; MAC], |mac| {
        mac.chain_update(bytes).finalize().into_bytes().into()
    })
}

fn rubbish(length: u16) -> Vec<u8> {
    let mut bytes = vec![0; length.into()];
    super::fill(&mut bytes);
    bytes
}

/// Any number from `least` to `most`.
fn between<N: Into<u64> + TryFrom<u64> + Copy>(least: N, most: N) -> N {
    let (from, to) = (least.into(), most.into());
    let number = from + u64::from_le_bytes(random()) % (to - from + 1);
    N::try_from(number).unwrap_or(least)
}

fn made_up(signature: &Signature) -> Vec<u8> {
    let mut packet = Vec::with_capacity(signature.length());
    let pick = |from: &[u8], count: u16| -> Vec<u8> {
        let last = from.len() as u64 - 1;
        (0..count)
            .map(|_| from[usize::try_from(between(0, last)).unwrap_or_default()])
            .collect()
    };
    for piece in &signature.0 {
        match piece {
            Piece::Bytes(bytes) => packet.extend(bytes),
            Piece::Random(count) => packet.extend(rubbish(*count)),
            Piece::Letters(count) => packet.extend(pick(LETTERS, *count)),
            Piece::Digits(count) => packet.extend(pick(b"0123456789", *count)),
            Piece::Time => {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default();
                #[expect(clippy::cast_possible_truncation, reason = "the format has four bytes")]
                packet.extend((now.as_secs() as u32).to_be_bytes());
            }
        }
    }
    packet
}
