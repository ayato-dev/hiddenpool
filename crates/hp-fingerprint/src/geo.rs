//! Where an address is (03 §8.5).

use std::net::IpAddr;

use hp_domain::route::{Place, Point};
use maxminddb::{MaxMindDbError, Reader, path};
use tzf_rs::DefaultFinder;

/// The two files of DB-IP Lite. `S` is their content, usually mapped from the disk.
pub struct GeoBase<S: AsRef<[u8]>> {
    cities: Reader<S>,
    networks: Reader<S>,
}

impl<S: AsRef<[u8]>> std::fmt::Debug for GeoBase<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GeoBase").finish_non_exhaustive()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum GeoError {
    #[error("this is not a base of addresses: {0}")]
    Broken(#[from] MaxMindDbError),
    #[error("a base of {0} is not what is needed")]
    Kind(String),
}

impl<S: AsRef<[u8]>> GeoBase<S> {
    pub fn new(cities: S, networks: S) -> Result<Self, GeoError> {
        let base = Self {
            cities: Reader::from_source(cities)?,
            networks: Reader::from_source(networks)?,
        };
        for (reader, wanted) in [(&base.cities, "City"), (&base.networks, "ASN")] {
            let kind = &reader.metadata().database_type;
            if !kind.contains(wanted) {
                return Err(GeoError::Kind(kind.clone()));
            }
        }
        Ok(base)
    }

    /// `None` when the base does not know the country. Takes a moment: the shapes of the time
    /// zones are read for every question and not kept in the memory.
    #[must_use]
    pub fn find(&self, ip: IpAddr) -> Option<Place> {
        let found = self.cities.lookup(ip).ok()?;
        let country: String = found.decode_path(&path!["country", "iso_code"]).ok()??;
        let city = found.decode_path::<String>(&path!["city", "names", "en"]);
        let number = |name| {
            found
                .decode_path::<f64>(&path!["location", name])
                .ok()
                .flatten()
        };
        let point = number("longitude").zip(number("latitude"));
        let network = self.networks.lookup(ip).ok().and_then(|found| {
            let name = found.decode_path::<String>(&path!["autonomous_system_organization"]);
            name.ok().flatten()
        });
        Some(Place {
            country,
            city: city.ok().flatten().map(|city| without_quarter(&city)),
            time_zone: point.and_then(|(longitude, latitude)| time_zone(longitude, latitude)),
            point: point.map(|(longitude, latitude)| Point::from_degrees(latitude, longitude)),
            network,
        })
    }
}

/// `Chicago` for `Chicago (Streeterville)`.
fn without_quarter(city: &str) -> String {
    let city = city.split_once(" (").map_or(city, |(city, _)| city);
    city.to_owned()
}

fn time_zone(longitude: f64, latitude: f64) -> Option<String> {
    let name = DefaultFinder::new()
        .get_tz_name(longitude, latitude)
        .to_owned();
    // At sea there are only offsets.
    (!name.is_empty() && !name.starts_with("Etc/")).then_some(name)
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use super::*;
    use crate::sample::{Entry, bases};

    #[test]
    fn an_address_is_found_with_its_time_zone() {
        let berlin = Entry {
            ip: [198, 51, 100, 20].into(),
            country: "DE",
            city: "Berlin (Mitte)",
            point: (13.4, 52.52),
            network: "Deutsche Telekom AG",
        };
        let sea = Entry {
            ip: [1, 1, 1, 1].into(),
            point: (-30.0, 30.0),
            ..berlin
        };
        let (cities, networks) = bases(&[berlin, sea]);
        let base = GeoBase::new(cities.as_slice(), networks.as_slice()).unwrap();
        let place = Place {
            country: "DE".to_owned(),
            city: Some("Berlin".to_owned()),
            time_zone: Some("Europe/Berlin".to_owned()),
            point: Some(Point::from_degrees(52.52, 13.4)),
            network: Some("Deutsche Telekom AG".to_owned()),
        };
        assert_eq!(base.find(berlin.ip.into()), Some(place));
        assert_eq!(base.find(sea.ip.into()).unwrap().time_zone, None);
        assert_eq!(base.find([198, 51, 100, 21].into()), None);

        // The files in the wrong order, and no base at all.
        assert!(matches!(
            GeoBase::new(&networks[..], &cities[..]),
            Err(GeoError::Kind(_))
        ));
        assert!(matches!(
            GeoBase::new(&b"x"[..], &b"y"[..]),
            Err(GeoError::Broken(_))
        ));
    }
}
