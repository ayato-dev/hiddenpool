//! Copies of the database (08 §2.11): made once a day and before anything that changes all of
//! it, and put back when the person wants it or when the database is broken. The data of the
//! browsers are not in them, and what a password hides now lies open in none of them.

use std::fs;
use std::path::{Path, PathBuf};

use hp_domain::backup::{Copy, CopyKind};
use hp_domain::clock::format_utc_dashed;
use hp_domain::{Clock, ProfileId};
use rusqlite::{Connection, ErrorCode, OpenFlags};
use serde::{Deserialize, Serialize};

use crate::error::StoreError;
use crate::open::{APPLICATION_ID, database_path};
use crate::repo::{profiles, seals};

const FOLDER: &str = "backups";
/// Names the copy that takes the place of the database at the next start.
const WANTED: &str = "restore.json";
/// The ending of a copy that is not whole yet.
const HALF: &str = "db.tmp";
/// The ending of what has been written last and is not in the database yet.
const JOURNAL: &str = "db-wal";

fn folder(data_root: &Path, kind: CopyKind) -> PathBuf {
    data_root.join(FOLDER).join(kind.as_str())
}

/// How many of a kind stay.
fn kept(kind: CopyKind) -> usize {
    match kind {
        CopyKind::Daily => 7,
        CopyKind::PreMigrate | CopyKind::PreRestore => 3,
        CopyKind::PreUpdate => 2,
    }
}

/// What lies beside a copy, so that nobody has to open it to know what it is.
#[derive(Debug, Serialize, Deserialize)]
struct Label {
    created_at: i64,
    schema: i64,
    app_version: String,
    #[serde(default)]
    profiles: Option<u32>,
}

/// Writes a copy of the database behind `conn`. Whoever writes meanwhile is not held up.
pub(crate) fn make(
    conn: &Connection,
    data_root: &Path,
    kind: CopyKind,
    clock: &dyn Clock,
) -> Result<(), StoreError> {
    let created_at = clock.now_ms();
    let folder = folder(data_root, kind);
    fs::create_dir_all(&folder).map_err(StoreError::io_at(&folder))?;
    let schema: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let stem = format!("hiddenpool-{}-s{schema}", format_utc_dashed(created_at));
    let half = folder.join(format!("{stem}.{HALF}"));
    let whole = folder.join(format!("{stem}.db"));
    let written = write(conn, &half)
        .and_then(|()| fs::rename(&half, &whole).map_err(StoreError::io_at(&whole)));
    if written.is_err() {
        // The key of an open profile may be in it.
        let _ = fs::remove_file(&half);
    }
    written?;
    let count = "SELECT COUNT(*) FROM profile WHERE deleted_at IS NULL";
    let label = Label {
        created_at,
        schema,
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        // An old schema may not have the table yet.
        profiles: conn.query_row(count, [], |row| row.get(0)).ok(),
    };
    let beside = whole.with_extension("json");
    fs::write(&beside, serde_json::to_vec(&label)?).map_err(StoreError::io_at(&beside))?;
    drop_old(&folder, kept(kind))
}

/// Writes everything that is in the database into the new file at `path`.
fn write(conn: &Connection, path: &Path) -> Result<(), StoreError> {
    let name = path.to_str().ok_or_else(|| StoreError::Io {
        path: path.to_path_buf(),
        source: std::io::Error::new(std::io::ErrorKind::InvalidInput, "path is not UTF-8"),
    })?;
    conn.execute("VACUUM INTO ?1", [name])?;
    change(path, forget_keys)
}

/// Changes a copy that does not have its name yet, so it may as well stay half changed. After that
/// all of it is on the disk.
fn change(
    copy: &Path,
    work: impl FnOnce(&Connection) -> Result<(), StoreError>,
) -> Result<(), StoreError> {
    let conn = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    conn.execute_batch(
        "PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF; PRAGMA secure_delete = ON;",
    )?;
    work(&conn)?;
    conn.close().map_err(|(_, error)| error)?;
    flush(copy).map_err(StoreError::io_at(copy))
}

fn flush(path: &Path) -> std::io::Result<()> {
    fs::OpenOptions::new().write(true).open(path)?.sync_all()
}

/// An old schema does not have the table yet.
fn has_seals(conn: &Connection) -> bool {
    conn.prepare("SELECT 1 FROM profile_seal").is_ok()
}

/// Deletes the copies a crash has left half written. Call before the first one is made.
pub(crate) fn drop_halves(data_root: &Path) {
    let folders = CopyKind::ALL.map(|kind| folder(data_root, kind));
    let entries = folders
        .iter()
        .filter_map(|folder| fs::read_dir(folder).ok());
    for entry in entries.flatten().filter_map(Result::ok) {
        // SQLite may have had a file of its own beside it, with a longer name.
        let is_half = entry.file_name().to_string_lossy().contains(HALF);
        if is_half && let Err(error) = fs::remove_file(entry.path()) {
            tracing::warn!(%error, "half a copy of the database stays until the next start");
        }
    }
}

/// The key that a crash may leave for an open profile must not lie around for weeks: with it
/// and the account of Windows the profile opens without its password.
fn forget_keys(copy: &Connection) -> Result<(), StoreError> {
    if has_seals(copy) {
        copy.execute_batch(
            "UPDATE profile_seal SET left_version = NULL, left_nonce = NULL, left_key = NULL",
        )?;
    }
    Ok(())
}

/// Since the copy was made somebody may have opened a profile, and a crash may have left its newest
/// data in the open. They are not thrown away before somebody has looked whether they are there.
fn doubt_seals(copy: &Connection) -> Result<(), StoreError> {
    if has_seals(copy) {
        copy.execute_batch("UPDATE profile_seal SET is_open = 1")?;
    }
    Ok(())
}

/// Closes in every older copy what has a password in the database behind `conn`. For everything else
/// the copies are as good as before. On failure it is worth trying again.
pub(crate) fn hide(conn: &Connection, data_root: &Path) -> Result<(), StoreError> {
    let sealed = seals::ids(conn)?;
    if sealed.is_empty() {
        return Ok(());
    }
    let mut hidden = Ok(());
    for copy in CopyKind::ALL.map(|kind| folder(data_root, kind)) {
        for copy in files(&copy).unwrap_or_default() {
            let Err(error) = hide_in(&copy, conn, &sealed) else {
                continue;
            };
            tracing::warn!(%error, copy = %copy.display(), "a copy tells what a password hides");
            // A broken one does not change, nor does one from before there were passwords.
            if !is_hopeless(&error) {
                hidden = Err(error);
            }
        }
    }
    hidden
}

fn hide_in(copy: &Path, now: &Connection, sealed: &[ProfileId]) -> Result<(), StoreError> {
    let open = {
        let copy = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        profiles::without_password(&copy, sealed)?
    };
    if open.is_empty() {
        return Ok(());
    }
    let half = copy.with_extension(HALF);
    let written = fs::copy(copy, &half)
        .map_err(StoreError::io_at(copy))
        .and_then(|_| {
            change(&half, |copy| {
                let mut open = open.iter();
                open.try_for_each(|id| seals::close_in(copy, now, *id))
            })
        })
        .and_then(|()| fs::rename(&half, copy).map_err(StoreError::io_at(copy)));
    if written.is_err() {
        let _ = fs::remove_file(&half);
    }
    written
}

fn is_hopeless(error: &StoreError) -> bool {
    let StoreError::Sqlite(error) = error else {
        return false;
    };
    matches!(
        error.sqlite_error_code(),
        Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt | ErrorCode::Unknown)
    )
}

/// Names sort by their UTC stamp, so the oldest copies are the first ones.
fn drop_old(folder: &Path, keep: usize) -> Result<(), StoreError> {
    let mut copies = files(folder)?;
    copies.sort();
    let surplus = copies.len().saturating_sub(keep);
    for copy in copies.into_iter().take(surplus) {
        fs::remove_file(&copy).map_err(StoreError::io_at(&copy))?;
        // A copy has its label, unless a crash came between the two, and a broken database may have
        // its journal.
        for beside in ["json", JOURNAL] {
            let _ = fs::remove_file(copy.with_extension(beside));
        }
    }
    Ok(())
}

fn files(folder: &Path) -> Result<Vec<PathBuf>, StoreError> {
    let entries = fs::read_dir(folder).map_err(StoreError::io_at(folder))?;
    let paths = entries.filter_map(Result::ok).map(|entry| entry.path());
    Ok(paths
        .filter(|path| path.extension().is_some_and(|ending| ending == "db"))
        .collect())
}

/// Every copy there is, the latest first.
#[must_use]
pub fn copies(data_root: &Path) -> Vec<Copy> {
    let mut all = Vec::new();
    for kind in CopyKind::ALL {
        for path in files(&folder(data_root, kind)).unwrap_or_default() {
            let label = fs::read(path.with_extension("json")).ok();
            let label = label.and_then(|label| serde_json::from_slice::<Label>(&label).ok());
            let (Some(label), Some(name)) = (label, path.file_name()) else {
                continue;
            };
            all.push(Copy {
                name: format!("{}/{}", kind.as_str(), name.to_string_lossy()),
                kind,
                created_at: label.created_at,
                profiles: label.profiles,
                size: path.metadata().map_or(0, |file| file.len()),
            });
        }
    }
    all.sort_by_key(|copy| std::cmp::Reverse(copy.created_at));
    all
}

#[derive(Debug, Serialize, Deserialize)]
struct Wanted {
    name: String,
}

/// The copy with this name takes the place of the database at the next start.
pub fn want_back(data_root: &Path, name: &str) -> Result<(), StoreError> {
    let is_known = copies(data_root).iter().any(|copy| copy.name == name);
    if !is_known {
        return Err(StoreError::CopyGone);
    }
    let path = data_root.join(FOLDER).join(WANTED);
    let wanted = Wanted {
        name: name.to_owned(),
    };
    fs::write(&path, serde_json::to_vec(&wanted)?).map_err(StoreError::io_at(&path))
}

/// Before the database is opened: puts the wanted copy in its place. The database of now becomes
/// a copy itself. When that does not work, everything stays as it is.
pub(crate) fn bring_back(data_root: &Path, clock: &dyn Clock) {
    let path = data_root.join(FOLDER).join(WANTED);
    let Ok(wanted) = fs::read(&path) else {
        return;
    };
    // Once is enough, whatever comes of it: the program must start.
    if let Err(error) = fs::remove_file(&path) {
        tracing::error!(%error, "a copy of the database would come back again and again");
        return;
    }
    match replace(data_root, &wanted, clock) {
        Ok(()) => tracing::info!("a copy has taken the place of the database"),
        Err(error) => tracing::error!(%error, "the copy of the database does not come back"),
    }
}

fn replace(data_root: &Path, wanted: &[u8], clock: &dyn Clock) -> Result<(), StoreError> {
    let Wanted { name } = serde_json::from_slice(wanted)?;
    if !copies(data_root).iter().any(|copy| copy.name == name) {
        return Err(StoreError::CopyGone);
    }
    let copy = data_root.join(FOLDER).join(&name);
    let conn = Connection::open_with_flags(&copy, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let id: i64 = conn.pragma_query_value(None, "application_id", |row| row.get(0))?;
    let verdict: String = conn.pragma_query_value(None, "quick_check", |row| row.get(0))?;
    drop(conn);
    if id != APPLICATION_ID || verdict != "ok" {
        return Err(StoreError::Corrupted(verdict));
    }
    let database = database_path(data_root);
    let new = database.with_extension("db.new");
    let copied = fs::copy(&copy, &new).map_err(StoreError::io_at(&copy));
    copied.and_then(|_| change(&new, doubt_seals))?;
    if database.exists() {
        put_aside(data_root, &database, clock)?;
    }
    fs::rename(&new, &database).map_err(StoreError::io_at(&database))
}

/// The database of now, as a copy; when it is too broken for that, as it is.
fn put_aside(data_root: &Path, database: &Path, clock: &dyn Clock) -> Result<(), StoreError> {
    let copied = Connection::open(database)
        .map_err(StoreError::from)
        .and_then(|conn| make(&conn, data_root, CopyKind::PreRestore, clock));
    let journal = database.with_extension(JOURNAL);
    if let Err(error) = copied {
        tracing::warn!(%error, "the broken database is put aside as it is");
        let aside = folder(data_root, CopyKind::PreRestore);
        fs::create_dir_all(&aside).map_err(StoreError::io_at(&aside))?;
        let name = format!("hiddenpool-{}-broken.db", format_utc_dashed(clock.now_ms()));
        let broken = aside.join(name);
        let copied = fs::copy(database, &broken).and_then(|_| flush(&broken));
        copied.map_err(StoreError::io_at(&broken))?;
        if journal.exists() {
            let beside = broken.with_extension(JOURNAL);
            fs::rename(&journal, &beside).map_err(StoreError::io_at(&beside))?;
        }
        drop_old(&aside, kept(CopyKind::PreRestore))?;
    }
    for beside in [journal, database.with_extension("db-shm")] {
        if beside.exists() {
            fs::remove_file(&beside).map_err(StoreError::io_at(&beside))?;
        }
    }
    Ok(())
}
