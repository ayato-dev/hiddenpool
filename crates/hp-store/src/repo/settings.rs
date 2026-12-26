use std::collections::BTreeMap;

use hp_domain::settings::Settings;
use rusqlite::Connection;
use serde_json::Value;

use crate::error::StoreError;
use crate::store::Store;
use crate::writer::Change;

const TABLE: &str = "setting";

#[derive(Debug, Clone)]
pub struct SettingsRepo {
    store: Store,
}

fn read_entries(conn: &Connection) -> Result<BTreeMap<String, Value>, StoreError> {
    let mut stmt = conn.prepare_cached("SELECT key, value FROM setting")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut entries = BTreeMap::new();
    for row in rows {
        let (key, raw) = row?;
        entries.insert(key, serde_json::from_str(&raw)?);
    }
    Ok(entries)
}

pub(super) fn read(conn: &Connection) -> Result<Settings, StoreError> {
    Ok(Settings::from_entries(read_entries(conn)?)?)
}

impl SettingsRepo {
    pub(crate) fn new(store: Store) -> Self {
        Self { store }
    }

    pub async fn get(&self) -> Result<Settings, StoreError> {
        self.store.read(read).await
    }

    /// Stores only the differences from the defaults and drops keys that went back to them.
    pub async fn put(&self, settings: &Settings) -> Result<(), StoreError> {
        settings.validate()?;
        let wanted = settings.diff_from_default();
        // Keys written by a newer version are not ours to delete.
        let known = match serde_json::to_value(Settings::default())? {
            Value::Object(map) => map,
            _ => serde_json::Map::new(),
        };
        let now = self.store.now_ms();
        self.store
            .write(move |conn| {
                let existing = read_entries(conn)?;
                let mut changed = Vec::new();
                for key in existing.keys() {
                    if known.contains_key(key) && !wanted.contains_key(key) {
                        conn.prepare_cached("DELETE FROM setting WHERE key = ?1")?
                            .execute([key])?;
                        changed.push(key.clone());
                    }
                }
                for (key, value) in &wanted {
                    if existing.get(key) != Some(value) {
                        conn.prepare_cached(
                            "INSERT INTO setting (key, value, updated_at) VALUES (?1, ?2, ?3) \
                             ON CONFLICT(key) DO UPDATE SET \
                             value = excluded.value, updated_at = excluded.updated_at",
                        )?
                        .execute((
                            key,
                            serde_json::to_string(value)?,
                            now,
                        ))?;
                        changed.push(key.clone());
                    }
                }
                let changes = if changed.is_empty() {
                    Vec::new()
                } else {
                    vec![Change {
                        table: TABLE,
                        ids: changed,
                    }]
                };
                Ok(((), changes))
            })
            .await
    }
}
