//! One repository for each part of the database.

pub mod agents;
pub mod extensions;
pub mod identities;
pub mod labels;
pub mod presets;
pub mod profiles;
pub mod routes;
pub mod seals;
pub mod settings;
pub mod subscriptions;
pub mod transfer;

use rusqlite::types::Value as Cell;
use rusqlite::{Connection, Params, Statement, params_from_iter};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::error::StoreError;

/// An enumeration as the text serde gives it: `persistent`, `normal`.
fn to_text<T: Serialize>(table: &'static str, value: T) -> Result<String, StoreError> {
    match serde_json::to_value(value)? {
        Value::String(text) => Ok(text),
        other => Err(StoreError::bad_row(table, format!("{other} is not a text"))),
    }
}

fn from_text<T: DeserializeOwned>(table: &'static str, text: String) -> Result<T, StoreError> {
    serde_json::from_value(Value::String(text)).map_err(|e| StoreError::bad_row(table, e))
}

/// Rows of one database go into another as they are.
fn bring(
    mut read: Statement<'_>,
    of: impl Params,
    mut insert: Statement<'_>,
) -> Result<(), StoreError> {
    let columns = read.column_count();
    let mut rows = read.query(of)?;
    while let Some(row) = rows.next()? {
        let cells = (0..columns).map(|column| row.get::<_, Cell>(column));
        insert.execute(params_from_iter(cells.collect::<Result<Vec<_>, _>>()?))?;
    }
    Ok(())
}

/// Fails when a row of the table besides `own` has the name. `name`: as it is shown, and its key.
fn check_name_is_free(
    conn: &Connection,
    table: &str,
    (name, key): (&str, &str),
    own: &str,
) -> Result<(), StoreError> {
    let sql = format!("SELECT 1 FROM {table} WHERE name_key = ?1 AND id <> ?2");
    if conn.prepare_cached(&sql)?.exists([key, own])? {
        return Err(StoreError::NameTaken(name.to_owned()));
    }
    Ok(())
}
