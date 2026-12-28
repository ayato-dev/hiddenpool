//! What of the folders with the data is of this program. A person may have chosen one with things of
//! their own in it, and nothing but this is ever deleted there.

use hp_domain::profile::EngineId;

/// The two files of a base of places.
pub(crate) const BASES: [&str; 2] = ["dbip-city-lite", "dbip-asn-lite"];
/// How the package of a newer version of the program itself begins.
pub(crate) const PROGRAM: &str = "hiddenpool";
/// The ending of a file on its way.
pub(crate) const PART: &str = ".part";
/// How the folder of a version is called before it is one, and after that.
pub(crate) const STAGING: &str = ".staging-";
pub(crate) const TRASH: &str = ".trash-";

/// Whether the name begins with one of `ours`, and more follows.
fn is_of(name: &str, ours: &[&str]) -> bool {
    let is_it = |own: &&str| {
        name.strip_prefix(*own)
            .is_some_and(|rest| rest.starts_with('-'))
    };
    ours.iter().any(is_it)
}

/// A file on its way from the network.
#[must_use]
pub fn is_download(name: &str) -> bool {
    let engines = EngineId::ALL;
    let engines: Vec<&str> = engines.iter().map(EngineId::as_str).collect();
    let is_ours = [&engines[..], &BASES, &[PROGRAM]];
    name.ends_with(PART) && is_ours.iter().any(|ours| is_of(name, ours))
}

/// A file with places, whole or not. A crash on a Mac may leave a copy of one with a longer name.
#[must_use]
pub fn is_geo_file(name: &str) -> bool {
    is_of(name, &BASES) && name.contains(".mmdb")
}

/// A folder of an installation or a removal, finished or not.
pub(crate) fn is_beside(name: &str) -> bool {
    name.starts_with(STAGING) || name.starts_with(TRASH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_person_has_there_is_not_ours() {
        for name in [
            "aliasmode-159.0.1.zip.part",
            "dbip-asn-lite-2026-11.mmdb.gz.part",
            "hiddenpool-0a1b.part",
        ] {
            assert!(is_download(name), "{name}");
        }
        for name in [
            "film.mkv",
            "film.mkv.part",
            "tor.zip.part",
            "torrents-1.zip.part",
        ] {
            assert!(!is_download(name), "{name}");
        }
        for name in [
            "dbip-city-lite-2026-11.mmdb",
            "dbip-asn-lite-2026-11.mmdb.new",
            "dbip-asn-lite-2026-11.mmdb.0a1b",
        ] {
            assert!(is_geo_file(name), "{name}");
        }
        assert!(!is_geo_file("GeoLite2-City.mmdb") && !is_geo_file("dbip-city-lite-2026-11.csv"));
        assert!(is_beside(".trash-1.0-a") && !is_beside(".git"));
    }
}
