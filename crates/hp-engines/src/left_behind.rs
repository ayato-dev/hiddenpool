//! What of the data of a profile stays behind when it goes to another computer in a file (08 §4). The
//! names are those of the sources of Chromium and Firefox 159.

use std::collections::BTreeSet;

use hp_domain::command::transfer::FilePart;
use hp_domain::extension::Family;
use hp_domain::profile::EngineId;

use crate::made_again::is_made_again;

/// `name`: below the folder of the profile, with `/`. Whatever lies in a folder that stays behind
/// stays there too.
#[must_use]
pub fn stays_behind(engine: &EngineId, name: &str, without: &BTreeSet<FilePart>) -> bool {
    let (place, inside) = name.split_once('/').unwrap_or((name, ""));
    let is_of_extensions = || match (place, Family::of(engine)) {
        ("browser", Family::Chromium) => of_chromium(inside),
        ("browser", Family::Firefox) => of_firefox(inside),
        _ => place == "ext-firefox.json",
    };
    is_made_again(engine, name)
        || place == "downloads" && without.contains(&FilePart::Downloads)
        || without.contains(&FilePart::Extensions) && is_of_extensions()
}

/// What they have kept for themselves in the common storage of all pages cannot be told apart.
fn of_chromium(name: &str) -> bool {
    let Some(name) = name.strip_prefix("Default/") else {
        return false;
    };
    let (place, inside) = name.split_once('/').unwrap_or((name, ""));
    match place {
        "Storage" => inside == "ext" || inside.starts_with("ext/"),
        "IndexedDB" => inside.starts_with("chrome-extension_"),
        // Nothing else is taken out of these on the other side.
        "Preferences" | "Secure Preferences" => true,
        _ => place.contains("Extension"),
    }
}

fn of_firefox(name: &str) -> bool {
    [
        "extension",
        "browser-extension-data",
        "addonStartup",
        "storage-sync",
        "storage/default/moz-extension",
    ]
    .iter()
    .any(|start| name.starts_with(start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_person_leaves_out_stays_with_all_that_is_in_it() {
        let stays = |engine: &EngineId, name: &str, without: &[FilePart]| {
            stays_behind(engine, name, &without.iter().copied().collect())
        };
        let (chrome, firefox) = (EngineId::ALIASMODE, EngineId::CAMOUCAT);
        for (engine, name) in [
            (&chrome, "browser/Default/Extensions"),
            (
                &chrome,
                "browser/Default/Local Extension Settings/a/CURRENT",
            ),
            (
                &chrome,
                "browser/Default/IndexedDB/chrome-extension_a_0.indexeddb.leveldb",
            ),
            (&chrome, "browser/Default/Storage/ext/a"),
            (&chrome, "browser/Default/Secure Preferences"),
            (&firefox, "ext-firefox.json"),
            (&firefox, "browser/extensions/a@b.c.xpi"),
            (
                &firefox,
                "browser/storage/default/moz-extension+++1-2/idb/1.sqlite",
            ),
            (&firefox, "browser/storage-sync-v2.sqlite-wal"),
        ] {
            assert!(stays(engine, name, &[FilePart::Extensions]), "{name}");
            assert!(!stays(engine, name, &[FilePart::Downloads]), "{name}");
        }
        for (engine, name) in [
            (&chrome, "browser/Default/Network/Cookies"),
            (
                &chrome,
                "browser/Default/IndexedDB/https_a.example_0.indexeddb.leveldb",
            ),
            (&chrome, "browser/Default/Local Storage/leveldb"),
            (&firefox, "browser/storage/default/https+++a.example"),
            (&firefox, "browser/cookies.sqlite"),
        ] {
            assert!(!stays(engine, name, &FilePart::ALL), "{name}");
        }
        assert!(stays(
            &chrome,
            "downloads/a/report.pdf",
            &[FilePart::Downloads]
        ));
        assert!(!stays(&chrome, "downloads", &[FilePart::Extensions]));
        assert!(stays(&chrome, "browser/Default/Cache", &[]));
    }
}
