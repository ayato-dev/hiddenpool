//! VPN tunnels: `WireGuard`, and `AmneziaWG`, which is `WireGuard` that does not look like it
//! (03 §5.5, §5.6).

use std::fmt;
use std::net::IpAddr;
use std::num::NonZeroU16;
use std::ops::RangeInclusive;
use std::str::FromStr;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::Password;
use crate::host::Host;
use crate::secret::Secret;

pub const MOST_PEERS: usize = 16;
pub const MOST_ADDRESSES: usize = 8;
pub const MOST_DNS: usize = 4;
pub const MTU: RangeInclusive<u16> = 1280..=1500;
pub const USUAL_MTU: u16 = 1420;
/// Nothing sent to hide a handshake may be longer: it would be cut into pieces on the way.
const LONGEST_JUNK: u16 = 1280;
const INIT: u16 = 148;
const RESPONSE: u16 = 92;
const COOKIE: u16 = 64;

/// A public key.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(into = "String", try_from = "String")]
pub struct PublicKey(pub [u8; 32]);

/// A private or a shared key.
pub type SecretKey = Secret<[u8; 32]>;

/// 32 bytes in base64, as `wg` writes keys.
pub fn read_key(text: &str) -> Option<[u8; 32]> {
    let bytes = Zeroizing::new(STANDARD.decode(text.trim()).ok()?);
    bytes.as_slice().try_into().ok()
}

impl fmt::Display for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&STANDARD.encode(self.0))
    }
}

impl fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PublicKey({self})")
    }
}

impl From<PublicKey> for String {
    fn from(key: PublicKey) -> Self {
        key.to_string()
    }
}

impl TryFrom<String> for PublicKey {
    type Error = TunnelProblem;

    fn try_from(text: String) -> Result<Self, TunnelProblem> {
        read_key(&text).map(Self).ok_or(TunnelProblem::Key)
    }
}

/// Addresses with the same beginning: `10.0.0.0/8`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(into = "String", try_from = "String")]
pub struct Net {
    /// As it was written: `10.66.0.2/24` keeps its 2.
    pub ip: IpAddr,
    pub bits: u8,
}

impl Net {
    #[must_use]
    pub fn contains(&self, ip: IpAddr) -> bool {
        match (self.ip, ip) {
            (IpAddr::V4(net), IpAddr::V4(ip)) => {
                same_start(net.to_bits().into(), ip.to_bits().into(), 32, self.bits)
            }
            (IpAddr::V6(net), IpAddr::V6(ip)) => {
                same_start(net.to_bits(), ip.to_bits(), 128, self.bits)
            }
            _ => false,
        }
    }

    /// Whether there is an address in both.
    fn meets(&self, other: &Self) -> bool {
        let (wide, narrow) = if self.bits <= other.bits {
            (self, other)
        } else {
            (other, self)
        };
        wide.contains(narrow.ip)
    }
}

fn same_start(one: u128, other: u128, width: u32, bits: u8) -> bool {
    let shift = width - u32::from(bits);
    shift == 128 || (one >> shift) == (other >> shift)
}

impl fmt::Display for Net {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.ip, self.bits)
    }
}

impl FromStr for Net {
    type Err = TunnelProblem;

    /// Without a length it is a single address.
    fn from_str(text: &str) -> Result<Self, TunnelProblem> {
        let (ip, bits) = match text.split_once('/') {
            Some((ip, bits)) => (ip, Some(bits)),
            None => (text, None),
        };
        let ip: IpAddr = ip.trim().parse().map_err(|_| TunnelProblem::Address)?;
        let width = if ip.is_ipv4() { 32 } else { 128 };
        let bits = match bits {
            Some(bits) => bits.trim().parse().map_err(|_| TunnelProblem::Address)?,
            None => width,
        };
        (bits <= width)
            .then_some(Self { ip, bits })
            .ok_or(TunnelProblem::Address)
    }
}

impl From<Net> for String {
    fn from(net: Net) -> Self {
        net.to_string()
    }
}

impl TryFrom<String> for Net {
    type Error = TunnelProblem;

    fn try_from(text: String) -> Result<Self, TunnelProblem> {
        text.parse()
    }
}

/// Everything about a tunnel that is not secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Tunnel {
    /// Ours inside the tunnel.
    pub addresses: Vec<Net>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dns: Vec<IpAddr>,
    pub mtu: u16,
    pub peers: Vec<Peer>,
    /// `AmneziaWG`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<Mask>,
}

/// A server of the tunnel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Peer {
    pub public_key: PublicKey,
    pub host: Host,
    pub port: NonZeroU16,
    /// Where this server leads.
    pub allowed: Vec<Net>,
    /// Seconds between the packets that keep the way open; 0 for none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub keepalive: u16,
}

#[allow(clippy::trivially_copy_pass_by_ref, reason = "serde asks for it")]
fn is_zero(number: &u16) -> bool {
    *number == 0
}

/// The secrets of a tunnel.
#[derive(Debug)]
pub struct TunnelKeys {
    pub private: SecretKey,
    /// For each peer in turn.
    pub shared: Vec<Option<SecretKey>>,
}

impl TunnelKeys {
    /// One text for the vault: the private key and then a line for each peer, empty when they
    /// share no key.
    #[must_use]
    pub fn write(&self) -> Password {
        let mut text = Zeroizing::new(STANDARD.encode(self.private.expose()));
        for shared in &self.shared {
            text.push('\n');
            if let Some(shared) = shared {
                STANDARD.encode_string(shared.expose(), &mut text);
            }
        }
        Password::new(text.to_string())
    }

    pub fn read(text: &str, peers: usize) -> Result<Self, TunnelProblem> {
        let mut lines = text.split('\n');
        let key = |line: &str| read_key(line).map(Secret::new).ok_or(TunnelProblem::Key);
        let private = key(lines.next().unwrap_or_default())?;
        let shared = lines.map(|line| (!line.is_empty()).then(|| key(line)).transpose());
        let shared: Vec<Option<SecretKey>> = shared.collect::<Result<_, _>>()?;
        (shared.len() == peers)
            .then_some(Self { private, shared })
            .ok_or(TunnelProblem::Key)
    }
}

/// How `AmneziaWG` hides its packets.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Mask {
    /// Packets of rubbish before a handshake and their lengths.
    pub junk_count: u8,
    pub junk_least: u16,
    pub junk_most: u16,
    /// Rubbish in front of the four kinds of packets.
    pub padding: [u16; 4],
    /// The number at the beginning of each kind, or a range to take one from.
    pub kinds: [Kind; 4],
    /// Packets that look like another protocol, sent before a handshake.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub signatures: Vec<Signature>,
}

/// From the first number to the last one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Kind(pub u32, pub u32);

impl Kind {
    #[must_use]
    pub fn contains(self, number: u32) -> bool {
        (self.0..=self.1).contains(&number)
    }
}

/// `<b 0xc600><r 64>`: what a made-up packet consists of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(into = "String", try_from = "String")]
pub struct Signature(pub Vec<Piece>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Bytes(Vec<u8>),
    /// So many bytes, letters or digits by chance.
    Random(u16),
    Letters(u16),
    Digits(u16),
    /// Seconds since 1970, four bytes.
    Time,
}

impl Signature {
    #[must_use]
    pub fn length(&self) -> usize {
        let pieces = self.0.iter();
        let lengths = pieces.map(|piece| match piece {
            Piece::Bytes(bytes) => bytes.len(),
            Piece::Random(count) | Piece::Letters(count) | Piece::Digits(count) => {
                usize::from(*count)
            }
            Piece::Time => 4,
        });
        lengths.sum()
    }
}

impl FromStr for Signature {
    type Err = TunnelProblem;

    fn from_str(text: &str) -> Result<Self, TunnelProblem> {
        let mut pieces = Vec::new();
        let mut rest = text.trim();
        while let Some(start) = rest.strip_prefix('<') {
            let (piece, after) = start.split_once('>').ok_or(TunnelProblem::Signature)?;
            rest = after.trim_start();
            let (name, value) = piece.split_once(' ').unwrap_or((piece, ""));
            let count = || value.trim().parse().map_err(|_| TunnelProblem::Signature);
            pieces.push(match name {
                "b" => Piece::Bytes(from_hex(value.trim()).ok_or(TunnelProblem::Signature)?),
                "r" => Piece::Random(count()?),
                "rc" => Piece::Letters(count()?),
                "rd" => Piece::Digits(count()?),
                "t" => Piece::Time,
                _ => return Err(TunnelProblem::Signature),
            });
        }
        let signature = Self(pieces);
        let fits = signature.length() <= LONGEST_JUNK.into();
        (rest.is_empty() && fits && !signature.0.is_empty())
            .then_some(signature)
            .ok_or(TunnelProblem::Signature)
    }
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    let text = text.strip_prefix("0x").unwrap_or(text);
    if text.is_empty() || !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok())
        .collect()
}

impl fmt::Display for Signature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for piece in &self.0 {
            match piece {
                Piece::Bytes(bytes) => {
                    f.write_str("<b 0x")?;
                    for byte in bytes {
                        write!(f, "{byte:02x}")?;
                    }
                    f.write_str(">")?;
                }
                Piece::Random(count) => write!(f, "<r {count}>")?,
                Piece::Letters(count) => write!(f, "<rc {count}>")?,
                Piece::Digits(count) => write!(f, "<rd {count}>")?,
                Piece::Time => f.write_str("<t>")?,
            }
        }
        Ok(())
    }
}

impl From<Signature> for String {
    fn from(signature: Signature) -> Self {
        signature.to_string()
    }
}

impl TryFrom<String> for Signature {
    type Error = TunnelProblem;

    fn try_from(text: String) -> Result<Self, TunnelProblem> {
        text.parse()
    }
}

/// What is wrong with a tunnel as it was written down.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, thiserror::Error,
)]
#[serde(rename_all = "snake_case")]
pub enum TunnelProblem {
    #[error("a key must be 32 bytes in base64")]
    Key,
    #[error("not an address or a network")]
    Address,
    #[error("the tunnel needs one to eight addresses of its own")]
    NoAddress,
    #[error("at most four servers of names")]
    TooManyDns,
    #[error("the size of packets must be from 1280 to 1500")]
    Mtu,
    #[error("the tunnel needs one to sixteen servers, each with a key of its own")]
    Peers,
    #[error("a server leads nowhere")]
    NoAllowed,
    #[error("two servers lead to the same addresses")]
    AllowedTwice,
    #[error("the rubbish before a handshake is too long")]
    Junk,
    #[error("two kinds of packets look the same")]
    KindsMeet,
    #[error("a made-up packet is not written as it should be")]
    Signature,
}

impl Tunnel {
    pub fn check(&self) -> Result<(), TunnelProblem> {
        if self.addresses.is_empty() || self.addresses.len() > MOST_ADDRESSES {
            return Err(TunnelProblem::NoAddress);
        }
        if self.dns.len() > MOST_DNS {
            return Err(TunnelProblem::TooManyDns);
        }
        if !MTU.contains(&self.mtu) {
            return Err(TunnelProblem::Mtu);
        }
        if self.peers.is_empty() || self.peers.len() > MOST_PEERS {
            return Err(TunnelProblem::Peers);
        }
        for (ix, peer) in self.peers.iter().enumerate() {
            if peer.allowed.is_empty() {
                return Err(TunnelProblem::NoAllowed);
            }
            for other in &self.peers[ix + 1..] {
                if other.public_key == peer.public_key {
                    return Err(TunnelProblem::Peers);
                }
                // The longer beginning wins, so only the same network twice is a riddle.
                let same = |net: &Net| {
                    let mut others = other.allowed.iter();
                    others.any(|other| other.bits == net.bits && net.meets(other))
                };
                if peer.allowed.iter().any(same) {
                    return Err(TunnelProblem::AllowedTwice);
                }
            }
        }
        self.mask.as_ref().map_or(Ok(()), Mask::check)
    }

    /// Whether the tunnel leads to `ip` at all.
    #[must_use]
    pub fn leads_to(&self, ip: IpAddr) -> bool {
        self.has_address_like(ip) && self.peers.iter().any(|peer| peer.leads_to(ip))
    }

    /// Whether we have an address of the same kind inside.
    #[must_use]
    pub fn has_address_like(&self, ip: IpAddr) -> bool {
        let mut own = self.addresses.iter();
        own.any(|own| own.ip.is_ipv4() == ip.is_ipv4())
    }
}

impl Peer {
    #[must_use]
    pub fn leads_to(&self, ip: IpAddr) -> bool {
        self.allowed.iter().any(|net| net.contains(ip))
    }
}

impl Mask {
    fn check(&self) -> Result<(), TunnelProblem> {
        let [init, response, cookie, data] = self.padding;
        let junk_fits = self.junk_count <= 128
            && self.junk_least <= self.junk_most
            && self.junk_most <= LONGEST_JUNK
            && init <= LONGEST_JUNK - INIT
            && response <= LONGEST_JUNK - RESPONSE
            && cookie <= LONGEST_JUNK - COOKIE
            && data <= 64
            && self.signatures.len() <= 5;
        if !junk_fits {
            return Err(TunnelProblem::Junk);
        }
        // Kinds are told by their lengths and numbers.
        let lengths = [init + INIT, response + RESPONSE, cookie + COOKIE];
        let same_length =
            lengths[0] == lengths[1] || lengths[1] == lengths[2] || lengths[0] == lengths[2];
        let backwards = self.kinds.iter().any(|kind| kind.0 > kind.1);
        let meet = (0..4).any(|one| {
            (one + 1..4).any(|other| {
                let (one, other) = (self.kinds[one], self.kinds[other]);
                one.0 <= other.1 && other.0 <= one.1
            })
        });
        if same_length || backwards || meet {
            return Err(TunnelProblem::KindsMeet);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tunnel() -> Tunnel {
        Tunnel {
            addresses: vec!["10.66.0.2/32".parse().unwrap()],
            dns: vec!["10.66.0.1".parse().unwrap()],
            mtu: USUAL_MTU,
            peers: vec![Peer {
                public_key: PublicKey([7; 32]),
                host: "wg.example.com".parse().unwrap(),
                port: NonZeroU16::new(51820).unwrap(),
                allowed: vec!["0.0.0.0/0".parse().unwrap()],
                keepalive: 0,
            }],
            mask: None,
        }
    }

    #[test]
    fn networks_hold_what_begins_like_them() {
        let net = |text: &str| text.parse::<Net>().unwrap();
        for (inside, ip) in [
            ("10.0.0.0/8", "10.255.0.1"),
            ("10.66.0.2/24", "10.66.0.200"),
            ("0.0.0.0/0", "9.9.9.9"),
            ("::/0", "2001:db8::1"),
            ("fd00::/8", "fd12::1"),
            ("1.1.1.1", "1.1.1.1"),
        ] {
            assert!(net(inside).contains(ip.parse().unwrap()), "{inside} {ip}");
        }
        for (outside, ip) in [
            ("10.0.0.0/8", "11.0.0.1"),
            ("0.0.0.0/0", "::1"),
            ("1.1.1.1/32", "1.1.1.2"),
        ] {
            assert!(
                !net(outside).contains(ip.parse().unwrap()),
                "{outside} {ip}"
            );
        }
        for wrong in ["", "10.0.0.0/33", "::/129", "10.0.0/8", "a/8", "1.1.1.1/-1"] {
            assert_eq!(wrong.parse::<Net>(), Err(TunnelProblem::Address), "{wrong}");
        }
    }

    #[test]
    fn a_tunnel_that_cannot_work_is_refused() {
        assert_eq!(tunnel().check(), Ok(()));
        let broken = |spoil: fn(&mut Tunnel)| {
            let mut tunnel = tunnel();
            spoil(&mut tunnel);
            tunnel.check().unwrap_err()
        };
        assert_eq!(broken(|t| t.addresses.clear()), TunnelProblem::NoAddress);
        assert_eq!(broken(|t| t.mtu = 1200), TunnelProblem::Mtu);
        assert_eq!(broken(|t| t.peers.clear()), TunnelProblem::Peers);
        assert_eq!(
            broken(|t| t.peers[0].allowed.clear()),
            TunnelProblem::NoAllowed
        );
        assert_eq!(
            broken(|t| t.peers.push(t.peers[0].clone())),
            TunnelProblem::Peers
        );
        let twice = broken(|t| {
            let mut second = t.peers[0].clone();
            second.public_key = PublicKey([8; 32]);
            t.peers.push(second);
        });
        assert_eq!(twice, TunnelProblem::AllowedTwice);
    }

    #[test]
    fn a_mask_whose_packets_can_be_told_apart_is_good() {
        let mask = Mask {
            junk_count: 4,
            junk_least: 40,
            junk_most: 70,
            padding: [52, 94, 0, 0],
            kinds: [Kind(11, 11), Kind(12, 12), Kind(13, 13), Kind(14, 14)],
            signatures: vec!["<b 0xc600><r 64><t>".parse().unwrap()],
        };
        assert_eq!(mask.check(), Ok(()));
        // 0 + 148 and 56 + 92.
        let same = Mask {
            padding: [0, 56, 0, 0],
            ..mask.clone()
        };
        assert_eq!(same.check(), Err(TunnelProblem::KindsMeet));
        let meet = Mask {
            kinds: [Kind(1, 5), Kind(5, 9), Kind(13, 13), Kind(14, 14)],
            ..mask.clone()
        };
        assert_eq!(meet.check(), Err(TunnelProblem::KindsMeet));
        let long = Mask {
            junk_most: 1281,
            ..mask
        };
        assert_eq!(long.check(), Err(TunnelProblem::Junk));
    }

    #[test]
    fn a_signature_is_read_and_written() {
        let text = "<b 0xc6000001><r 64><rc 3><rd 2><t>";
        let signature: Signature = text.parse().unwrap();
        assert_eq!(
            (signature.length(), signature.to_string().as_str()),
            (77, text)
        );
        for wrong in [
            "",
            "<b 0xc>",
            "<b>",
            "<x 4>",
            "<r 4",
            "<r 1281>",
            "<r 4> tail",
            "<b 0xzz>",
        ] {
            assert_eq!(
                wrong.parse::<Signature>(),
                Err(TunnelProblem::Signature),
                "{wrong}"
            );
        }
    }

    #[test]
    fn a_tunnel_goes_through_json() {
        let json = serde_json::to_value(tunnel()).unwrap();
        assert_eq!(json["addresses"][0], "10.66.0.2/32");
        assert_eq!(serde_json::from_value::<Tunnel>(json).unwrap(), tunnel());
    }
}
