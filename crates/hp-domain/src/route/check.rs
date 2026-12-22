//! What a check has found out about a route (03 §8).

use std::net::{IpAddr, Ipv6Addr};

use serde::{Deserialize, Serialize};

use super::HopProblem;

/// The address sites see, asked from several services that know nothing of each other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "exit", rename_all = "snake_case")]
pub enum Exit {
    /// At least two services have seen it.
    Known { ip: IpAddr },
    /// Every service has seen another one: the proxy changes it from request to request.
    Changing { ips: Vec<IpAddr> },
    /// Too few services have answered.
    Unknown { answers: u8 },
}

/// Whether datagrams come back. `WebRTC` and HTTP/3 need them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "datagrams", rename_all = "snake_case")]
pub enum DatagramCheck {
    Yes,
    /// They do, but from another address than connections: a site sees both.
    OtherAddress {
        ip: IpAddr,
    },
    No,
    /// This kind of way never carries them.
    NotSupported,
}

impl DatagramCheck {
    #[must_use]
    pub fn come_back(self) -> bool {
        matches!(self, Self::Yes | Self::OtherAddress { .. })
    }
}

/// Where the exit is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// ISO 3166: `DE`.
    pub country: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub city: Option<String>,
    /// An IANA name such as `Europe/Berlin`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    /// Who the address belongs to, such as `Deutsche Telekom AG`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckReport {
    /// Unix milliseconds.
    pub checked_at: i64,
    #[serde(flatten)]
    pub exit: Exit,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ipv6: Option<Ipv6Addr>,
    /// From the first word to the first answer of a site, as at the first request of a
    /// browser.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u32>,
    #[serde(flatten)]
    pub datagrams: DatagramCheck,
    /// What went wrong with a proxy on the way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<HopProblem>,
    /// `None` when the address is not in the base, or there is no base.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
}

impl CheckReport {
    /// Whether profiles can go online this way.
    #[must_use]
    pub fn works(&self) -> bool {
        matches!(self.exit, Exit::Known { .. } | Exit::Changing { .. })
    }

    #[must_use]
    pub fn ip(&self) -> Option<IpAddr> {
        match &self.exit {
            Exit::Known { ip } => Some(*ip),
            Exit::Changing { ips } => ips.first().copied(),
            Exit::Unknown { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_is_flat_json() {
        let report = CheckReport {
            checked_at: 1,
            exit: Exit::Known {
                ip: [198, 51, 100, 20].into(),
            },
            ipv6: None,
            latency_ms: Some(140),
            datagrams: DatagramCheck::Yes,
            problem: None,
            place: Some(Place {
                country: "DE".to_owned(),
                city: None,
                time_zone: Some("Europe/Berlin".to_owned()),
                network: None,
            }),
        };
        let json = serde_json::json!({
            "checked_at": 1, "exit": "known", "ip": "198.51.100.20", "latency_ms": 140,
            "datagrams": "yes", "place": { "country": "DE", "time_zone": "Europe/Berlin" }
        });
        assert_eq!(serde_json::to_value(&report).unwrap(), json);
        assert_eq!(serde_json::from_value::<CheckReport>(json).unwrap(), report);
    }
}
