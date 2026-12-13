//! Opening the database in the order of 08 §2.2: pragmas, file identity, integrity, schema.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hp_domain::Clock;
use rusqlite::{Connection, ErrorCode};

use crate::error::StoreError;
use crate::migrations::{LATEST_SCHEMA, migrations};

/// `HPDB` in ASCII.
pub const APPLICATION_ID: i64 = 0x4850_4442;
pub const DB_FILE_NAME: &str = "hiddenpool.db";
const BUSY_TIMEOUT: Duration = Duration::from_millis(5000);
const PRE_MIGRATE_KEEP: usize = 3;

#[must_use]
pub fn database_path(data_root: &Path) -> PathBuf {
    data_root.join(DB_FILE_NAME)
}

/// Opens (creating if needed) the writer connection and brings the schema to the latest version.
///
/// A foreign or newer file is refused before anything is written to it, so the user can still
/// open it with the right program.
pub fn open_database(data_root: &Path, clock: &dyn Clock) -> Result<Connection, StoreError> {
    fs::create_dir_all(data_root)?;
    let path = database_path(data_root);
    let existed = fs::metadata(&path).is_ok_and(|m| m.len() > 0);

    let mut conn = Connection::open(&path)?;
    as_corruption(apply_connection_pragmas(&conn))?;

    let application_id = as_corruption(pragma_i64(&conn, "application_id"))?;
    if application_id != 0 && application_id != APPLICATION_ID {
        return Err(StoreError::ForeignFile(path));
    }
    quick_check(&conn)?;
    let version = pragma_i64(&conn, "user_version")?;
    if version > LATEST_SCHEMA {
        return Err(StoreError::NewerSchema {
            found: version,
            known: LATEST_SCHEMA,
        });
    }
    if existed && version < LATEST_SCHEMA {
        backup_before_migration(&conn, data_root, clock, version)?;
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
    Ok(conn)
}

/// Pragmas that live in the connection, not in the file (08 §2.2).
fn apply_connection_pragmas(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.busy_timeout(BUSY_TIMEOUT)?;
    conn.pragma_update(None, "synchronous", "FULL")?;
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

fn quick_check(conn: &Connection) -> Result<(), StoreError> {
    let verdict: String =
        as_corruption(conn.pragma_query_value(None, "quick_check", |r| r.get(0)))?;
    if verdict == "ok" {
        Ok(())
    } else {
        Err(StoreError::Corrupted(verdict))
    }
}

fn backup_before_migration(
    conn: &Connection,
    data_root: &Path,
    clock: &dyn Clock,
    version: i64,
) -> Result<(), StoreError> {
    let now_ms = clock.now_ms();
    let dir = data_root.join("backups").join("pre-migrate");
    fs::create_dir_all(&dir)?;
    let stem = format!("hiddenpool-{}-s{version}", utc_stamp(now_ms));
    let temp = dir.join(format!("{stem}.db.tmp"));
    let target = dir.join(format!("{stem}.db"));
    if temp.exists() {
        fs::remove_file(&temp)?;
    }
    let temp_str = temp.to_str().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "backup path is not UTF-8")
    })?;
    conn.execute("VACUUM INTO ?1", [temp_str])?;
    fs::OpenOptions::new().write(true).open(&temp)?.sync_all()?;
    fs::rename(&temp, &target)?;
    let sidecar = serde_json::json!({
        "created_at": now_ms,
        "schema": version,
        "app_version": env!("CARGO_PKG_VERSION"),
    });
    fs::write(
        dir.join(format!("{stem}.json")),
        serde_json::to_vec(&sidecar)?,
    )?;
    prune_backups(&dir, PRE_MIGRATE_KEEP)
}

/// Names sort by their UTC stamp, so the oldest copies are the first ones.
fn prune_backups(dir: &Path, keep: usize) -> Result<(), StoreError> {
    let mut copies: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|p| p.extension().is_some_and(|e| e == "db"))
        .collect();
    copies.sort();
    let surplus = copies.len().saturating_sub(keep);
    for copy in copies.into_iter().take(surplus) {
        fs::remove_file(&copy)?;
        // The sidecar may be missing after a crash between the two writes.
        let _ = fs::remove_file(copy.with_extension("json"));
    }
    Ok(())
}

/// `YYYYMMDD-HHMMSS` in UTC (civil-from-days, H. Hinnant).
fn utc_stamp(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::utc_stamp;

    #[test]
    fn stamp_is_utc() {
        assert_eq!(utc_stamp(0), "19700101-000000");
        assert_eq!(utc_stamp(1_700_000_000_000), "20231114-221320");
        // leap day
        assert_eq!(utc_stamp(1_709_164_800_000), "20240229-000000");
    }
}
