//! A host as a proxy, a browser or a person names it: an address or a DNS name.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr};
use std::str::FromStr;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Stands for every name in a browser that must not look names up by itself and has no way to
/// hand them over. It belongs to nobody: RFC 5737 keeps it for examples.
pub const NAMELESS: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 1);

/// What the names of computers end with that only a home network knows, or the network Tailscale
/// makes of the computers of one person.
const AT_HOME: [&str; 9] = [
    "local",
    "localhost",
    "lan",
    "home",
    "home.arpa",
    "internal",
    "localdomain",
    "fritz.box",
    "ts.net",
];
const LONGEST_NAME: usize = 253;
const LONGEST_LABEL: usize = 63;

/// Whether the address is one of a private network: at home, of a provider, or of one like
/// Tailscale, which takes its addresses from those kept for providers (RFC 6598).
#[must_use]
pub fn is_private(ip: Ipv4Addr) -> bool {
    let [first, second, ..] = ip.octets();
    ip.is_private() || first == 100 && second & 0xc0 == 0x40
}

/// The text is neither an address nor a DNS name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("not a host name or an address")]
pub struct NotAHost;

/// An address, or a DNS name in lower-case ASCII without the closing dot.
///
/// Text is read by the rules browsers use, so `2130706433`, `0x7f.1` and `127.1` are the
/// address they really lead to, not a name.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(try_from = "String", into = "String")]
pub enum Host {
    Ip(IpAddr),
    Name(String),
}

impl Host {
    /// Whether it is this computer or something in its home network.
    #[must_use]
    pub fn is_near(&self) -> bool {
        match self {
            Self::Ip(ip) => match ip.to_canonical() {
                IpAddr::V4(ip) => {
                    ip.is_loopback() || is_private(ip) || ip.is_link_local() || ip.is_unspecified()
                }
                IpAddr::V6(ip) => {
                    ip.is_loopback()
                        || ip.is_unique_local()
                        || ip.is_unicast_link_local()
                        || ip.is_unspecified()
                }
            },
            Self::Name(name) => {
                let is_under = |ending: &&str| {
                    let own = name.strip_suffix(*ending);
                    own.is_some_and(|own| own.is_empty() || own.ends_with('.'))
                };
                !name.contains('.') || AT_HOME.iter().any(is_under)
            }
        }
    }

    /// `host:port`, an IPv6 address in brackets.
    #[must_use]
    pub fn with_port(&self, port: u16) -> String {
        match self {
            Self::Ip(IpAddr::V6(address)) => format!("[{address}]:{port}"),
            host => format!("{host}:{port}"),
        }
    }
}

impl FromStr for Host {
    type Err = NotAHost;

    fn from_str(text: &str) -> Result<Self, NotAHost> {
        if let Ok(address) = text.parse() {
            return Ok(Self::Ip(address));
        }
        let text = text.strip_suffix('.').unwrap_or(text);
        match url::Host::parse(text).map_err(|_| NotAHost)? {
            url::Host::Ipv4(address) => Ok(Self::Ip(address.into())),
            url::Host::Ipv6(address) => Ok(Self::Ip(address.into())),
            url::Host::Domain(name) => {
                let labels_fit = name
                    .split('.')
                    .all(|label| (1..=LONGEST_LABEL).contains(&label.len()));
                (name.len() <= LONGEST_NAME && labels_fit)
                    .then_some(Self::Name(name))
                    .ok_or(NotAHost)
            }
        }
    }
}

/// An IPv6 address is written without brackets.
impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ip(address) => address.fmt(f),
            Self::Name(name) => f.write_str(name),
        }
    }
}

impl TryFrom<String> for Host {
    type Error = NotAHost;

    fn try_from(text: String) -> Result<Self, NotAHost> {
        text.parse()
    }
}

impl From<Host> for String {
    fn from(host: Host) -> Self {
        host.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(text: &str) -> Host {
        text.parse()
            .unwrap_or_else(|_| Host::Name(format!("refused: {text}")))
    }

    #[test]
    fn every_way_to_write_loopback_is_the_address() {
        for text in [
            "127.0.0.1",
            "127.1",
            "2130706433",
            "0x7f.1",
            "0x7f000001",
            "127.0.0.1.",
            "%31%32%37.0.0.1",
        ] {
            assert_eq!(host(text), Host::Ip([127, 0, 0, 1].into()), "{text}");
        }
        for text in ["::1", "[::1]"] {
            assert_eq!(host(text), Host::Ip("::1".parse().unwrap()), "{text}");
        }
    }

    #[test]
    fn this_computer_and_its_home_network_are_near() {
        for text in [
            "127.0.0.1",
            "0.0.0.0",
            "192.168.1.1",
            "169.254.1.1",
            "100.64.0.1",
            "100.127.255.255",
            "::1",
            "::ffff:10.0.0.1",
            "fd12::1",
            "fe80::1",
            "localhost",
            "nas",
            "nas.local",
            "router.home.arpa",
            "fritz.box",
            "nas.fritz.box",
            "nas.tail1234.ts.net",
        ] {
            assert!(host(text).is_near(), "{text}");
        }
        for text in [
            "1.1.1.1",
            "100.63.255.255",
            "100.128.0.1",
            "2606:4700::1111",
            "local.example.com",
            "myfritz.box",
        ] {
            assert!(!host(text).is_near(), "{text}");
        }
    }

    #[test]
    fn a_port_stands_apart_from_every_host() {
        for (text, wanted) in [
            ("proxy.example.com", "proxy.example.com:80"),
            ("192.0.2.7", "192.0.2.7:80"),
            ("2001:db8::7", "[2001:db8::7]:80"),
        ] {
            assert_eq!(host(text).with_port(80), wanted);
        }
    }

    #[test]
    fn names_are_lower_case_ascii_without_the_closing_dot() {
        assert_eq!(
            host("Proxy.Example.COM."),
            Host::Name("proxy.example.com".into())
        );
        assert_eq!(
            host("прокси.рф"),
            Host::Name("xn--h1adldfi.xn--p1ai".into())
        );
        assert_eq!(
            host("_sip.example.com"),
            Host::Name("_sip.example.com".into())
        );
    }

    #[test]
    fn what_cannot_be_a_host_is_refused() {
        let long = format!("{}.com", "a".repeat(64));
        let longest = ["a".repeat(63).as_str(); 4].join(".");
        for text in [
            "",
            ".",
            "a..b",
            "a b",
            "a:1",
            "user@host",
            "host/path",
            &long,
            &longest,
        ] {
            assert_eq!(text.parse::<Host>(), Err(NotAHost), "{text}");
        }
    }
}
