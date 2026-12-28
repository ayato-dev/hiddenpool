//! Whether a fingerprint agrees with the place it goes online from, and how to make it agree
//! (04 §8). Only the languages and the time zone follow the place; the machine stays.

use hp_domain::identity::{Geo, Identity, IdentitySeed};
use hp_domain::profile::EngineId;
use hp_domain::route::{Place, Point};
use hp_domain::session::{Difference, GeoQuestion};
use icu_locale::{LanguageIdentifier, LocaleExpander};

use crate::languages::speaks;
use crate::{Draw, languages};

/// Languages besides the main one that are at home in a country: official ones, and those a
/// large part of the people speaks at home. Where a browser does not speak the main one, it is set up
/// in the first of these it does.
const ALSO_SPOKEN: [(&str, &str); 88] = [
    ("AE", "en"),
    ("AF", "ps"),
    ("AL", "en"),
    ("AM", "ru"),
    ("AS", "en"),
    ("AZ", "ru"),
    ("BA", "hr sr"),
    ("BE", "fr de"),
    ("BI", "fr"),
    ("BQ", "nl"),
    ("BT", "en"),
    ("BV", "nb"),
    ("BY", "ru"),
    ("CA", "fr"),
    ("CF", "fr"),
    ("CH", "fr it"),
    ("CM", "en"),
    ("CW", "nl"),
    ("CY", "tr"),
    ("DZ", "fr"),
    ("EE", "ru"),
    ("ER", "en ar"),
    ("ES", "ca eu gl"),
    ("ET", "en"),
    ("FI", "sv"),
    ("FO", "da"),
    ("GE", "ru"),
    ("GH", "en"),
    ("GL", "da"),
    ("HK", "en"),
    ("HT", "fr"),
    ("IE", "ga"),
    ("IL", "ar ru"),
    ("IN", "en bn gu kn ml mr pa ta te"),
    ("IQ", "ku"),
    ("IS", "en"),
    ("KE", "en"),
    ("KG", "ru"),
    ("KH", "en"),
    ("KZ", "ru kk"),
    ("LA", "en"),
    ("LB", "fr"),
    ("LK", "en ta"),
    ("LS", "en"),
    ("LT", "ru"),
    ("LU", "de"),
    ("LV", "ru"),
    ("MA", "fr"),
    ("MD", "ru"),
    ("ME", "sr"),
    ("MG", "fr"),
    ("MK", "sq en"),
    ("ML", "fr"),
    ("MM", "en"),
    ("MN", "en"),
    ("MT", "en"),
    ("MV", "en"),
    ("MY", "en zh"),
    ("NE", "fr"),
    ("NG", "en"),
    ("NP", "en"),
    ("NZ", "mi"),
    ("PG", "en"),
    ("PH", "en"),
    ("PK", "en"),
    ("PW", "en"),
    ("PY", "es gn"),
    ("RS", "hu"),
    ("RW", "en fr"),
    ("SG", "zh ms ta"),
    ("SN", "fr"),
    ("SO", "ar en"),
    ("TJ", "ru"),
    ("TK", "en"),
    ("TM", "ru"),
    ("TN", "fr"),
    ("TO", "en"),
    ("TV", "en"),
    ("TZ", "en"),
    ("UA", "ru"),
    ("UG", "en"),
    ("US", "es"),
    ("UZ", "ru"),
    ("VU", "en fr"),
    ("WS", "en"),
    ("XK", "en sr"),
    ("ZA", "en af"),
    ("ZW", "en"),
];

/// Names of one time zone. Systems and browsers use both the old and the new one.
const RENAMED: [(&str, &str); 14] = [
    ("America/Buenos_Aires", "America/Argentina/Buenos_Aires"),
    ("America/Godthab", "America/Nuuk"),
    ("America/Indianapolis", "America/Indiana/Indianapolis"),
    ("America/Louisville", "America/Kentucky/Louisville"),
    ("Asia/Calcutta", "Asia/Kolkata"),
    ("Asia/Katmandu", "Asia/Kathmandu"),
    ("Asia/Rangoon", "Asia/Yangon"),
    ("Asia/Saigon", "Asia/Ho_Chi_Minh"),
    ("Atlantic/Faeroe", "Atlantic/Faroe"),
    ("Europe/Kiev", "Europe/Kyiv"),
    ("Europe/Uzhgorod", "Europe/Kyiv"),
    ("Europe/Zaporozhye", "Europe/Kyiv"),
    ("Pacific/Enderbury", "Pacific/Kanton"),
    ("Pacific/Truk", "Pacific/Chuuk"),
];

/// Whether it is one time zone, whichever of its names somebody uses.
#[must_use]
pub fn is_same_zone(one: &str, other: &str) -> bool {
    let current = |zone| {
        let renamed = RENAMED.iter().find(|(old, _)| *old == zone);
        renamed.map_or(zone, |(_, new)| *new)
    };
    current(one) == current(other)
}

fn also_spoken(country: &str) -> impl Iterator<Item = &'static str> {
    let also = ALSO_SPOKEN.iter().find(|(code, _)| *code == country);
    also.into_iter().flat_map(|(_, list)| list.split(' '))
}

/// What most people of a country speak. `None`: nobody knows.
fn likely_language(country: &str) -> Option<String> {
    let mut id: LanguageIdentifier = format!("und-{country}").parse().ok()?;
    LocaleExpander::new_extended().maximize(&mut id);
    (!id.language.is_unknown()).then(|| id.language.to_string())
}

/// The language a browser is set up in there, with the country: `de-DE`. English when nothing is
/// known.
fn main_language(country: &str, engine: &EngineId) -> String {
    let likely = likely_language(country).filter(|likely| speaks(engine, likely));
    let also = || also_spoken(country).find(|also| speaks(engine, also));
    let language = likely.as_deref().or_else(also).unwrap_or("en");
    format!("{language}-{country}")
}

fn is_spoken(language: &str, country: &str) -> bool {
    let language = language.split('-').next().unwrap_or(language);
    likely_language(country).map_or(language == "en", |likely| likely == language)
        || also_spoken(country).any(|spoken| spoken == language)
}

/// Whether a computer with these settings may stand in this place: it tells the time of there, or
/// speaks to its person as people do there.
#[must_use]
pub fn may_be_at(place: &Place, language: &str, time_zone: &str) -> bool {
    let region = language.rsplit_once('-').map(|(_, region)| region);
    let is_there = |zone: &str| is_same_zone(zone, time_zone);
    region == Some(&place.country) || place.time_zone.as_deref().is_some_and(is_there)
}

/// A place in the same city: people do not all live in the middle of it. The same profile is
/// always at the same one.
#[must_use]
pub fn around(point: Point, seed: &IdentitySeed) -> Point {
    /// About three kilometres to each side.
    const REACH: usize = 27_000;
    let mut draw = Draw::new(seed, "geolocation");
    let mut shift = || i32::try_from(draw.below(2 * REACH)).unwrap_or(0) - 27_000;
    Point {
        latitude: (point.latitude + shift()).clamp(-90_000_000, 90_000_000),
        longitude: (point.longitude + shift()).clamp(-180_000_000, 180_000_000),
    }
}

/// What a site would find odd. `None`: everything agrees, or the place is not known well
/// enough to tell.
#[must_use]
pub fn question(identity: &Identity, place: &Place) -> Option<GeoQuestion> {
    let wanted = place.time_zone.as_deref()?;
    let geo = identity.geo.as_ref();
    let own_zone = geo.map(|geo| geo.time_zone.as_str());
    let own_language = geo
        .and_then(|geo| geo.languages.first())
        .map(String::as_str);
    let time_zone = own_zone
        .is_none_or(|own| !is_same_zone(own, wanted))
        .then(|| difference(own_zone, wanted));
    let language = own_language
        .is_none_or(|own| !is_spoken(own, &place.country))
        .then(|| {
            let wanted = main_language(&place.country, &identity.engine());
            difference(own_language, &wanted)
        });
    (time_zone.is_some() || language.is_some()).then(|| GeoQuestion {
        place: Some(place.clone()),
        time_zone,
        language,
    })
}

/// The place most of those who know the address believe in: services of the internet, the most
/// trusted one first, and our own base. When nobody agrees, the first one is right: sites ask
/// such services too.
#[must_use]
pub fn agreed(told: Vec<Place>, ours: Option<Place>) -> Option<Place> {
    let network = ours.as_ref().and_then(|ours| ours.network.clone());
    let is_known = |place: &Place| {
        let zone = place.time_zone.as_deref();
        zone.is_some_and(crate::edit::is_time_zone)
    };
    let told = told.into_iter().filter(is_known);
    let mut all: Vec<Place> = told.chain(ours).collect();
    let same = |one: &Place, other: &Place| {
        let zones = one.time_zone.as_deref().zip(other.time_zone.as_deref());
        let has_same_zone = zones.map_or(one.time_zone == other.time_zone, |(one, other)| {
            is_same_zone(one, other)
        });
        one.country == other.country && has_same_zone
    };
    let votes = |place: &Place| all.iter().filter(|other| same(place, other)).count();
    // The first of the best ones: `max_by_key` would give the last.
    let best = (0..all.len()).rev().max_by_key(|ix| votes(&all[*ix]))?;
    let mut place = all.swap_remove(best);
    place.network = network.or(place.network);
    Some(place)
}

fn difference(own: Option<&str>, wanted: &str) -> Difference {
    Difference {
        own: own.map(str::to_owned),
        wanted: wanted.to_owned(),
    }
}

/// The languages and the time zone of an ordinary computer in this place. The languages sites `know`
/// of the profile stay where they are spoken: [`question`] does not name them then.
#[must_use]
pub fn fitted(identity: &Identity, place: &Place, known: Option<&Geo>) -> Option<Geo> {
    let fits = |own: &&Vec<String>| {
        let main = own.first();
        main.is_some_and(|main| is_spoken(main, &place.country))
    };
    let known = known.map(|geo| &geo.languages).filter(fits);
    let usual = || {
        let engine = identity.engine();
        languages(&main_language(&place.country, &engine), &engine)
    };
    Some(Geo {
        languages: known.cloned().unwrap_or_else(usual),
        time_zone: place.time_zone.clone()?,
        geolocation: identity.geo.as_ref().map_or_default(|geo| geo.geolocation),
    })
}

#[cfg(test)]
mod tests {
    use hp_domain::identity::{Computer, DeviceKind, Geolocation, Os, OsFamily};

    use super::*;

    fn identity(geo: Option<Geo>) -> Identity {
        let computer = Computer {
            os: Os {
                family: OsFamily::Windows,
                version: "11".to_owned(),
            },
            cores: 8,
            memory_gb: None,
            monitor: None,
            fonts: [].into(),
            language: None,
            time_zone: None,
        };
        let seed = IdentitySeed::from_bytes([7; 16]);
        let engine = EngineId::ALIASMODE;
        Identity {
            geo,
            ..crate::generate(&engine, DeviceKind::This, &computer, seed, 0)
        }
    }

    fn geo(language: &str, time_zone: &str) -> Geo {
        Geo {
            languages: vec![language.to_owned(), "en".to_owned()],
            time_zone: time_zone.to_owned(),
            geolocation: Geolocation::Blocked,
        }
    }

    fn place(country: &str, time_zone: &str) -> Place {
        Place {
            country: country.to_owned(),
            city: None,
            time_zone: Some(time_zone.to_owned()),
            network: None,
            point: None,
        }
    }

    #[test]
    fn every_country_has_its_language() {
        for (country, language) in [
            ("DE", "de"),
            ("AT", "de"),
            ("CH", "de"),
            ("FR", "fr"),
            ("GB", "en"),
            ("US", "en"),
            ("BR", "pt"),
            ("PT", "pt"),
            ("MX", "es"),
            ("RU", "ru"),
            ("UA", "uk"),
            ("PL", "pl"),
            ("TR", "tr"),
            ("JP", "ja"),
            ("KR", "ko"),
            ("CN", "zh"),
            ("TW", "zh"),
            ("VN", "vi"),
            ("ID", "id"),
            ("IN", "hi"),
            ("EG", "ar"),
            ("IL", "he"),
            ("GR", "el"),
            ("SE", "sv"),
            ("NO", "nb"),
            ("DK", "da"),
            ("CZ", "cs"),
            ("NL", "nl"),
            ("IT", "it"),
            ("RO", "ro"),
        ] {
            for engine in [EngineId::ALIASMODE, EngineId::CAMOUCAT] {
                let wanted = format!("{language}-{country}");
                assert_eq!(main_language(country, &engine), wanted);
            }
        }
        for (country, chrome, fox) in [
            ("GH", "en", "en"),
            ("SN", "fr", "fr"),
            ("PY", "es", "es"),
            ("GL", "da", "da"),
            ("AZ", "ru", "az"),
            ("IS", "en", "is"),
            ("ET", "am", "en"),
            ("ZZ", "en", "en"),
        ] {
            let of = |engine| main_language(country, &engine);
            assert_eq!(of(EngineId::ALIASMODE), format!("{chrome}-{country}"));
            assert_eq!(of(EngineId::CAMOUCAT), format!("{fox}-{country}"));
        }
    }

    #[test]
    fn a_browser_speaks_the_language_it_gets_and_nobody_finds_it_odd() {
        let letters = || ('A'..='Z').map(String::from);
        let countries =
            letters().flat_map(|first| letters().map(move |other| first.clone() + &other));
        let mut odd = Vec::new();
        for country in countries {
            for engine in [EngineId::ALIASMODE, EngineId::CAMOUCAT] {
                let main = main_language(&country, &engine);
                let (language, _) = main.split_once('-').unwrap();
                if !speaks(&engine, language) || !is_spoken(language, &country) {
                    odd.push(main);
                }
            }
        }
        assert_eq!(odd, Vec::<String>::new());
    }

    #[test]
    fn a_fingerprint_of_the_place_raises_no_question() {
        for (own, place) in [
            (geo("de-DE", "Europe/Berlin"), place("DE", "Europe/Berlin")),
            (geo("ru-UA", "Europe/Kiev"), place("UA", "Europe/Kyiv")),
            (geo("fr-CH", "Europe/Zurich"), place("CH", "Europe/Zurich")),
            (geo("en-GH", "Africa/Accra"), place("GH", "Africa/Accra")),
            (geo("ak-GH", "Africa/Accra"), place("GH", "Africa/Accra")),
            (
                geo("es-PY", "America/Asuncion"),
                place("PY", "America/Asuncion"),
            ),
            (
                geo("es-US", "America/New_York"),
                place("US", "America/New_York"),
            ),
        ] {
            assert_eq!(question(&identity(Some(own)), &place), None, "{place:?}");
        }
        let nowhere = Place {
            time_zone: None,
            ..place("DE", "")
        };
        assert_eq!(question(&identity(None), &nowhere), None);
    }

    #[test]
    fn most_of_those_who_know_the_address_are_right() {
        let denver = || place("US", "America/Denver");
        let chicago = || Place {
            network: Some("Example Net".to_owned()),
            ..place("US", "America/Chicago")
        };
        let zone = |told: Vec<Place>, ours| agreed(told, ours).and_then(|place| place.time_zone);
        let (west, middle) = (
            Some("America/Denver".to_owned()),
            Some("America/Chicago".to_owned()),
        );
        assert_eq!(zone(vec![denver(), denver()], Some(chicago())), west);
        assert_eq!(zone(vec![denver(), chicago()], Some(chicago())), middle);
        assert_eq!(zone(vec![denver()], Some(chicago())), west);
        assert_eq!(
            zone(vec![place("US", "Mars/Olympus")], Some(chicago())),
            middle
        );
        assert_eq!(zone(Vec::new(), Some(chicago())), middle);
        assert_eq!(agreed(Vec::new(), None), None);
        // Whom the address belongs to is told by our base.
        let place = agreed(vec![denver()], Some(chicago())).unwrap();
        assert_eq!(place.network.as_deref(), Some("Example Net"));
        let ukraine = vec![place_of("Europe/Kiev"), denver()];
        let ours = Some(place_of("Europe/Kyiv"));
        assert_eq!(zone(ukraine, ours), Some("Europe/Kiev".to_owned()));
    }

    fn place_of(time_zone: &str) -> Place {
        place("UA", time_zone)
    }

    #[test]
    fn a_computer_is_where_its_clock_or_its_language_is() {
        let kyiv = place("UA", "Europe/Kyiv");
        for (language, time_zone, wanted) in [
            ("uk-UA", "Europe/Kiev", true),
            ("en-US", "Europe/Kiev", true),
            // A clock that was set to another place.
            ("uk-UA", "America/New_York", true),
            ("en-US", "America/New_York", false),
            ("uk", "America/New_York", false),
        ] {
            let is_there = may_be_at(&kyiv, language, time_zone);
            assert_eq!(is_there, wanted, "{language} {time_zone}");
        }
    }

    #[test]
    fn a_question_names_only_what_differs() {
        let own = identity(Some(geo("en-US", "America/New_York")));
        let asked = question(&own, &place("US", "America/Chicago")).unwrap();
        assert_eq!(asked.language, None);
        assert_eq!(asked.time_zone.unwrap().wanted, "America/Chicago");
        let asked = question(&own, &place("DE", "Europe/Berlin")).unwrap();
        let language = asked.language.unwrap();
        assert_eq!(
            (language.own.as_deref(), language.wanted.as_str()),
            (Some("en-US"), "de-DE")
        );
        assert_eq!(
            question(&identity(None), &place("DE", "Europe/Berlin"))
                .unwrap()
                .time_zone
                .unwrap()
                .own,
            None
        );
    }
}
