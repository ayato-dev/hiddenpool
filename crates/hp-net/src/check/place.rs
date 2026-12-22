//! What services of the internet say about the place of an address. Sites believe such bases,
//! not ours, and a fingerprint has to agree with what sites believe.

use hp_domain::route::{Place, Point, Told};
use serde_json::Value;

const LONGEST_NAME: usize = 80;

/// The services have different names for the same things. `None`: the answer is no good.
pub fn read(answer: &[u8]) -> Option<Told> {
    let answer: Value = serde_json::from_slice(answer).ok()?;
    let country = answer["country_code"].as_str()?;
    let is_code = country.len() == 2 && country.bytes().all(|letter| letter.is_ascii_uppercase());
    let zone = &answer["timezone"];
    let zone = zone.as_str().or(zone["id"].as_str());
    let network = answer["organization_name"].as_str();
    let network = network.or(answer["connection"]["org"].as_str());
    let point = degrees(&answer["latitude"]).zip(degrees(&answer["longitude"]));
    is_code.then_some(Told {
        ip: answer["ip"].as_str()?.parse().ok()?,
        place: Place {
            country: country.to_owned(),
            city: answer["city"].as_str().and_then(name),
            time_zone: Some(zone.and_then(name)?),
            point: point.map(|(latitude, longitude)| Point::from_degrees(latitude, longitude)),
            network: network.and_then(name),
        },
    })
}

/// A number, or a number in quotes.
fn degrees(value: &Value) -> Option<f64> {
    let degrees = value.as_f64().or_else(|| value.as_str()?.parse().ok());
    degrees.filter(|degrees| degrees.is_finite())
}

/// These words are shown to a person.
fn name(text: &str) -> Option<String> {
    let is_good = !text.is_empty()
        && text.chars().count() <= LONGEST_NAME
        && !text.chars().any(char::is_control);
    is_good.then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_kinds_of_answers_are_read() {
        let one = br#"{ "ip": "198.51.100.20", "country_code": "US", "city": "San Jose",
            "latitude": "37.3388", "longitude": "-121.8916", "timezone": "America/Los_Angeles",
            "organization_name": "Example, inc." }"#;
        let other = br#"{ "ip": "198.51.100.20", "success": true, "country_code": "US",
            "city": "San Jose", "latitude": 37.3388, "longitude": -121.8916,
            "timezone": { "id": "America/Los_Angeles", "abbr": "PST" },
            "connection": { "org": "Example, inc." } }"#;
        let told = read(one).unwrap();
        assert_eq!(told.ip.to_string(), "198.51.100.20");
        assert_eq!(
            (told.place.country.as_str(), told.place.city.as_deref()),
            ("US", Some("San Jose"))
        );
        let zone = told.place.time_zone.as_deref();
        assert_eq!(zone, Some("America/Los_Angeles"));
        assert_eq!(
            told.place.point,
            Some(Point::from_degrees(37.3388, -121.8916))
        );
        assert_eq!(read(other), Some(told));
    }

    #[test]
    fn rubbish_is_no_place() {
        for answer in [
            r#"{ "ip": "198.51.100.20", "success": false }"#,
            r#"{ "ip": "198.51.100.20", "country_code": "usa", "timezone": "Europe/Berlin" }"#,
            r#"{ "ip": "nobody", "country_code": "DE", "timezone": "Europe/Berlin" }"#,
            r#"{ "ip": "198.51.100.20", "country_code": "DE" }"#,
            "<html>too many questions</html>",
        ] {
            assert_eq!(read(answer.as_bytes()), None, "{answer}");
        }
    }
}
