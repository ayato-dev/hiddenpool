//! Destinations no page may reach, whatever the way: this computer, the home network and
//! addresses that lead nowhere (03 §3.6).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use hp_domain::host::Host;
use hp_domain::route::NetProblem;

use Closed::{Refused, Silent};

/// How a closed destination looks to a page: as it does to Chrome without any proxy, so that nobody
/// tells by it that somebody has closed it. Of several the later one counts: a page waits for it
/// whatever the others say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Closed {
    /// It hears at once that there is nothing.
    Refused,
    /// It waits for an answer until it gives up.
    Silent,
}

impl From<Closed> for NetProblem {
    fn from(closed: Closed) -> Self {
        match closed {
            Refused => Self::Forbidden,
            Silent => Self::Nowhere,
        }
    }
}

/// Seen on Windows. A Mac waits for the last of them too.
const V4: [(Ipv4Addr, u32, Closed); 14] = [
    (Ipv4Addr::UNSPECIFIED, 8, Refused),
    (Ipv4Addr::new(10, 0, 0, 0), 8, Silent),
    (Ipv4Addr::new(100, 64, 0, 0), 10, Silent),
    (Ipv4Addr::new(127, 0, 0, 0), 8, Refused),
    (Ipv4Addr::new(169, 254, 0, 0), 16, Refused),
    (Ipv4Addr::new(172, 16, 0, 0), 12, Silent),
    (Ipv4Addr::new(192, 0, 0, 0), 24, Silent),
    (Ipv4Addr::new(192, 0, 2, 0), 24, Silent),
    (Ipv4Addr::new(192, 168, 0, 0), 16, Silent),
    (Ipv4Addr::new(198, 18, 0, 0), 15, Silent),
    (Ipv4Addr::new(198, 51, 100, 0), 24, Silent),
    (Ipv4Addr::new(203, 0, 113, 0), 24, Silent),
    (Ipv4Addr::new(224, 0, 0, 0), 4, Refused),
    (Ipv4Addr::new(240, 0, 0, 0), 4, Refused),
];

/// Most computers have no IPv6, and hear at once that it leads nowhere.
const V6: [(Ipv6Addr, u32); 7] = [
    (Ipv6Addr::UNSPECIFIED, 127), // with ::1
    (Ipv6Addr::new(0x64, 0xff9b, 1, 0, 0, 0, 0, 0), 48),
    (Ipv6Addr::new(0x100, 0, 0, 0, 0, 0, 0, 0), 64),
    (Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0), 32),
    (Ipv6Addr::new(0xfc00, 0, 0, 0, 0, 0, 0, 0), 7),
    (Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 0), 10),
    (Ipv6Addr::new(0xff00, 0, 0, 0, 0, 0, 0, 0), 8),
];

/// IPv4 addresses written inside IPv6 ones: the prefix and where the address begins, in bits.
const V4_INSIDE: [(Ipv6Addr, u32, u32); 3] = [
    (Ipv6Addr::new(0, 0, 0, 0, 0, 0xffff, 0, 0), 96, 96),
    (Ipv6Addr::new(0x64, 0xff9b, 0, 0, 0, 0, 0, 0), 96, 96),
    (Ipv6Addr::new(0x2002, 0, 0, 0, 0, 0, 0, 0), 16, 16),
];

const NAMES: [&str; 3] = ["localhost", "local", "onion"];

/// Whether a page may go to `host`. A name is judged as a name: whoever looks it up judges the
/// addresses it leads to.
pub fn allows(host: &Host) -> bool {
    judge(host).is_ok()
}

pub(crate) fn judge(host: &Host) -> Result<(), Closed> {
    match host {
        Host::Ip(address) => judge_address(*address),
        Host::Name(name) => {
            let is_closed = NAMES.contains(&last_label(name)) || name == "localhost.localdomain";
            if is_closed { Err(Refused) } else { Ok(()) }
        }
    }
}

/// The open ones of these addresses, and how the others look.
fn split(mut addresses: Vec<IpAddr>) -> (Vec<IpAddr>, Option<Closed>) {
    let mut closed = None;
    addresses.retain(|address| {
        let judged = judge_address(*address);
        closed = closed.max(judged.err());
        judged.is_ok()
    });
    (addresses, closed)
}

/// Leaves the addresses a page may go to, if there are any.
pub(crate) fn sift(addresses: Vec<IpAddr>) -> Result<Vec<IpAddr>, Closed> {
    match split(addresses) {
        (open, Some(closed)) if open.is_empty() => Err(closed),
        (open, _) => Ok(open),
    }
}

/// Whether a page may go to a name with these addresses, when somebody else takes one of them.
pub(crate) fn judge_all(addresses: Vec<IpAddr>) -> Result<(), Closed> {
    split(addresses).1.map_or(Ok(()), Err)
}

fn last_label(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

/// A site inside Tor. Any other way would only tell somebody that it was looked for.
pub(crate) fn is_onion(host: &Host) -> bool {
    matches!(host, Host::Name(name) if last_label(name) == "onion")
}

fn judge_address(address: IpAddr) -> Result<(), Closed> {
    match address {
        IpAddr::V4(address) => {
            let mut ranges = V4.iter();
            let closed = ranges.find(|(start, bits, _)| {
                let shift = 32 - bits;
                address.to_bits() >> shift == start.to_bits() >> shift
            });
            closed.map_or(Ok(()), |(.., closed)| Err(*closed))
        }
        IpAddr::V6(address) => {
            let within = |start: &Ipv6Addr, bits: u32| {
                let shift = 128 - bits;
                address.to_bits() >> shift == start.to_bits() >> shift
            };
            let inside = V4_INSIDE
                .iter()
                .find(|(start, bits, _)| within(start, *bits));
            match inside {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "32 bits are cut out on purpose"
                )]
                Some((_, _, at)) => {
                    let address = (address.to_bits() >> (96 - at)) as u32;
                    judge_address(Ipv4Addr::from_bits(address).into())
                }
                None if V6.iter().any(|(start, bits)| within(start, *bits)) => Err(Refused),
                None => Ok(()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed(text: &str) -> bool {
        allows(&text.parse().unwrap())
    }

    #[test]
    fn this_computer_and_the_home_network_are_closed() {
        for text in [
            "127.0.0.1",
            "127.255.255.254",
            "2130706433",
            "0x7f.1",
            "127.1",
            "0.0.0.0",
            "0.1.2.3",
            "10.0.0.1",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.0.1",
            "100.64.0.1",
            "100.127.255.255",
            "169.254.169.254",
            "192.0.0.8",
            "192.0.2.1",
            "198.18.0.1",
            "198.19.255.255",
            "198.51.100.7",
            "203.0.113.7",
            "224.0.0.251",
            "240.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "ff02::fb",
            "100::1",
            "2001:db8::1",
            "64:ff9b:1::1",
            "::ffff:127.0.0.1",
            "::ffff:192.168.0.1",
            "64:ff9b::10.0.0.1",
            "2002:7f00:1::",
            "2002:c0a8:1::1",
            "localhost",
            "LOCALHOST.",
            "a.localhost",
            "localhost.localdomain",
            "printer.local",
            "abcdef.onion",
        ] {
            assert!(!allowed(text), "{text} is open");
        }
    }

    #[test]
    fn a_closed_address_looks_as_it_does_without_a_proxy() {
        let judged =
            |texts: &[&str]| sift(texts.iter().map(|text| text.parse().unwrap()).collect());
        for waits in [
            "10.0.0.1",
            "192.168.0.1",
            "100.64.0.1",
            "203.0.113.7",
            "::ffff:10.0.0.1",
        ] {
            assert_eq!(judged(&[waits]), Err(Silent), "{waits}");
            assert_eq!(judged(&["127.0.0.1", waits]), Err(Silent), "{waits}");
        }
        for fails in [
            "127.0.0.1",
            "0.0.0.0",
            "169.254.1.1",
            "224.0.0.1",
            "240.0.0.1",
            "fd12::1",
        ] {
            assert_eq!(judged(&[fails]), Err(Refused), "{fails}");
        }
        let open = vec!["1.1.1.1".parse().unwrap()];
        assert_eq!(judged(&["10.0.0.1", "1.1.1.1"]), Ok(open));
    }

    #[test]
    fn the_rest_of_the_world_is_open() {
        for text in [
            "1.1.1.1",
            "9.255.255.255",
            "11.0.0.1",
            "100.63.255.255",
            "100.128.0.1",
            "126.0.0.1",
            "128.0.0.1",
            "172.15.0.1",
            "172.32.0.1",
            "192.0.1.1",
            "192.167.0.1",
            "192.169.0.1",
            "198.17.0.1",
            "198.20.0.1",
            "223.255.255.255",
            "2606:4700::1111",
            "::ffff:1.1.1.1",
            "64:ff9b::1.1.1.1",
            "2002:101:101::1",
            "example.com",
            "localhost.example.com",
            "local.example.com",
            "router.lan",
            "onion.example.com",
        ] {
            assert!(allowed(text), "{text} is closed");
        }
    }
}
