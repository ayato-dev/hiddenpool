//! Copies of the database (08 §2.11): made once a day and before anything that changes all of
//! it, and put back when the person wants it or when the database is broken. The data of the
//! browsers and the journal of agents are not in them, and neither are profiles that were deleted
//! for good. What a password hides now lies open in none of them.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use hp_domain::backup::{Copy, CopyKind};
use hp_domain::clock::format_utc_dashed;
use hp_domain::{Clock, ProfileId};
use rusqlite::{Connection, ErrorCode, OpenFlags};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::StoreError;
use crate::migrations::migrations;
use crate::open::{APPLICATION_ID, database_path};
use crate::repo::{agents, extensions, identities, profiles, seals};

const FOLDER: &str = "backups";
/// Names the copy that takes the place of the database at the next start.
const WANTED: &str = "restore.json";
/// How the name of every copy begins. A person may have others beside them.
const OURS: &str = "hiddenpool-";
/// The ending of a copy that is not whole yet.
const HALF: &str = "db.tmp";
/// The ending of what has been written last and is not in the database yet.
const JOURNAL: &str = "db-wal";

/// Whether the program calls a copy of its database so, or what lies beside one.
#[must_use]
pub fn is_copy(name: &str) -> bool {
    name.starts_with(OURS)
}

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
    let stem = format!("{OURS}{}-s{schema}", format_utc_dashed(created_at));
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
    drop_old(&whole, kept(kind))
}

/// Writes everything that is in the database into the new file at `path`.
fn write(conn: &Connection, path: &Path) -> Result<(), StoreError> {
    let name = path.to_str().ok_or_else(|| StoreError::Io {
        path: path.to_path_buf(),
        source: std::io::Error::new(std::io::ErrorKind::InvalidInput, "path is not UTF-8"),
    })?;
    conn.execute("VACUUM INTO ?1", [name])?;
    change(path, |copy| {
        forget_keys(copy)?;
        forget_past(copy)
    })
}

/// Changes a copy that does not have its name yet, so it may as well stay half changed. After that
/// all of it is on the disk.
fn change(
    copy: &Path,
    work: impl FnOnce(&mut Connection) -> Result<(), StoreError>,
) -> Result<(), StoreError> {
    let mut conn = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    conn.execute_batch(
        "PRAGMA journal_mode = MEMORY; PRAGMA synchronous = OFF; PRAGMA secure_delete = ON; \
         PRAGMA foreign_keys = ON;",
    )?;
    work(&mut conn)?;
    conn.close().map_err(|(_, error)| error)?;
    flush(copy).map_err(StoreError::io_at(copy))
}

fn flush(path: &Path) -> std::io::Result<()> {
    fs::OpenOptions::new().write(true).open(path)?.sync_all()
}

/// An old schema does not have every table yet.
fn has(conn: &Connection, table: &str) -> bool {
    conn.prepare(&format!("SELECT 1 FROM {table}")).is_ok()
}

/// The name of a copy that is about to take the place of the database.
fn next_database(data_root: &Path) -> PathBuf {
    database_path(data_root).with_extension("db.new")
}

/// Deletes the copies a crash has left half written. Call before the first one is made.
pub(crate) fn drop_halves(data_root: &Path) {
    let _ = fs::remove_file(next_database(data_root));
    let folders = CopyKind::ALL.map(|kind| folder(data_root, kind));
    let entries = folders
        .iter()
        .filter_map(|folder| fs::read_dir(folder).ok());
    for entry in entries.flatten().filter_map(Result::ok) {
        // SQLite may have had a file of its own beside it, with a longer name.
        let name = entry.file_name();
        let is_half = |name: &str| is_copy(name) && name.contains(HALF);
        if name.to_str().is_some_and(is_half)
            && let Err(error) = fs::remove_file(entry.path())
        {
            tracing::warn!(%error, "half a copy of the database stays until the next start");
        }
    }
}

/// The key that a crash may leave for an open profile must not lie around for weeks: with it
/// and the account of Windows the profile opens without its password.
fn forget_keys(copy: &Connection) -> Result<(), StoreError> {
    if has(copy, "profile_seal") {
        copy.execute_batch(
            "UPDATE profile_seal SET left_version = NULL, left_nonce = NULL, left_key = NULL",
        )?;
    }
    Ok(())
}

/// What nobody needs in a copy: where agents have been, and what disposable profiles have passed
/// for in earlier versions of the program.
fn forget_past(copy: &Connection) -> Result<(), StoreError> {
    for (table, past) in PAST {
        if has(copy, table) {
            copy.execute(&format!("DELETE FROM {table} WHERE {past}"), [])?;
        }
    }
    Ok(())
}

const PAST: [(&str, &str); 3] = [
    (agents::JOURNAL, "TRUE"),
    (identities::HISTORY, identities::OF_DISPOSABLE),
    (profiles::DELETED, "TRUE"),
];

fn tells_of_past(copy: &Connection) -> Result<bool, StoreError> {
    for (table, past) in PAST {
        let sql = format!("SELECT 1 FROM {table} WHERE {past}");
        if has(copy, table) && copy.prepare(&sql)?.exists([])? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Takes out of every older copy what nobody is to find there any more: what a password hides in
/// the database behind `conn`, the profiles that were deleted for good, and the past. For
/// everything else the copies are as good as before. Answers with the deleted profiles that are in
/// none of them now. On failure it is worth trying again.
pub(crate) fn hide(conn: &Connection, data_root: &Path) -> Result<Vec<ProfileId>, StoreError> {
    let (sealed, gone) = (seals::ids(conn)?, profiles::deleted(conn)?);
    let mut hidden = Ok(());
    for copy in CopyKind::ALL.map(|kind| folder(data_root, kind)) {
        for copy in files(&copy).unwrap_or_default() {
            let Err(error) = hide_in(&copy, conn, &sealed, &gone) else {
                continue;
            };
            tracing::warn!(%error, copy = %copy.display(), "a copy tells what nobody is to know");
            // A broken one does not change, nor does one from before there were passwords.
            if !is_hopeless(&error) {
                hidden = Err(error);
            }
        }
    }
    hidden.map(|()| gone)
}

fn hide_in(
    copy: &Path,
    now: &Connection,
    sealed: &[ProfileId],
    gone: &[ProfileId],
) -> Result<(), StoreError> {
    let (open, gone, has_past) = {
        let copy = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        (
            profiles::without_password(&copy, sealed)?,
            profiles::here(&copy, gone)?,
            tells_of_past(&copy)?,
        )
    };
    if open.is_empty() && gone.is_empty() && !has_past {
        return Ok(());
    }
    let half = copy.with_extension(HALF);
    let written = fs::copy(copy, &half)
        .map_err(StoreError::io_at(copy))
        .and_then(|_| {
            change(&half, |copy| {
                for id in &open {
                    seals::close_in(copy, now, *id)?;
                }
                profiles::forget(copy, &gone)?;
                forget_past(copy)
            })
        })
        .and_then(|()| fs::rename(&half, copy).map_err(StoreError::io_at(copy)));
    if written.is_err() {
        let _ = fs::remove_file(&half);
    }
    written
}

/// The folders of the versions of extensions the copies name: whoever puts one of them back needs
/// the files.
pub(crate) fn extension_folders(data_root: &Path) -> Result<HashSet<Uuid>, StoreError> {
    let mut folders = HashSet::new();
    for copy in copies(data_root) {
        let copy = data_root.join(FOLDER).join(copy.name);
        let read = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(StoreError::from)
            .and_then(|copy| extensions::folders(&copy));
        match read {
            Ok(of_copy) => folders.extend(of_copy),
            // Neither a broken one nor one from before there were extensions needs any.
            Err(error) if is_hopeless(&error) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(folders)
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

/// Names sort by their UTC stamp, so the oldest copies are the first ones. Those with a later one
/// than the copy that has just been made are of a time when the clock was wrong, and go before
/// them.
fn drop_old(newest: &Path, keep: usize) -> Result<(), StoreError> {
    let mut copies = files(newest.parent().unwrap_or(newest))?;
    copies.retain(|copy| {
        copy.file_name()
            .and_then(OsStr::to_str)
            .is_some_and(is_copy)
    });
    copies.sort_by_cached_key(|copy| (copy.as_path() <= newest, copy.clone()));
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

/// Before the database is opened: puts the wanted copy in its place, if there is one. The database
/// of now becomes a copy itself. When that does not work, everything stays as it is.
pub(crate) fn bring_back(data_root: &Path, clock: &dyn Clock) -> Result<(), StoreError> {
    let path = data_root.join(FOLDER).join(WANTED);
    let Ok(wanted) = fs::read(&path) else {
        return Ok(());
    };
    // Once is enough, whatever comes of it: the program must start.
    fs::remove_file(&path).map_err(StoreError::io_at(&path))?;
    let new = next_database(data_root);
    let replaced = replace(data_root, &wanted, &new, clock);
    if replaced.is_err() {
        let _ = fs::remove_file(new);
    }
    replaced
}

/// `new`: where the copy gets ready.
fn replace(
    data_root: &Path,
    wanted: &[u8],
    new: &Path,
    clock: &dyn Clock,
) -> Result<(), StoreError> {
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
    let copied = fs::copy(&copy, new).map_err(StoreError::io_at(&copy));
    copied.and_then(|_| {
        change(new, |copy| {
            migrations().to_latest(copy)?;
            begin_anew(copy, clock.now_ms())?;
            if database.exists()
                && let Err(error) = keep(copy, &database)
            {
                tracing::warn!(%error, "nobody can tell what has changed since the copy was made");
            }
            Ok(())
        })
    })?;
    if database.exists() {
        put_aside(data_root, &database, clock)?;
    }
    fs::rename(new, &database).map_err(StoreError::io_at(&database))
}

/// The data of the browsers do not go back with the database, so nothing the copy tells of them may
/// cost what is there now.
fn begin_anew(copy: &Connection, now: i64) -> Result<(), StoreError> {
    // Since then somebody may have opened a profile, and a crash may have left its newest data in
    // the open. They are not thrown away before somebody has looked whether they are there.
    copy.execute("UPDATE profile_seal SET is_open = 1", [])?;
    // Whatever lies in the bin may have been taken out since then. It has its whole time again.
    copy.execute(
        "UPDATE profile SET deleted_at = ?1 WHERE deleted_at IS NOT NULL",
        [now],
    )?;
    Ok(())
}

/// What does not go back with the rest: a password that was taken away is not asked for again, what
/// was deleted for good stays so, and the journal of agents goes on.
fn keep(copy: &mut Connection, database: &Path) -> Result<(), StoreError> {
    let now = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let work = copy.transaction()?;
    for id in profiles::without_password(&now, &profiles::with_password(&work)?)? {
        seals::open_in(&work, &now, id)?;
    }
    let deleted = profiles::deleted(&now)?;
    profiles::forget(&work, &deleted)?;
    profiles::remember_deleted(&work, &deleted)?;
    agents::bring_journal(&work, &now)?;
    Ok(work.commit()?)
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
        let name = format!("{OURS}{}-broken.db", format_utc_dashed(clock.now_ms()));
        let broken = aside.join(name);
        let copied = fs::copy(database, &broken).and_then(|_| flush(&broken));
        copied.map_err(StoreError::io_at(&broken))?;
        if journal.exists() {
            let beside = broken.with_extension(JOURNAL);
            fs::rename(&journal, &beside).map_err(StoreError::io_at(&beside))?;
        }
        drop_old(&broken, kept(CopyKind::PreRestore))?;
    }
    for beside in [journal, database.with_extension("db-shm")] {
        if beside.exists() {
            fs::remove_file(&beside).map_err(StoreError::io_at(&beside))?;
        }
    }
    Ok(())
}
