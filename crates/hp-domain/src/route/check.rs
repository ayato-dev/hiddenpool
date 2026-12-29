//! What a check has found out about a route (03 §8).

use std::net::{IpAddr, Ipv6Addr};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::HopProblem;

/// The address sites see, asked from several services that know nothing of each other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "exit", rename_all = "snake_case")]
pub enum Exit {
    /// At least two services have seen it.
    Known { ip: IpAddr },
    /// Every service has seen another one: the proxy changes it from request to request.
    Changing { ips: Vec<IpAddr> },
    /// Too few services have answered.
    Unknown { answers: u8 },
}

/// Whether a site opens without a proxy. Many a provider keeps some of them back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SiteAnswer {
    Open,
    /// Only past the filter of the provider.
    Slipped,
    /// The beginning comes, and nothing after it.
    Stuck,
    /// Somebody else answers in its place.
    Replaced,
    Closed,
    /// Nobody knows its address.
    NotFound,
}

/// Whether datagrams come back. `WebRTC` and HTTP/3 need them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "datagrams", rename_all = "snake_case")]
pub enum DatagramCheck {
    Yes,
    /// They do, but from another address than connections: a site sees both.
    OtherAddress {
        /// Beside the address of the exit in one report.
        #[serde(rename = "datagrams_ip")]
        ip: IpAddr,
    },
    No,
    /// This kind of way never carries them.
    NotSupported,
}

/// Whether sites see this computer behind a proxy that is only a program of this computer or of the
/// home network, such as Happ or Clash. Switched off, many of them go on listening and let
/// everything through past their server.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Bare {
    #[default]
    No,
    /// Nobody can tell.
    Perhaps,
    /// The same, but the person has said that it is the address of the proxy. That holds until the
    /// proxy comes out in another network.
    Vouched,
    Yes,
}

impl Bare {
    #[expect(clippy::trivially_copy_pass_by_ref, reason = "serde asks like this")]
    fn is_no(&self) -> bool {
        *self == Self::No
    }
}

/// A place on the map, in millionths of a degree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Point {
    pub latitude: i32,
    pub longitude: i32,
}

impl Point {
    #[must_use]
    pub fn from_degrees(latitude: f64, longitude: f64) -> Self {
        #[allow(clippy::cast_possible_truncation, reason = "at most 180 million")]
        let millionths = |degrees: f64| (degrees * 1e6).round() as i32;
        Self {
            latitude: millionths(latitude.clamp(-90., 90.)),
            longitude: millionths(longitude.clamp(-180., 180.)),
        }
    }

    /// Latitude and longitude.
    #[must_use]
    pub fn degrees(self) -> (f64, f64) {
        (
            f64::from(self.latitude) / 1e6,
            f64::from(self.longitude) / 1e6,
        )
    }
}

/// Where the exit is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Place {
    /// ISO 3166: `DE`.
    pub country: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub city: Option<String>,
    /// An IANA name such as `Europe/Berlin`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    /// About where it is: the middle of the city.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point: Option<Point>,
    /// Who the address belongs to, such as `Deutsche Telekom AG`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<String>,
}

impl Place {
    /// Whether the addresses there and here belong to one provider in one country.
    #[must_use]
    pub fn shares_network(&self, other: &Self) -> bool {
        let is_one = (&self.country, &self.network) == (&other.country, &other.network);
        is_one && self.network.is_some()
    }
}

/// Where a service of the internet believes an address to be.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Told {
    pub ip: IpAddr,
    pub place: Place,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CheckReport {
    /// Unix milliseconds.
    pub checked_at: i64,
    #[serde(flatten)]
    pub exit: Exit,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ipv6: Option<Ipv6Addr>,
    /// The country of that address when it is another one than that of the exit. A site that has
    /// both sees both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ipv6_country: Option<String>,
    /// From the first word to the first answer of a site, as at the first request of a
    /// browser.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u32>,
    #[serde(flatten)]
    pub datagrams: DatagramCheck,
    /// What went wrong with a proxy on the way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<HopProblem>,
    #[serde(default, skip_serializing_if = "Bare::is_no")]
    pub bare: Bare,
    /// What services say about the place, until the application has made up its mind.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub told: Vec<Told>,
    /// `None` when nobody knows the address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
}

impl CheckReport {
    /// A report as it was written down. `None`: it cannot be read, and nobody knows more than
    /// without a check.
    #[must_use]
    pub fn read(text: &str) -> Option<Self> {
        serde_json::from_str(text).or_else(|_| read_old(text)).ok()
    }

    /// Whether profiles can go online this way.
    #[must_use]
    pub fn works(&self) -> bool {
        matches!(self.exit, Exit::Known { .. } | Exit::Changing { .. })
    }

    /// Whether datagrams come back, and from the address of the exit: any other one may be that of
    /// this computer.
    #[must_use]
    pub fn carries_datagrams(&self) -> bool {
        matches!(self.exit, Exit::Known { .. }) && self.datagrams == DatagramCheck::Yes
    }

    /// Every address sites have seen.
    #[must_use]
    pub fn ips(&self) -> &[IpAddr] {
        match &self.exit {
            Exit::Known { ip } => std::slice::from_ref(ip),
            Exit::Changing { ips } => ips,
            Exit::Unknown { .. } => &[],
        }
    }

    #[must_use]
    pub fn ip(&self) -> Option<IpAddr> {
        self.ips().first().copied()
    }
}

/// Up to 0.2.2 the address of the datagrams was called `ip` as well. It has taken the place of a
/// known exit, and such a report stays without one.
fn read_old(text: &str) -> serde_json::Result<CheckReport> {
    let mut report: Map<String, Value> = serde_json::from_str(text)?;
    if let Some(ip) = report.remove("ip") {
        report.insert("datagrams_ip".to_owned(), ip);
    }
    serde_json::from_value(report.into())
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;

    const EXIT: IpAddr = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 20));
    const OTHER: IpAddr = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 21));

    fn report(exit: Exit, datagrams: DatagramCheck) -> CheckReport {
        CheckReport {
            checked_at: 1,
            exit,
            ipv6: None,
            ipv6_country: None,
            latency_ms: Some(140),
            datagrams,
            problem: None,
            bare: Bare::No,
            told: Vec::new(),
            place: None,
        }
    }

    #[test]
    fn a_report_comes_back_as_it_was_written() {
        let exits = [
            Exit::Known { ip: EXIT },
            Exit::Changing {
                ips: vec![EXIT, OTHER],
            },
            Exit::Unknown { answers: 1 },
        ];
        for exit in exits {
            for datagrams in [
                DatagramCheck::Yes,
                DatagramCheck::OtherAddress { ip: OTHER },
                DatagramCheck::No,
                DatagramCheck::NotSupported,
            ] {
                let report = report(exit.clone(), datagrams);
                // The network process sends it as a value, and the database keeps the text.
                let value = serde_json::to_value(&report).unwrap();
                assert_eq!(serde_json::from_value(value).ok().as_ref(), Some(&report));
                let text = serde_json::to_string(&report).unwrap();
                assert_eq!(CheckReport::read(&text), Some(report), "{text}");
            }
        }
    }

    #[test]
    fn a_report_of_an_earlier_version_gives_what_is_true_in_it() {
        let changing = r#"{"checked_at":1,"exit":"changing","ips":["198.51.100.20"],
            "latency_ms":140,"datagrams":"other_address","ip":"198.51.100.21"}"#;
        let exit = Exit::Changing { ips: vec![EXIT] };
        let datagrams = DatagramCheck::OtherAddress { ip: OTHER };
        assert_eq!(CheckReport::read(changing), Some(report(exit, datagrams)));
        // Both are the address of the datagrams.
        let doubled = r#"{"checked_at":1,"exit":"known","ip":"198.51.100.21",
            "datagrams":"other_address","ip":"198.51.100.21"}"#;
        assert_eq!(CheckReport::read(doubled), None);
    }

    #[test]
    fn a_report_is_flat_json() {
        let report = CheckReport {
            place: Some(Place {
                country: "DE".to_owned(),
                city: None,
                time_zone: Some("Europe/Berlin".to_owned()),
                point: None,
                network: None,
            }),
            ..report(Exit::Known { ip: EXIT }, DatagramCheck::Yes)
        };
        let json = serde_json::json!({
            "checked_at": 1, "exit": "known", "ip": "198.51.100.20", "latency_ms": 140,
            "datagrams": "yes", "place": { "country": "DE", "time_zone": "Europe/Berlin" }
        });
        assert_eq!(serde_json::to_value(&report).unwrap(), json);
        assert_eq!(serde_json::from_value::<CheckReport>(json).unwrap(), report);
    }
}
