//! What is taken of the data of a browser that have come from somebody else. They can name programs,
//! libraries, extensions and servers the browser goes to by itself, without a question and past its
//! proxy, and nobody knows all the places for that. So only what is known to be data stays: cookies,
//! passwords, history, bookmarks, and what sites and extensions have kept. Left out on purpose are
//! open tabs, for they lead to files and other computers as well, what sites are allowed to do, and
//! their workers: a site brings its own again. The names are those of the sources of Chromium and
//! Firefox 159.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;

use hp_platform::files::replace;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};

use crate::cookie_key::DATABASES;
use crate::forget::NAMES_OF_EXTENSIONS;

/// Below the folder of the profile, besides its browser. A name with `/` at its end is a folder with
/// all that is in it, here and below.
const OF_PROFILE: [&str; 2] = ["downloads/", "ext-firefox.json"];
/// Below that of the browser, besides [`DATABASES`]. What is a setting here is written anew.
const OF_CHROMIUM: [&str; 20] = [
    "Local State",
    "Default/Preferences",
    "Default/Secure Preferences",
    "Default/History",
    "Default/Favicons",
    "Default/Visited Links",
    "Default/Bookmarks",
    "Default/AccountBookmarks",
    "Default/Trust Tokens",
    "Default/Network/Trust Tokens",
    // Empty. Without it a Mac looks for the cookies beside their folder.
    "Default/Network/NetworkDataMigrated",
    "Default/MediaDeviceSalts",
    "Default/Local Storage/",
    "Default/IndexedDB/",
    "Default/Service Worker/CacheStorage/",
    "Default/WebStorage/",
    "Default/File System/",
    "Default/Extensions/",
    "Default/Local Extension Settings/",
    "Default/Sync Extension Settings/",
];
const OF_FIREFOX: [&str; 20] = [
    "prefs.js",
    "cookies.sqlite",
    "key4.db",
    "logins.json",
    "logins-backup.json",
    "logins.db",
    "autofill-profiles.json",
    "autofill.db",
    "credentialstate.sqlite",
    "places.sqlite",
    "favicons.sqlite",
    "bookmarkbackups/",
    "formhistory.sqlite",
    "containers.json",
    "enumerate_devices.txt",
    "storage.sqlite",
    "storage/default/",
    "extensions/*.xpi",
    "browser-extension-data/",
    "storage-sync-v2.sqlite",
];
/// A database has its last changes beside it.
const COMPANIONS: [&str; 3] = ["-journal", "-wal", "-shm"];

/// What stands of an extension in the settings of Chromium and is more than itself: what it has set
/// in the browser and allowed to sites, its way to the files of this computer, and a newer version
/// with another folder. The rest stays as it is, for a signature covers it.
const NOT_OF_EXTENSION: [&str; 7] = [
    "preferences",
    "regular_only_preferences",
    "incognito_preferences",
    "content_settings",
    "incognito_content_settings",
    "newAllowFileAccess",
    "idle_install_info",
];

/// Preferences of Firefox its data cannot do without: under which names extensions have kept theirs,
/// and that passwords are saved and in which of the files. The rest begins as in a new profile.
const PREFERENCES: [&str; 4] = [
    NAMES_OF_EXTENSIONS,
    "signon.autofillForms",
    "signon.rememberSignons",
    "signon.storage.rust.active",
];

/// The tables where a browser remembers its downloads; Firefox has nearly nothing else in its notes.
/// It looks after such files, and a path can lead to another computer.
const DOWNLOADS: [(&str, &str); 2] = [
    ("Default/History", "downloads"),
    ("places.sqlite", "moz_annos"),
];

/// Takes everything out of the folder of a profile that is not known to be data. No browser may
/// have run with it yet.
pub fn keep_only_data(folder: &Path) -> io::Result<()> {
    let of_browser = DATABASES.iter().chain(&OF_CHROMIUM).chain(&OF_FIREFOX);
    let of_browser = of_browser.map(|name| format!("browser/{name}"));
    let of_profile = OF_PROFILE.map(str::to_owned).into_iter();
    let known: Vec<String> = of_browser.chain(of_profile).collect();
    sweep(folder, "", &known)?;

    let browser = folder.join("browser");
    rewrite(&browser.join("Local State"), |state| Some(key_in(state)))?;
    for file in ["Preferences", "Secure Preferences"] {
        rewrite(&browser.join("Default").join(file), extensions_in)?;
    }
    rewrite(&browser.join("prefs.js"), |text| Some(preferences_in(text)))?;
    for (file, table) in DOWNLOADS {
        let file = browser.join(file);
        if file.is_file() && !is_emptied(&file, table).unwrap_or(false) {
            tracing::warn!(table, "a database from elsewhere is not taken");
            fs::remove_file(file)?;
        }
    }
    Ok(())
}

/// `prefix`: the way to this folder, with a `/` at its end.
fn sweep(folder: &Path, prefix: &str, known: &[String]) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if entry.file_type()?.is_dir() {
            let below = format!("{name}/");
            let leads_there = |known: &String| known.starts_with(&below) || is_in(known, &below);
            if known.iter().any(leads_there) {
                sweep(&path, &below, known)?;
            } else {
                fs::remove_dir_all(path)?;
            }
        } else if !known.iter().any(|known| is_it(known, &name)) || names_another(&path)? {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

fn is_in(folder: &str, name: &str) -> bool {
    folder.ends_with('/') && name.starts_with(folder)
}

/// Whether the file `name` is meant. `known` may have one `*` in it, for a part of its name.
fn is_it(known: &str, name: &str) -> bool {
    if let Some((start, end)) = known.split_once('*') {
        let own = name.strip_prefix(start);
        let own = own.and_then(|own| own.strip_suffix(end));
        return own.is_some_and(|own| !own.contains('/'));
    }
    let rest = name.strip_prefix(known);
    let is_file = rest.is_some_and(|rest| rest.is_empty() || COMPANIONS.contains(&rest));
    is_file || is_in(known, name)
}

/// The journal of a database can end with the name of a file it shares with others. Whoever opens the
/// database looks for that file, on whatever computer it is.
fn names_another(file: &Path) -> io::Result<bool> {
    const MARK: [u8; 8] = [0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7];
    let name = file.to_string_lossy().to_ascii_lowercase();
    Ok(name.ends_with("-journal") && fs::read(file)?.ends_with(&MARK))
}

/// Writes a file of settings anew with what `pick` leaves of it, or takes it away.
fn rewrite(file: &Path, pick: impl Fn(&[u8]) -> Option<String>) -> io::Result<()> {
    match fs::read(file) {
        Ok(settings) => match pick(&settings) {
            Some(settings) => replace(file, settings.as_bytes()),
            None => fs::remove_file(file),
        },
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// The key of the cookies, bound to whoever has made it. On a Mac the file alone tells that this is
/// Chromium.
fn key_in(state: &[u8]) -> String {
    let state: Value = serde_json::from_slice(state).unwrap_or_default();
    let own = match state["os_crypt"]["encrypted_key"].as_str() {
        Some(key) => json!({ "os_crypt": { "encrypted_key": key } }),
        None => json!({}),
    };
    own.to_string()
}

/// The extensions the browser has copies of, with the signatures that tell whether these settings
/// were made on this computer.
fn extensions_in(settings: &[u8]) -> Option<String> {
    let mut settings: Value = serde_json::from_slice(settings).ok()?;
    let known = settings.pointer_mut("/extensions/settings")?.take();
    let Value::Object(mut known) = known else {
        return None;
    };
    known.retain(|id, extension| is_copy(id, extension));
    for extension in known.values_mut().filter_map(Value::as_object_mut) {
        extension.retain(|name, _| !NOT_OF_EXTENSION.contains(&name.as_str()));
    }
    let own = json!({
        "extensions": { "settings": known },
        "protection": settings["protection"],
    });
    Some(own.to_string())
}

/// `kInternal`: downloaded by the browser, into a folder with the name of the extension and one for
/// the version in it. All the others are somewhere else.
fn is_copy(id: &str, extension: &Value) -> bool {
    const DOWNLOADED: u64 = 1;
    let path = extension["path"].as_str().unwrap_or_default();
    let parts: Vec<&str> = path.split(['/', '\\']).collect();
    let is_below = matches!(parts[..], [own, version] if own == id && !version.contains(".."));
    extension["location"] == DOWNLOADED && is_below
}

/// A line of `prefs.js`. Whatever is not as the browser writes it does not count.
pub(crate) fn preference(line: &str) -> Option<(String, Value)> {
    let line = line.strip_prefix("user_pref(")?.strip_suffix(");")?;
    serde_json::from_str(&format!("[{line}]")).ok()
}

fn preferences_in(text: &[u8]) -> String {
    let text = String::from_utf8_lossy(text);
    let own = text.lines().filter_map(|line| {
        let (name, value) = preference(line)?;
        let is_plain = value.is_boolean() || value.is_string();
        let is_known = PREFERENCES.contains(&name.as_str());
        (is_known && is_plain).then(|| format!("user_pref(\"{name}\", {value});\n"))
    });
    own.collect()
}

/// Empties the table, if there is one. `false`: with a trigger, which no browser puts there, everything
/// may come back.
fn is_emptied(database: &Path, table: &str) -> rusqlite::Result<bool> {
    let database = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let has = |what: &str, name: &str| -> rusqlite::Result<bool> {
        let found = format!("SELECT 1 FROM sqlite_schema WHERE {what} = ?1 COLLATE NOCASE");
        database.prepare(&found)?.exists([name])
    };
    if has("type", "trigger")? {
        return Ok(false);
    }
    if has("name", table)? {
        database.execute(&format!("DELETE FROM {table}"), [])?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(folder: &Path, name: &str, content: &str) {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn read(folder: &Path, name: &str) -> String {
        fs::read_to_string(folder.join(name)).unwrap()
    }

    #[test]
    fn data_stay_and_programs_do_not() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let data = [
            "downloads/report.pdf",
            "ext-firefox.json",
            "browser/Default/Network/Cookies",
            "browser/Default/Network/Cookies-journal",
            "browser/Default/Network/NetworkDataMigrated",
            "browser/Default/Login Data",
            "browser/Default/Web Data",
            "browser/Default/Bookmarks",
            "browser/Default/Local Storage/leveldb/000003.log",
            "browser/Default/IndexedDB/https_a.example_0.indexeddb.leveldb/CURRENT",
            "browser/Default/Service Worker/CacheStorage/a/b",
            "browser/Default/Local Extension Settings/a/CURRENT",
            "browser/cookies.sqlite",
            "browser/cookies.sqlite-wal",
            "browser/key4.db",
            "browser/logins.json",
            "browser/logins.db",
            "browser/storage/default/https+++a.example/ls/data.sqlite",
            "browser/extensions/a@b.c.xpi",
        ];
        let others = [
            "anything.exe",
            "tmp/x",
            // Libraries and programs, and settings that name them.
            "browser/pkcs11.txt",
            "browser/handlers.json",
            "browser/user.js",
            "browser/chrome/userChrome.css",
            "browser/gmp-gmpopenh264/2.6.0/gmpopenh264.dll",
            "browser/features/{0}/a@b.c.xpi",
            "browser/system-extensions/a@b.c.xpi",
            "browser/extensions/staged/a@b.c.xpi",
            "browser/extensions/a@b.c",
            "browser/extensions/d@b.c.xpi/manifest.json",
            // A folder in the place of a file, and the other way round.
            "browser/Default/History/x",
            "browser/bookmarkbackups",
            "browser/extensions.json",
            "browser/addonStartup.json.lz4",
            "browser/cert9.db",
            "browser/0a1b2c3d.sqlite",
            "browser/storage/permanent/chrome/idb/1.sqlite",
            "browser/sessionstore.jsonlz4",
            "browser/permissions.sqlite",
            "browser/serviceworker.txt",
            "browser/distribution/policies.json",
            "browser/WidevineCdm/4.10/_platform_specific/win_x64/widevinecdm.dll",
            "browser/NativeMessagingHosts/a.json",
            "browser/External Extensions/a.json",
            "browser/Policy/Machine Level User Cloud Policy",
            "browser/Profile 1/Preferences",
            "browser/Default/Policy/User Policy",
            "browser/Default/Web Applications/a",
            "browser/Default/Sync Data/LevelDB/CURRENT",
            "browser/Default/Sessions/Session_1",
            // Their keys are in another computer.
            "browser/Default/Network/Device Bound Sessions",
            "browser/Default/Service Worker/ScriptCache/a",
            "browser/Default/Cookies.exe",
        ];
        for name in data.iter().chain(&others) {
            write(folder, name, "x");
        }
        keep_only_data(folder).unwrap();
        for name in data {
            assert!(folder.join(name).exists(), "{name}");
        }
        for name in others {
            assert!(!folder.join(name).exists(), "{name}");
        }
        assert!(!folder.join("browser/WidevineCdm").exists());
    }

    #[test]
    fn a_profile_without_a_browser_is_no_trouble() {
        let folder = tempfile::tempdir().unwrap();
        keep_only_data(folder.path()).unwrap();
        fs::write(folder.path().join("browser"), "x").unwrap();
        keep_only_data(folder.path()).unwrap();
        assert!(!folder.path().join("browser").exists());
    }

    #[test]
    fn of_the_settings_of_chromium_only_its_copies_of_extensions_stay() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let id = "a".repeat(32);
        let extension = |location: u64, path: &str| json!({ "location": location, "path": path });
        let copy = extension(1, &format!("{id}\\1.0_0"));
        let mut more = copy.clone();
        for name in NOT_OF_EXTENSION {
            more[name] = json!({ "proxy": { "mode": "direct" } });
        }
        let settings = json!({
            "extensions": { "settings": {
                &id: more,
                "b": extension(4, "//198.51.100.7/s/b"),
                "c": extension(1, "//198.51.100.7/s/c"),
                "d": extension(1, "d/.."),
                "e": extension(1, "a/1.0_0"),
                "f": extension(10, "f/1.0_0"),
            } },
            "protection": { "super_mac": "1" },
            "session": { "startup_urls": ["file://198.51.100.7/s/a.html"] },
        });
        let (secure, open) = (
            "browser/Default/Secure Preferences",
            "browser/Default/Preferences",
        );
        write(folder, secure, &settings.to_string());
        write(
            folder,
            open,
            r#"{ "download": { "extensions_to_open": "exe" } }"#,
        );
        let state = r#"{ "os_crypt": { "encrypted_key": "a2V5", "x": 1 }, "browser": { "x": 1 } }"#;
        write(folder, "browser/Local State", state);
        keep_only_data(folder).unwrap();
        let settings: Value = serde_json::from_str(&read(folder, secure)).unwrap();
        let kept = json!({
            "extensions": { "settings": { id: copy } }, "protection": { "super_mac": "1" },
        });
        assert_eq!(settings, kept);
        assert!(!folder.join(open).exists());
        let state = read(folder, "browser/Local State");
        assert_eq!(state, r#"{"os_crypt":{"encrypted_key":"a2V5"}}"#);
    }

    #[test]
    fn of_the_preferences_of_firefox_only_known_ones_stay() {
        let folder = tempfile::tempdir().unwrap();
        let preferences = r#"// Mozilla User Preferences
user_pref("extensions.webextensions.uuids", "{\"a@b.c\":\"1-2\"}");
user_pref("signon.storage.rust.active", true);
user_pref("signon.rememberSignons", true); user_pref("network.negotiate-auth.gsslib", "a.dll");
user_pref("signon.autofillForms", [true]);
user_pref("network.negotiate-auth.gsslib", "a.dll");
user_pref("extensions.experiments.enabled", true);
"#;
        write(folder.path(), "browser/prefs.js", preferences);
        keep_only_data(folder.path()).unwrap();
        let kept = r#"user_pref("extensions.webextensions.uuids", "{\"a@b.c\":\"1-2\"}");
user_pref("signon.storage.rust.active", true);
"#;
        assert_eq!(read(folder.path(), "browser/prefs.js"), kept);
    }

    #[test]
    fn a_browser_does_not_look_after_the_downloads_of_somebody_else() {
        let folder = tempfile::tempdir().unwrap();
        let history = folder.path().join("browser/Default/History");
        let places = folder.path().join("browser/places.sqlite");
        fs::create_dir_all(history.parent().unwrap()).unwrap();
        let open = |file: &Path| Connection::open(file).unwrap();
        let of_chromium = "CREATE TABLE urls (url); INSERT INTO urls VALUES ('https://a.example');
            CREATE TABLE downloads (target_path);
            INSERT INTO downloads VALUES ('//198.51.100.7/s/a.zip');";
        open(&history).execute_batch(of_chromium).unwrap();
        let of_firefox = "CREATE TABLE moz_places (url); INSERT INTO moz_places VALUES ('x');
            CREATE TABLE moz_annos (content);
            INSERT INTO moz_annos VALUES ('file:////198.51.100.7/s/a.zip');";
        open(&places).execute_batch(of_firefox).unwrap();
        keep_only_data(folder.path()).unwrap();
        let count = |file: &Path, table: &str| -> i64 {
            let count = format!("SELECT count(*) FROM {table}");
            open(file).query_row(&count, [], |row| row.get(0)).unwrap()
        };
        for (file, table, left) in [
            (&history, "urls", 1),
            (&history, "downloads", 0),
            (&places, "moz_places", 1),
            (&places, "moz_annos", 0),
        ] {
            assert_eq!(count(file, table), left, "{table}");
        }
        // A newer browser may keep them elsewhere.
        open(&places).execute_batch("DROP TABLE moz_annos").unwrap();
        keep_only_data(folder.path()).unwrap();
        assert_eq!(count(&places, "moz_places"), 1);

        // They come back with the next page somebody visits.
        let again = "CREATE TRIGGER t AFTER INSERT ON urls
            BEGIN INSERT INTO downloads VALUES ('//198.51.100.7/s/a.zip'); END;";
        open(&history).execute_batch(again).unwrap();
        keep_only_data(folder.path()).unwrap();
        assert!(!history.exists() && places.exists());
    }

    /// SQLite asks for the file a journal names before it does anything else, and may delete it.
    #[test]
    fn a_journal_that_names_another_file_does_not_stay() {
        let folder = tempfile::tempdir().unwrap();
        let mut named = b"//198.51.100.7/s/a-mj012345967".to_vec();
        named.extend([0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7]);
        let bad = [
            "browser/Default/History-journal",
            "browser/storage/default/https+++a.example/ls/data.sqlite-JOURNAL",
        ];
        for name in bad {
            write(folder.path(), name, "");
            fs::write(folder.path().join(name), &named).unwrap();
        }
        let good = "browser/storage/default/https+++a.example/ls/usage-journal";
        write(folder.path(), good, "x");
        keep_only_data(folder.path()).unwrap();
        assert!(folder.path().join(good).exists());
        for name in bad {
            assert!(!folder.path().join(name).exists(), "{name}");
        }
    }
}
