//! Opening the database in the order of 08 §2.2: pragmas, file identity, integrity, schema.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hp_domain::Clock;
use hp_domain::backup::CopyKind;
use rusqlite::{Connection, ErrorCode, OpenFlags};

use crate::backup;
use crate::error::StoreError;
use crate::migrations::{LATEST_SCHEMA, migrations};

/// `HPDB` in ASCII.
pub const APPLICATION_ID: i64 = 0x4850_4442;
pub const DB_FILE_NAME: &str = "hiddenpool.db";
const BUSY_TIMEOUT: Duration = Duration::from_millis(5000);

#[must_use]
pub fn database_path(data_root: &Path) -> PathBuf {
    data_root.join(DB_FILE_NAME)
}

pub(crate) struct Opened {
    pub conn: Connection,
    /// The person has wanted a copy in the place of the database, and that has not worked.
    pub is_as_before: bool,
}

/// See [`open`].
pub fn open_database(data_root: &Path, clock: &dyn Clock) -> Result<Connection, StoreError> {
    open(data_root, clock).map(|opened| opened.conn)
}

/// Opens (creating if needed) the writer connection and brings the schema to the latest version.
///
/// A foreign or newer file is refused before anything is written to it, so the user can still
/// open it with the right program.
pub(crate) fn open(data_root: &Path, clock: &dyn Clock) -> Result<Opened, StoreError> {
    fs::create_dir_all(data_root).map_err(StoreError::io_at(data_root))?;
    backup::drop_halves(data_root);
    let brought_back = backup::bring_back(data_root, clock);
    if let Err(error) = &brought_back {
        tracing::error!(%error, "the copy of the database does not come back");
    }
    let path = database_path(data_root);
    let existed = fs::metadata(&path).is_ok_and(|m| m.len() > 0);

    let mut conn = Connection::open(&path)?;
    as_corruption(apply_connection_pragmas(&conn))?;

    let application_id = as_corruption(pragma_i64(&conn, "application_id"))?;
    if application_id != 0 && application_id != APPLICATION_ID {
        return Err(StoreError::ForeignFile(path));
    }
    let version = check(&conn)?;
    if existed && version < LATEST_SCHEMA {
        backup::make(&conn, data_root, CopyKind::PreMigrate, clock)?;
    }

    // Persistent settings go last: everything above leaves a refused file byte-for-byte intact.
    let mode: String = conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(StoreError::Corrupted(format!("journal_mode is {mode}")));
    }
    if application_id == 0 {
        conn.pragma_update(None, "application_id", APPLICATION_ID)?;
    }
    migrations().to_latest(&mut conn)?;
    Ok(Opened {
        conn,
        is_as_before: brought_back.is_err(),
    })
}

/// Pragmas that live in the connection, not in the file (08 §2.2).
fn apply_connection_pragmas(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.busy_timeout(BUSY_TIMEOUT)?;
    conn.pragma_update(None, "synchronous", "FULL")?;
    // A Mac leaves what is flushed in the memory of the disk otherwise.
    conn.pragma_update(None, "fullfsync", 1)?;
    conn.pragma_update(None, "foreign_keys", 1)?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    conn.pragma_update(None, "trusted_schema", 0)?;
    conn.pragma_update(None, "cache_size", -16_384)?;
    conn.pragma_update(None, "wal_autocheckpoint", 1000)?;
    conn.pragma_update(None, "journal_size_limit", 67_108_864)?;
    conn.pragma_update(None, "secure_delete", 1)?;
    Ok(())
}

fn pragma_i64(conn: &Connection, name: &str) -> Result<i64, rusqlite::Error> {
    conn.pragma_query_value(None, name, |r| r.get(0))
}

/// A file that is not a database at all fails on its first read.
fn as_corruption<T>(result: Result<T, rusqlite::Error>) -> Result<T, StoreError> {
    result.map_err(|e| match e.sqlite_error_code() {
        Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt) => {
            StoreError::Corrupted(e.to_string())
        }
        _ => StoreError::Sqlite(e),
    })
}

/// Whether the database is whole and this program knows its schema. Answers with that.
fn check(conn: &Connection) -> Result<i64, StoreError> {
    let verdict: String =
        as_corruption(conn.pragma_query_value(None, "quick_check", |r| r.get(0)))?;
    if verdict != "ok" {
        return Err(StoreError::Corrupted(verdict));
    }
    let found = pragma_i64(conn, "user_version")?;
    if found > LATEST_SCHEMA {
        let known = LATEST_SCHEMA;
        return Err(StoreError::NewerSchema { found, known });
    }
    Ok(found)
}

/// Whether the copy of the database could take its place.
pub(crate) fn check_copy(copy: &Path) -> Result<(), StoreError> {
    let conn = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    // An empty file would pass for a new database.
    if as_corruption(pragma_i64(&conn, "application_id"))? != APPLICATION_ID {
        return Err(StoreError::ForeignFile(copy.to_path_buf()));
    }
    check(&conn).map(|_| ())
}

#[cfg(test)]
mod tests {
    use hp_domain::clock::format_utc_dashed as utc_stamp;

    #[test]
    fn stamp_is_utc() {
        assert_eq!(utc_stamp(0), "19700101-000000");
        assert_eq!(utc_stamp(1_700_000_000_000), "20231114-221320");
        // leap day
        assert_eq!(utc_stamp(1_709_164_800_000), "20240229-000000");
    }
}
