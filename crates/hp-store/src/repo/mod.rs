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

use hp_domain::ProfileId;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::error::StoreError;
use crate::writer::Change;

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

/// Tells that these profiles have changed.
fn changed(profiles: impl IntoIterator<Item = ProfileId>) -> Vec<Change> {
    vec![Change {
        table: "profile",
        ids: profiles.into_iter().map(|id| id.to_string()).collect(),
    }]
}
