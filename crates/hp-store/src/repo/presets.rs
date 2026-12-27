//! Devices the person has put aside.

use hp_domain::PresetId;
use hp_domain::identity::Preset;
use hp_domain::profile::{EngineId, PresetName};
use rusqlite::{Connection, Row};

use super::check_name_is_free;
use crate::error::StoreError;
use crate::store::Store;

const TABLE: &str = "preset";
const SELECT: &str = "SELECT id, name, engine, parts FROM preset";

fn bad_row(reason: impl std::fmt::Display) -> StoreError {
    StoreError::bad_row(TABLE, reason)
}

fn preset(row: &Row<'_>) -> Result<Preset, StoreError> {
    Ok(Preset {
        id: row.get::<_, String>(0)?.parse().map_err(bad_row)?,
        name: PresetName::new(&row.get::<_, String>(1)?).map_err(bad_row)?,
        engine: EngineId::try_from(row.get::<_, String>(2)?).map_err(bad_row)?,
        parts: serde_json::from_str(&row.get::<_, String>(3)?)?,
    })
}

fn get(conn: &Connection, id: PresetId) -> Result<Preset, StoreError> {
    let mut statement = conn.prepare_cached(&format!("{SELECT} WHERE id = ?1"))?;
    let mut rows = statement.query_and_then([id.to_string()], preset)?;
    rows.next().unwrap_or(Err(StoreError::PresetGone))
}

#[derive(Debug, Clone)]
pub struct PresetsRepo {
    store: Store,
}

impl PresetsRepo {
    pub(crate) fn new(store: Store) -> Self {
        Self { store }
    }

    /// In the order they were added.
    pub async fn list(&self) -> Result<Vec<Preset>, StoreError> {
        self.store
            .read(|conn| {
                let mut statement =
                    conn.prepare_cached(&format!("{SELECT} ORDER BY created_at, rowid"))?;
                statement.query_and_then([], preset)?.collect()
            })
            .await
    }

    pub async fn get(&self, id: PresetId) -> Result<Preset, StoreError> {
        self.store.read(move |conn| get(conn, id)).await
    }

    pub async fn add(&self, preset: Preset) -> Result<Preset, StoreError> {
        let now = self.store.now_ms();
        self.store
            .write(move |conn| {
                let (id, key) = (preset.id.to_string(), preset.name.key());
                check_name_is_free(conn, TABLE, (preset.name.as_str(), &key), &id)?;
                conn.prepare_cached(
                    "INSERT INTO preset (id, name, name_key, engine, parts, created_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                )?
                .execute((
                    id,
                    preset.name.as_str(),
                    key,
                    preset.engine.as_str(),
                    serde_json::to_string(&preset.parts)?,
                    now,
                ))?;
                Ok(preset)
            })
            .await
    }

    pub async fn rename(&self, id: PresetId, name: PresetName) -> Result<Preset, StoreError> {
        self.store
            .write(move |conn| {
                let (own, key) = (id.to_string(), name.key());
                check_name_is_free(conn, TABLE, (name.as_str(), &key), &own)?;
                conn.prepare_cached("UPDATE preset SET name = ?2, name_key = ?3 WHERE id = ?1")?
                    .execute((own, name.as_str(), key))?;
                get(conn, id)
            })
            .await
    }

    /// The profiles that have its device keep it.
    pub async fn delete(&self, id: PresetId) -> Result<(), StoreError> {
        self.store
            .write(move |conn| {
                conn.prepare_cached("DELETE FROM preset WHERE id = ?1")?
                    .execute([id.to_string()])?;
                Ok(())
            })
            .await
    }
}
