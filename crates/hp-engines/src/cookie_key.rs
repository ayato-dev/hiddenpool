//! The key of the cookies of a browser. On Windows Chromium makes one for each profile and binds
//! it to the person who is signed in, so on another computer their cookies would be lost. On a
//! Mac it would ask for the keychain at every start; [`QUIET`] makes it do without, and then the
//! key is the same everywhere. Firefox keeps its own beside the cookies, and nothing has to be
//! done for it.
//!
//! A profile carries its key along. Between the two systems that is not enough: every value
//! has to be written anew, see [`rewrite`].

mod lock;

use std::path::{Path, PathBuf};

use rusqlite::{Connection, ErrorCode, OpenFlags, params};
use zeroize::Zeroizing;

use lock::Lock;
#[cfg(target_os = "macos")]
use mac as system;
#[cfg(windows)]
use windows as system;

/// Chromium on a Mac: without the keychain.
#[cfg(target_os = "macos")]
pub const QUIET: &str = "--use-mock-keychain";

/// What Chromium keeps such values in, from the folder with its data.
pub const DATABASES: [&str; 7] = [
    "Default/Cookies",
    "Default/Network/Cookies",
    "Default/Extension Cookies",
    "Default/Login Data",
    "Default/Login Data For Account",
    "Default/Web Data",
    "Default/Account Web Data",
];

/// `folder`: that of the profile.
fn state(folder: &Path) -> PathBuf {
    folder.join("browser").join("Local State")
}

/// The key of the cookies in this folder. `None`: there is none, or it belongs to somebody else.
#[must_use]
pub fn cookie_key(folder: &Path) -> Option<Zeroizing<Vec<u8>>> {
    system::key(folder)
}

/// The cookies in this folder have come from somewhere else and open with this `key`.
pub fn bind_cookie_key(folder: &Path, key: &[u8]) -> std::io::Result<()> {
    if cookie_key(folder).is_some_and(|own| **own == *key) {
        return Ok(());
    }
    system::take(folder, key)
}

#[cfg(windows)]
mod windows {
    use base64::Engine as _;
    use base64::prelude::BASE64_STANDARD;
    use hp_platform::bound;
    use serde_json::{Value, json};

    use super::{Lock, Path, Zeroizing, rewrite, state};
    use crate::launch::files;

    /// What Chromium writes before a key that is bound with DPAPI.
    const MARK: &[u8] = b"DPAPI";
    const PLACE: &str = "os_crypt.encrypted_key";

    pub fn key(folder: &Path) -> Option<Zeroizing<Vec<u8>>> {
        let state: Value = serde_json::from_slice(&std::fs::read(state(folder)).ok()?).ok()?;
        let text = state["os_crypt"]["encrypted_key"].as_str()?;
        let bytes = BASE64_STANDARD.decode(text).ok()?;
        let key = bound::free(bytes.strip_prefix(MARK)?);
        let key =
            key.inspect_err(|error| tracing::warn!(%error, "the key of cookies does not open"));
        key.ok().filter(|key| key.len() == Lock::WINDOWS_KEY)
    }

    pub fn take(folder: &Path, key: &[u8]) -> std::io::Result<()> {
        let from = Lock::of(key)?;
        if from != Lock::Mac {
            return bind(folder, key);
        }
        let own = if let Some(own) = self::key(folder) {
            own
        } else {
            let own = Lock::new_key()?;
            bind(folder, &own)?;
            own
        };
        rewrite(folder, &from, &Lock::of(&own)?)
    }

    fn bind(folder: &Path, key: &[u8]) -> std::io::Result<()> {
        let bound = bound::bind(key).map_err(std::io::Error::other)?;
        let text = BASE64_STANDARD.encode([MARK, &bound].concat());
        files::patch_json(&state(folder), &[(PLACE, json!(text))])
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{Lock, Path, Zeroizing, rewrite, state};

    pub fn key(folder: &Path) -> Option<Zeroizing<Vec<u8>>> {
        // Firefox has no such file.
        let is_chromium = state(folder).exists();
        is_chromium.then(|| Zeroizing::new(Lock::MAC_KEY.to_vec()))
    }

    pub fn take(folder: &Path, key: &[u8]) -> std::io::Result<()> {
        match Lock::of(key)? {
            // It opens here as it is.
            Lock::Mac => Ok(()),
            from @ Lock::Windows(_) => rewrite(folder, &from, &Lock::Mac),
        }
    }
}

/// Opens every value with one key and closes it with the other. What does not open stays as it
/// is: the browser cannot read it either.
fn rewrite(folder: &Path, from: &Lock, to: &Lock) -> std::io::Result<()> {
    let data = folder.join("browser");
    for name in DATABASES {
        let path = data.join(name);
        if !path.is_file() {
            continue;
        }
        match rewrite_database(&path, from, to) {
            // The browser begins such a file anew.
            Err(error) if is_ruined(&error) => {
                tracing::warn!(%error, name, "a file of a browser is damaged");
            }
            done => done.map_err(std::io::Error::other)?,
        }
    }
    Ok(())
}

fn is_ruined(error: &rusqlite::Error) -> bool {
    let code = error.sqlite_error_code();
    matches!(
        code,
        Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt)
    )
}

/// Chromium names the columns differently in every version and does not always declare them as what
/// they hold, but it marks each value.
fn rewrite_database(path: &Path, from: &Lock, to: &Lock) -> rusqlite::Result<()> {
    let mut database = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let transaction = database.transaction()?;
    for (table, column) in columns(&transaction)? {
        let (table, column) = (quoted(&table), quoted(&column));
        let marked = format!(
            "SELECT rowid, {column} FROM {table} \
             WHERE typeof({column}) = 'blob' AND substr({column}, 1, 2) = x'7631'"
        );
        let mut select = transaction.prepare(&marked)?;
        let values = select.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let values: Vec<(i64, Vec<u8>)> = values.collect::<Result<_, _>>()?;
        let change = format!("UPDATE {table} SET {column} = ?2 WHERE rowid = ?1");
        let mut change = transaction.prepare(&change)?;
        for (row, value) in values {
            if let Some(value) = from.open(&value).and_then(|plain| to.close(&plain)) {
                change.execute(params![row, value])?;
            }
        }
    }
    transaction.commit()
}

/// All there are, with their tables.
fn columns(database: &Connection) -> rusqlite::Result<Vec<(String, String)>> {
    let mut select = database.prepare(
        "SELECT t.name, c.name FROM pragma_table_list AS t, pragma_table_info(t.name) AS c \
         WHERE t.schema = 'main' AND t.type = 'table' AND t.wr = 0 \
         AND t.name NOT LIKE 'sqlite_%'",
    )?;
    let found = select.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    found.collect()
}

fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOWS: [u8; Lock::WINDOWS_KEY] = [7; Lock::WINDOWS_KEY];

    fn profile() -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(folder.path().join("browser/Default/Network")).unwrap();
        folder
    }

    fn cookies(folder: &Path) -> PathBuf {
        folder.join("browser/Default/Network/Cookies")
    }

    fn write(path: &Path, values: &[&[u8]]) {
        let database = Connection::open(path).unwrap();
        database
            .execute_batch("CREATE TABLE cookies (name TEXT, encrypted_value BLOB)")
            .unwrap();
        for (ix, value) in values.iter().enumerate() {
            database
                .execute("INSERT INTO cookies VALUES (?1, ?2)", params![ix, value])
                .unwrap();
        }
    }

    fn read(path: &Path) -> Vec<Vec<u8>> {
        let database = Connection::open(path).unwrap();
        let mut select = database
            .prepare("SELECT encrypted_value FROM cookies ORDER BY rowid")
            .unwrap();
        let values = select.query_map([], |row| row.get(0)).unwrap();
        values.map(Result::unwrap).collect()
    }

    #[test]
    fn values_go_from_one_system_to_the_other_and_back() {
        let folder = profile();
        let windows = Lock::of(&WINDOWS).unwrap();
        let foreign = Lock::of(&[8; Lock::WINDOWS_KEY]).unwrap();
        let (own, strange) = (windows.close(b"one"), foreign.close(b"two"));
        let (own, strange) = (own.unwrap(), strange.unwrap());
        write(&cookies(folder.path()), &[&own, &strange, b"v10", b""]);
        rewrite(folder.path(), &windows, &Lock::Mac).unwrap();
        let there = read(&cookies(folder.path()));
        assert_eq!(Lock::Mac.open(&there[0]).unwrap().as_slice(), b"one");
        assert_eq!(there[1..], [strange, b"v10".to_vec(), Vec::new()]);
        rewrite(folder.path(), &Lock::Mac, &windows).unwrap();
        let back = read(&cookies(folder.path()));
        assert_eq!(windows.open(&back[0]).unwrap().as_slice(), b"one");
    }

    /// As Chromium has the codes of cards.
    #[test]
    fn a_value_in_a_column_for_text_goes_along() {
        let folder = profile();
        let file = folder.path().join("browser/Default/Web Data");
        let windows = Lock::of(&WINDOWS).unwrap();
        let database = Connection::open(&file).unwrap();
        database
            .execute_batch(
                "CREATE TABLE local_stored_cvc (guid VARCHAR PRIMARY KEY, value_encrypted VARCHAR);
                 INSERT INTO local_stored_cvc VALUES ('v10 as text', NULL)",
            )
            .unwrap();
        let value = windows.close(b"123").unwrap();
        let insert = "INSERT INTO local_stored_cvc VALUES ('one', ?1)";
        database.execute(insert, [value]).unwrap();
        rewrite(folder.path(), &windows, &Lock::Mac).unwrap();
        let read = "SELECT value_encrypted FROM local_stored_cvc WHERE guid = 'one'";
        let there: Vec<u8> = database.query_row(read, [], |row| row.get(0)).unwrap();
        assert_eq!(Lock::Mac.open(&there).unwrap().as_slice(), b"123");
        let others = "SELECT count(*) FROM local_stored_cvc WHERE guid = 'v10 as text'";
        let others: i64 = database.query_row(others, [], |row| row.get(0)).unwrap();
        assert_eq!(others, 1);
    }

    #[cfg(windows)]
    #[test]
    fn a_key_gets_used_to_another_place() {
        use serde_json::{Value, json};

        let folder = profile();
        assert!(cookie_key(folder.path()).is_none());
        // As it comes from the computer of somebody else.
        let strange = json!({
            "os_crypt": { "audit_enabled": true, "encrypted_key": "RFBBUEkBAAAA" },
            "browser": { "kept": 1 },
        });
        std::fs::write(state(folder.path()), strange.to_string()).unwrap();
        assert!(cookie_key(folder.path()).is_none());
        bind_cookie_key(folder.path(), &WINDOWS).unwrap();
        assert_eq!(&**cookie_key(folder.path()).unwrap(), WINDOWS);
        let read = std::fs::read(state(folder.path())).unwrap();
        let read: Value = serde_json::from_slice(&read).unwrap();
        assert_eq!(read["browser"]["kept"], 1);
        assert_eq!(read["os_crypt"]["audit_enabled"], true);
    }

    /// A profile that comes from the other system.
    #[test]
    fn the_cookies_of_the_other_system_open_here() {
        let folder = profile();
        std::fs::write(state(folder.path()), "{}").unwrap();
        let there: &[u8] = if cfg!(windows) {
            &Lock::MAC_KEY
        } else {
            &WINDOWS
        };
        let value = Lock::of(there).unwrap().close(b"signed in").unwrap();
        write(&cookies(folder.path()), &[&value]);
        bind_cookie_key(folder.path(), there).unwrap();
        let own = cookie_key(folder.path()).unwrap();
        let here = read(&cookies(folder.path())).remove(0);
        let plain = Lock::of(&own).unwrap().open(&here).unwrap();
        assert_eq!(plain.as_slice(), b"signed in");
        // The second time there is nothing left to do.
        bind_cookie_key(folder.path(), &own).unwrap();
        assert_eq!(read(&cookies(folder.path())), [here]);
    }

    #[test]
    fn a_damaged_file_does_not_hold_the_others() {
        let folder = profile();
        let windows = Lock::of(&WINDOWS).unwrap();
        std::fs::write(
            folder.path().join("browser/Default/Cookies"),
            "not a database",
        )
        .unwrap();
        write(&cookies(folder.path()), &[&windows.close(b"one").unwrap()]);
        rewrite(folder.path(), &windows, &Lock::Mac).unwrap();
        let there = read(&cookies(folder.path()));
        assert_eq!(Lock::Mac.open(&there[0]).unwrap().as_slice(), b"one");
    }

    #[test]
    fn a_key_of_nobody_is_refused() {
        assert!(bind_cookie_key(profile().path(), b"short").is_err());
    }
}
