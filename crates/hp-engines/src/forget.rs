//! What extensions have kept in a profile, for when they are gone for good. No browser deletes that
//! itself for an extension that it gets from us. The browser of the profile must not run.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use hp_domain::extension::Family;
use hp_platform::files::{is_safe_name, patiently, remove_folder};
use rusqlite::{Connection, OpenFlags};
use uuid::Uuid;

use crate::foreign::preference;

/// The preference of Firefox with the names it has given to extensions: what each of them keeps lies
/// under its own.
pub(crate) const NAMES_OF_EXTENSIONS: &str = "extensions.webextensions.uuids";

/// Deletes what the extensions with these identifiers have kept. What they share with the pages of
/// sites stays.
pub fn forget_extensions(profile: &Path, family: Family, ids: &[String]) -> io::Result<()> {
    let browser = profile.join("browser");
    let mut ids = ids.to_vec();
    // Each becomes the name of a folder.
    ids.retain(|id| is_safe_name(id));
    match family {
        Family::Chromium => in_chromium(&browser.join("Default"), &ids),
        Family::Firefox => in_firefox(&browser, &ids),
    }
}

fn in_chromium(data: &Path, ids: &[String]) -> io::Result<()> {
    let places = ids.iter().flat_map(|id| {
        [
            format!("Local Extension Settings/{id}"),
            format!("Sync Extension Settings/{id}"),
            format!("IndexedDB/chrome-extension_{id}_0.indexeddb.leveldb"),
            format!("IndexedDB/chrome-extension_{id}_0.indexeddb.blob"),
        ]
    });
    delete(places.map(|place| data.join(place)))
}

fn in_firefox(browser: &Path, ids: &[String]) -> io::Result<()> {
    let names = names_in(browser)?;
    let names = ids.iter().filter_map(|id| names.get(id));
    let names: Vec<_> = names
        .map(|name| format!("moz-extension+++{name}"))
        .collect();
    // `storage.local` has a place of its own, where more follows the name.
    let is_of_them = |place: &PathBuf| {
        let there = place.file_name().unwrap_or_default().to_string_lossy();
        names.iter().any(|name| there.starts_with(name))
    };
    let places = std::fs::read_dir(browser.join("storage").join("default"));
    let places = places.into_iter().flatten().flatten();
    delete(places.map(|entry| entry.path()).filter(is_of_them))?;
    let older = browser.join("browser-extension-data");
    delete(ids.iter().map(|id| older.join(id)))?;
    forget_synced(browser, ids).map_err(io::Error::other)
}

fn delete(mut places: impl Iterator<Item = PathBuf>) -> io::Result<()> {
    places.try_for_each(|place| patiently(|| remove_folder(&place)))
}

fn names_in(browser: &Path) -> io::Result<BTreeMap<String, Uuid>> {
    let text = match std::fs::read(browser.join("prefs.js")) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        text => text?,
    };
    let text = String::from_utf8_lossy(&text);
    let mut preferences = text.lines().filter_map(preference);
    let names = preferences.find(|(name, _)| name == NAMES_OF_EXTENSIONS);
    // Those nobody can read Firefox gives anew.
    let names = names.and_then(|(_, names)| serde_json::from_str(names.as_str()?).ok());
    Ok(names.unwrap_or_default())
}

/// `storage.sync` of all extensions of Firefox is one database.
fn forget_synced(browser: &Path, ids: &[String]) -> rusqlite::Result<()> {
    let file = browser.join("storage-sync-v2.sqlite");
    if !file.exists() {
        return Ok(());
    }
    let synced = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    // Otherwise only the way to it would go.
    synced.pragma_update(None, "secure_delete", 1)?;
    let mut forget = synced.prepare("DELETE FROM storage_sync_data WHERE ext_id = ?1")?;
    for id in ids {
        forget.execute([id])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn is_there(profile: &Path, places: &[String]) -> Vec<bool> {
        let places = places.iter().map(|place| profile.join(place).exists());
        places.collect()
    }

    fn make(profile: &Path, places: &[String]) {
        for place in places {
            std::fs::create_dir_all(profile.join(place)).unwrap();
        }
    }

    #[test]
    fn of_chromium_goes_what_these_extensions_have_kept() {
        let profile = tempfile::tempdir().unwrap();
        let profile = profile.path();
        let [gone, kept] = ["a", "b"].map(|letter| letter.repeat(32));
        let places = |id: &str| {
            [
                format!("browser/Default/Local Extension Settings/{id}"),
                format!("browser/Default/IndexedDB/chrome-extension_{id}_0.indexeddb.leveldb"),
            ]
        };
        for id in [&gone, &kept] {
            make(profile, &places(id));
        }
        let ids = [gone.as_str(), "..", "", "a@b.c"].map(str::to_owned);
        for profile in [profile, &profile.join("new")] {
            forget_extensions(profile, Family::Chromium, &ids).unwrap();
        }
        assert_eq!(is_there(profile, &places(&gone)), [false; 2]);
        assert_eq!(is_there(profile, &places(&kept)), [true; 2]);
    }

    #[test]
    fn of_firefox_goes_what_lies_under_their_names_and_in_the_common_places() {
        let profile = tempfile::tempdir().unwrap();
        let (profile, browser) = (profile.path(), profile.path().join("browser"));
        let both = ["gone@test", "kept@test"].map(|id| (id, Uuid::new_v4()));
        let places = |(id, name): (&str, Uuid)| {
            [
                format!("browser/storage/default/moz-extension+++{name}"),
                format!("browser/storage/default/moz-extension+++{name}^userContextId=4294967295"),
                format!("browser/browser-extension-data/{id}"),
            ]
        };
        let synced = |profile: &Path| {
            let file = profile.join("browser/storage-sync-v2.sqlite");
            Connection::open(file).unwrap()
        };
        for one in both {
            make(profile, &places(one));
        }
        let table = "CREATE TABLE storage_sync_data (ext_id TEXT NOT NULL PRIMARY KEY, data TEXT)";
        synced(profile).execute(table, []).unwrap();
        for (id, _) in both {
            let row = "INSERT INTO storage_sync_data VALUES (?1, '{}')";
            synced(profile).execute(row, [id]).unwrap();
        }
        let names = json!(json!(BTreeMap::from(both)).to_string());
        let settings =
            format!("user_pref(\"a\", 1);\nuser_pref(\"{NAMES_OF_EXTENSIONS}\", {names});\n");
        std::fs::write(browser.join("prefs.js"), settings).unwrap();

        let [gone, kept] = both;
        let ids = [gone.0, "..", "nameless@test"].map(str::to_owned);
        for profile in [profile, &profile.join("new")] {
            forget_extensions(profile, Family::Firefox, &ids).unwrap();
        }
        assert_eq!(is_there(profile, &places(gone)), [false; 3]);
        assert_eq!(is_there(profile, &places(kept)), [true; 3]);
        let left = "SELECT group_concat(ext_id) FROM storage_sync_data";
        let left: String = synced(profile)
            .query_row(left, [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, kept.0);
    }
}
