//! Files of `WireGuard` and `AmneziaWG`: what a provider gives a person (03 §9.4).

use std::net::IpAddr;
use std::num::NonZeroU16;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::Password;
use super::tunnel::{
    Kind, Mask, Net, Peer, PublicKey, Signature, Tunnel, TunnelKeys, TunnelProblem, USUAL_MTU,
    read_key,
};
use crate::host::Host;
use crate::secret::Secret;

/// A file with a tunnel in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conf {
    pub tunnel: Tunnel,
    /// The keys, as [`TunnelKeys::read`] takes them.
    pub keys: Password,
}

/// What is wrong with a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, thiserror::Error)]
#[serde(tag = "problem", rename_all = "snake_case")]
pub enum ConfProblem {
    #[error("{key} is missing")]
    Missing { key: String },
    #[error("line {row}: {key} is not right")]
    Value { row: usize, key: String },
    #[error("line {row} is not a part of such a file")]
    Line { row: usize },
    /// `AmneziaWG` 3 hides more than we can.
    #[error("{key} belongs to a newer version of AmneziaWG")]
    TooNew { key: String },
    #[error("{reason}")]
    Tunnel { reason: TunnelProblem },
}

impl From<TunnelProblem> for ConfProblem {
    fn from(reason: TunnelProblem) -> Self {
        Self::Tunnel { reason }
    }
}

/// Keys of `AmneziaWG` 3: a server that wants them does not talk to an older client.
const NEWER: [&str; 9] = [
    "headerprotectionkey",
    "contentpaddingaddition",
    "rekeyaftertime",
    "rekeytimeout",
    "rejectaftertime",
    "keepalivetimeout",
    "maxhandshakeattempts",
    "randomtrailers",
    "disablecookies",
];
/// For whoever does not say it, in seconds: without a sign of life a tunnel falls silent behind
/// the routers of most homes.
const USUAL_KEEPALIVE: u16 = 25;
/// The kinds plain `WireGuard` has.
const PLAIN: [Kind; 4] = [Kind(1, 1), Kind(2, 2), Kind(3, 3), Kind(4, 4)];

/// Whether a text is such a file and not a list of proxies.
#[must_use]
pub fn is_conf(text: &str) -> bool {
    text.lines()
        .any(|line| clean(line).eq_ignore_ascii_case("[interface]"))
}

/// Without the mark some editors put first, and without the comment.
fn clean(line: &str) -> &str {
    let line = line.trim_start_matches('\u{feff}');
    line.split(['#', ';']).next().unwrap_or(line).trim()
}

#[derive(Default)]
struct Draft {
    private: Option<Secret<[u8; 32]>>,
    addresses: Vec<Net>,
    dns: Vec<IpAddr>,
    mtu: Option<u16>,
    mask: Mask,
    has_mask: bool,
    peers: Vec<PeerDraft>,
}

#[derive(Default)]
struct PeerDraft {
    public_key: Option<PublicKey>,
    shared: Option<Secret<[u8; 32]>>,
    endpoint: Option<(Host, NonZeroU16)>,
    allowed: Vec<Net>,
    keepalive: Option<u16>,
}

pub fn parse_conf(text: &str) -> Result<Conf, ConfProblem> {
    let mut draft = Draft {
        mask: Mask {
            kinds: PLAIN,
            ..Mask::default()
        },
        ..Draft::default()
    };
    let mut section = "";
    for (number, line) in (1..).zip(text.lines()) {
        let line = clean(line);
        if line.is_empty() {
            continue;
        }
        if line.eq_ignore_ascii_case("[interface]") {
            section = "interface";
            continue;
        }
        if line.eq_ignore_ascii_case("[peer]") {
            section = "peer";
            draft.peers.push(PeerDraft::default());
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .ok_or(ConfProblem::Line { row: number })?;
        let (key, value) = (key.trim(), value.trim());
        let name = key.to_ascii_lowercase();
        if NEWER.contains(&name.as_str()) {
            return Err(ConfProblem::TooNew {
                key: key.to_owned(),
            });
        }
        let taken = match (section, draft.peers.last_mut()) {
            ("interface", _) => draft.interface(&name, value),
            ("peer", Some(peer)) => peer.take(&name, value),
            _ => return Err(ConfProblem::Line { row: number }),
        };
        taken.ok_or_else(|| ConfProblem::Value {
            row: number,
            key: key.to_owned(),
        })?;
    }
    draft.finish()
}

/// Every value of a list, or nothing when one of them is wrong.
fn list<T>(value: &str, read: impl Fn(&str) -> Option<T>) -> Option<Vec<T>> {
    let parts = value.split(',').map(str::trim);
    parts.filter(|part| !part.is_empty()).map(read).collect()
}

impl Draft {
    /// `None`: the value is wrong. A key that means nothing to us is passed over: those of
    /// `wg-quick` change the system, and there is nothing in the system to change.
    fn interface(&mut self, key: &str, value: &str) -> Option<()> {
        match key {
            "privatekey" => self.private = Some(Secret::new(read_key(value)?)),
            "address" => self
                .addresses
                .extend(list(value, |net| net.parse::<Net>().ok())?),
            // Domains to search in stand here as well; they are of no use to a browser.
            "dns" => {
                let servers = list(value, |ip| Some(ip.parse::<IpAddr>().ok()))?;
                self.dns.extend(servers.into_iter().flatten());
            }
            "mtu" => self.mtu = Some(value.parse().ok()?),
            _ => return self.mask(key, value),
        }
        Some(())
    }

    fn mask(&mut self, key: &str, value: &str) -> Option<()> {
        let mask = &mut self.mask;
        let digit = |key: &str| key.as_bytes()[1].checked_sub(b'1').map(usize::from);
        match key {
            "jc" => mask.junk_count = value.parse().ok()?,
            "jmin" => mask.junk_least = value.parse().ok()?,
            "jmax" => mask.junk_most = value.parse().ok()?,
            "s1" | "s2" | "s3" | "s4" => mask.padding[digit(key)?] = value.parse().ok()?,
            "h1" | "h2" | "h3" | "h4" => {
                let (from, to) = value.split_once('-').unwrap_or((value, value));
                let kind = Kind(from.trim().parse().ok()?, to.trim().parse().ok()?);
                mask.kinds[digit(key)?] = kind;
            }
            "i1" | "i2" | "i3" | "i4" | "i5" => {
                if !value.is_empty() {
                    mask.signatures.push(value.parse::<Signature>().ok()?);
                }
            }
            _ => return Some(()),
        }
        self.has_mask = true;
        Some(())
    }

    fn finish(self) -> Result<Conf, ConfProblem> {
        let missing = |key: &str| ConfProblem::Missing {
            key: key.to_owned(),
        };
        let private = self.private.ok_or_else(|| missing("PrivateKey"))?;
        if self.peers.is_empty() {
            return Err(missing("[Peer]"));
        }
        let mut keys = TunnelKeys {
            private,
            shared: Vec::new(),
        };
        let mut peers = Vec::new();
        for peer in self.peers {
            let (host, port) = peer.endpoint.ok_or_else(|| missing("Endpoint"))?;
            keys.shared.push(peer.shared);
            peers.push(Peer {
                public_key: peer.public_key.ok_or_else(|| missing("PublicKey"))?,
                host,
                port,
                allowed: peer.allowed,
                keepalive: peer.keepalive.unwrap_or(USUAL_KEEPALIVE),
            });
        }
        let is_plain = self.mask
            == Mask {
                kinds: PLAIN,
                ..Mask::default()
            };
        let tunnel = Tunnel {
            addresses: self.addresses,
            dns: self.dns,
            // What the system would choose by itself may be smaller than we can work with.
            mtu: self.mtu.unwrap_or(USUAL_MTU),
            peers,
            mask: (self.has_mask && !is_plain).then_some(self.mask),
        };
        tunnel.check()?;
        Ok(Conf {
            tunnel,
            keys: keys.write(),
        })
    }
}

impl PeerDraft {
    fn take(&mut self, key: &str, value: &str) -> Option<()> {
        match key {
            "publickey" => self.public_key = Some(PublicKey(read_key(value)?)),
            "presharedkey" => self.shared = Some(Secret::new(read_key(value)?)),
            "endpoint" => {
                let (host, port) = value.rsplit_once(':')?;
                let host = host.trim_start_matches('[').trim_end_matches(']');
                self.endpoint = Some((host.parse().ok()?, port.parse().ok()?));
            }
            "allowedips" => self
                .allowed
                .extend(list(value, |net| net.parse::<Net>().ok())?),
            "persistentkeepalive" => {
                let is_off = value.eq_ignore_ascii_case("off");
                self.keepalive = Some(if is_off { 0 } else { value.parse().ok()? });
            }
            _ => {}
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

    fn plain() -> String {
        format!(
            "[Interface]\nPrivateKey = {KEY}\nAddress = 10.66.0.2/32, fd00:66::2/128\n\
             DNS = 10.66.0.1, corp.example\nMTU = 1400\nTable = off\n\n\
             [Peer]\nPublicKey = {KEY}\nPresharedKey = {KEY}\n\
             Endpoint = wg.example.com:51820\nAllowedIPs = 0.0.0.0/0, ::/0\n\
             PersistentKeepalive = 25\n"
        )
    }

    #[test]
    fn a_file_of_wireguard_is_read() {
        let conf = parse_conf(&plain()).unwrap();
        let Tunnel {
            addresses,
            dns,
            mtu,
            peers,
            mask,
        } = conf.tunnel;
        assert_eq!((addresses.len(), dns.len(), mtu, mask), (2, 1, 1400, None));
        let peer = &peers[0];
        assert_eq!(
            (peer.host.to_string().as_str(), peer.port.get()),
            ("wg.example.com", 51820)
        );
        assert_eq!((peer.allowed.len(), peer.keepalive), (2, 25));
        let keys = TunnelKeys::read(conf.keys.expose(), 1).unwrap();
        assert_eq!(keys.private.expose()[..3], [0, 1, 2]);
        assert!(keys.shared[0].is_some());
        assert!(
            !format!("{:?}", conf.keys).contains("AAEC"),
            "a key is shown"
        );
    }

    /// As it comes from a phone, from Windows and from people.
    #[test]
    fn odd_files_are_read_as_well() {
        let odd = format!("\u{feff}{}", plain())
            .replace('\n', "\r\n")
            .replace("PrivateKey =", "privatekey=")
            .replace("MTU = 1400", "MTU = 1400 # small")
            .replace("wg.example.com:51820", "[2001:db8::7]:51820")
            .replace("PersistentKeepalive = 25", "PersistentKeepalive = off");
        assert!(is_conf(&odd));
        let conf = parse_conf(&odd).unwrap();
        assert_eq!(conf.tunnel.peers[0].host.to_string(), "2001:db8::7");
        assert_eq!(conf.tunnel.peers[0].keepalive, 0);
        let untold = plain().replace("PersistentKeepalive = 25\n", "");
        assert_eq!(parse_conf(&untold), parse_conf(&plain()));
        assert!(!is_conf("1.1.1.1:80\nsocks5://a:b@2.2.2.2:80"));
    }

    #[test]
    fn the_disguise_of_amneziawg_is_read() {
        let old =
            "Jc = 4\nJmin = 40\nJmax = 70\nS1 = 52\nS2 = 94\nH1 = 11\nH2 = 12\nH3 = 13\nH4 = 14\n";
        let new = "S3 = 32\nS4 = 16\nH1 = 100-199\nI1 = <b 0xc600><r 64>\nI2 =\n";
        let with = |lines: &str| plain().replace("Table = off\n", lines);
        let mask = |lines: &str| parse_conf(&with(lines)).unwrap().tunnel.mask;
        let first = mask(old).unwrap();
        assert_eq!((first.junk_count, first.padding), (4, [52, 94, 0, 0]));
        assert_eq!(first.kinds[3], Kind(14, 14));
        let second = mask(&format!("{old}{new}")).unwrap();
        assert_eq!(
            (second.padding, second.kinds[0]),
            ([52, 94, 32, 16], Kind(100, 199))
        );
        assert_eq!(second.signatures.len(), 1);
        // A disguise that hides nothing.
        assert_eq!(
            mask("Jc = 0\nS1 = 0\nH1 = 1\nH2 = 2\nH3 = 3\nH4 = 4\n"),
            None
        );
        let newer = parse_conf(&with("HeaderProtectionKey = x\n"));
        assert!(
            matches!(newer, Err(ConfProblem::TooNew { .. })),
            "{newer:?}"
        );
    }

    #[test]
    fn what_is_wrong_is_told_with_its_place() {
        let problem = |from: &str, to: &str| parse_conf(&plain().replace(from, to)).unwrap_err();
        let value = |row, key: &str| ConfProblem::Value {
            row,
            key: key.to_owned(),
        };
        let missing = |key: &str| ConfProblem::Missing {
            key: key.to_owned(),
        };
        assert_eq!(problem("PrivateKey", "Comment"), missing("PrivateKey"));
        assert_eq!(problem("Endpoint", "Comment"), missing("Endpoint"));
        assert_eq!(problem("10.66.0.2/32", "10.66.0.2/64"), value(3, "Address"));
        assert_eq!(problem(":51820", ""), value(11, "Endpoint"));
        assert_eq!(
            problem("Table = off", "what is it"),
            ConfProblem::Line { row: 6 }
        );
        let short = problem("MTU = 1400", "MTU = 500");
        assert_eq!(short, TunnelProblem::Mtu.into());
        assert_eq!(parse_conf("[Interface]"), Err(missing("PrivateKey")));
        assert_eq!(
            parse_conf("PrivateKey = x"),
            Err(ConfProblem::Line { row: 1 })
        );
    }
}
