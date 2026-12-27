//! The library of extensions and the sets of them.

use std::collections::HashSet;

use hp_domain::command::extensions::ExtensionSetUpdate;
use hp_domain::extension::{Chosen, Description, ExtensionCard, ExtensionSet, Family};
use hp_domain::profile::{GroupName, ProfileCard};
use hp_domain::{ExtensionId, ExtensionSetId, ProfileId};
use rusqlite::{Connection, OptionalExtension as _, Row};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::seals::Keyring;
use super::{check_name_is_free, profiles};
use crate::backup;
use crate::error::StoreError;
use crate::store::Store;

const TABLE: &str = "extension";
const SELECT: &str = "SELECT folder, waiting, card FROM extension";
const SELECT_SET: &str = "SELECT id, name, extensions FROM extension_set";

fn bad_row(reason: impl std::fmt::Display) -> StoreError {
    StoreError::bad_row(TABLE, reason)
}

/// A version whose files are there already.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    pub folder: Uuid,
    pub description: Description,
    pub size: u64,
    pub icon: Option<String>,
}

/// An extension and where its files are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub card: ExtensionCard,
    pub folder: Uuid,
    /// A newer version, until the person agrees with it.
    pub waiting: Option<Version>,
}

fn stored(row: &Row<'_>) -> Result<Stored, StoreError> {
    let waiting: Option<String> = row.get(1)?;
    Ok(Stored {
        folder: row.get::<_, String>(0)?.parse().map_err(bad_row)?,
        waiting: waiting
            .map(|version| serde_json::from_str(&version))
            .transpose()?,
        card: serde_json::from_str(&row.get::<_, String>(2)?)?,
    })
}

fn set(row: &Row<'_>) -> Result<ExtensionSet, StoreError> {
    Ok(ExtensionSet {
        id: row.get::<_, String>(0)?.parse().map_err(bad_row)?,
        name: GroupName::new(&row.get::<_, String>(1)?).map_err(bad_row)?,
        extensions: serde_json::from_str(&row.get::<_, String>(2)?)?,
    })
}

pub(super) fn sets(conn: &Connection) -> Result<Vec<ExtensionSet>, StoreError> {
    let mut statement = conn.prepare_cached(&format!("{SELECT_SET} ORDER BY created_at"))?;
    statement.query_and_then([], set)?.collect()
}

fn write_members(conn: &Connection, set: &ExtensionSet) -> Result<(), StoreError> {
    conn.prepare_cached("UPDATE extension_set SET extensions = ?2 WHERE id = ?1")?
        .execute((set.id.to_string(), serde_json::to_string(&set.extensions)?))?;
    Ok(())
}

/// Changes what every profile has chosen, where there is something to change.
fn forget(
    conn: &Connection,
    keys: &Keyring,
    now: i64,
    change: impl Fn(&mut Chosen),
) -> Result<(), StoreError> {
    for mut card in profiles::with_extensions(conn, keys)? {
        let before = card.extensions.clone();
        change(&mut card.extensions);
        if card.extensions != before {
            profiles::write_card(conn, keys, &card, now)?;
        }
    }
    Ok(())
}

pub(super) fn all(conn: &Connection) -> Result<Vec<Stored>, StoreError> {
    let mut statement = conn.prepare_cached(&format!("{SELECT} ORDER BY created_at, id"))?;
    statement.query_and_then([], stored)?.collect()
}

/// Of the versions the database names, those that wait for the person too. An older one is read as
/// well.
pub(crate) fn folders(conn: &Connection) -> Result<HashSet<Uuid>, StoreError> {
    let sql = "SELECT folder FROM extension UNION SELECT waiting ->> '$.folder' FROM extension \
               WHERE waiting IS NOT NULL";
    let mut statement = conn.prepare(sql)?;
    let folders = statement.query_and_then([], |row| {
        let folder: String = row.get(0)?;
        folder.parse().map_err(bad_row)
    })?;
    folders.collect()
}

/// The same extension in the library, whatever its id there is.
pub(super) fn find(
    conn: &Connection,
    card: &ExtensionCard,
) -> Result<Option<ExtensionId>, StoreError> {
    let same = "SELECT id FROM extension WHERE family = ?1 AND browser_id = ?2";
    let told = &card.description;
    let found: Option<String> = conn
        .prepare_cached(same)?
        .query_row((told.family.to_string(), &told.browser_id), |row| {
            row.get(0)
        })
        .optional()?;
    found.map(|id| id.parse().map_err(bad_row)).transpose()
}

pub(super) fn write(conn: &Connection, extension: &Stored) -> Result<(), StoreError> {
    let Stored {
        card,
        folder,
        waiting,
    } = extension;
    conn.prepare_cached(
        "INSERT INTO extension (id, family, browser_id, folder, waiting, card, \
         created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
         ON CONFLICT(id) DO UPDATE SET folder = excluded.folder, \
         waiting = excluded.waiting, card = excluded.card",
    )?
    .execute((
        card.id.to_string(),
        card.description.family.to_string(),
        &card.description.browser_id,
        folder.to_string(),
        waiting.as_ref().map(serde_json::to_string).transpose()?,
        serde_json::to_string(card)?,
        card.added_at,
    ))?;
    // It is wanted again, with whatever it finds.
    conn.prepare_cached("DELETE FROM deleted_extension WHERE browser_id = ?1")?
        .execute([&card.description.browser_id])?;
    Ok(())
}

fn write_set(conn: &Connection, set: &ExtensionSet, now: i64) -> Result<(), StoreError> {
    let (id, key) = (set.id.to_string(), set.name.key());
    check_name_is_free(conn, "extension_set", (set.name.as_str(), &key), &id)?;
    conn.prepare_cached(
        "INSERT INTO extension_set (id, name, name_key, created_at) \
         VALUES (?1, ?2, ?3, ?4) ON CONFLICT(id) DO UPDATE SET \
         name = excluded.name, name_key = excluded.name_key",
    )?
    .execute((&id, set.name.as_str(), &key, now))?;
    write_members(conn, set)
}

/// The set with this id; a new one when there is none, with a name nobody has yet.
pub(super) fn settle_set(
    conn: &Connection,
    set: &ExtensionSet,
    now: i64,
) -> Result<ExtensionSetId, StoreError> {
    let known = sets(conn)?;
    if known.iter().any(|other| other.id == set.id) {
        return Ok(set.id);
    }
    let is_taken = |key: &str| known.iter().any(|other| other.name.key() == key);
    let set = ExtensionSet {
        name: set.name.unless_taken(is_taken),
        ..set.clone()
    };
    write_set(conn, &set, now)?;
    Ok(set.id)
}

#[derive(Debug, Clone)]
pub struct ExtensionsRepo {
    store: Store,
}

impl ExtensionsRepo {
    pub(crate) fn new(store: Store) -> Self {
        Self { store }
    }

    /// The folders of all versions somebody may need: the library names them, or a copy of the
    /// database that can take its place.
    pub async fn folders(&self) -> Result<HashSet<Uuid>, StoreError> {
        let root = self.store.root();
        self.store
            .with_copies(move |conn| Ok(&folders(conn)? | &backup::extension_folders(&root)?))
            .await
    }

    /// In the order they were added.
    pub async fn list(&self) -> Result<Vec<Stored>, StoreError> {
        self.store.read(all).await
    }

    pub async fn get(&self, id: ExtensionId) -> Result<Stored, StoreError> {
        self.store
            .read(move |conn| {
                let mut statement = conn.prepare_cached(&format!("{SELECT} WHERE id = ?1"))?;
                let mut rows = statement.query_and_then([id.to_string()], stored)?;
                rows.next()
                    .unwrap_or(Err(StoreError::ExtensionNotFound(id)))
            })
            .await
    }

    /// Puts a version in place, of a new extension or of one that is there.
    pub async fn put(&self, extension: Stored) -> Result<(), StoreError> {
        self.store
            .write(move |conn| {
                write(conn, &extension)?;
                Ok(())
            })
            .await
    }

    /// Takes extensions out of the library, the sets and the profiles.
    pub async fn delete(&self, ids: Vec<ExtensionId>) -> Result<(), StoreError> {
        let (now, keys) = (self.store.now_ms(), self.store.keys().clone());
        self.store
            .write_bulk(move |conn| {
                for id in &ids {
                    let id = id.to_string();
                    conn.prepare_cached(
                        "INSERT OR IGNORE INTO deleted_extension \
                         SELECT browser_id FROM extension WHERE id = ?1 AND family = ?2",
                    )?
                    .execute((&id, Family::Chromium.to_string()))?;
                    conn.prepare_cached("DELETE FROM extension WHERE id = ?1")?
                        .execute([id])?;
                }
                let is_there = |id: &ExtensionId| !ids.contains(id);
                for mut set in sets(conn)? {
                    let count = set.extensions.len();
                    set.extensions.retain(is_there);
                    if set.extensions.len() != count {
                        write_members(conn, &set)?;
                    }
                }
                forget(conn, &keys, now, |chosen| {
                    chosen.added.retain(is_there);
                    chosen.removed.retain(is_there);
                })
            })
            .await
    }

    /// How Chromium calls the extensions that were deleted: nobody wants what they have kept.
    pub async fn deleted(&self) -> Result<Vec<String>, StoreError> {
        self.store
            .read(|conn| {
                let mut ids = conn.prepare_cached("SELECT browser_id FROM deleted_extension")?;
                let ids = ids.query_map([], |row| row.get(0))?;
                Ok(ids.collect::<Result<_, _>>()?)
            })
            .await
    }

    pub async fn sets(&self) -> Result<Vec<ExtensionSet>, StoreError> {
        self.store.read(sets).await
    }

    pub async fn create_set(&self, set: ExtensionSet) -> Result<(), StoreError> {
        let now = self.store.now_ms();
        self.store
            .write(move |conn| write_set(conn, &set, now))
            .await
    }

    pub async fn update_set(&self, change: ExtensionSetUpdate) -> Result<ExtensionSet, StoreError> {
        let now = self.store.now_ms();
        self.store
            .write(move |conn| {
                let ExtensionSetUpdate {
                    set_id: id,
                    name,
                    extension_ids,
                } = change;
                let set = sets(conn)?.into_iter().find(|set| set.id == id);
                let mut set = set.ok_or(StoreError::ExtensionSetNotFound(id))?;
                set.name = name.unwrap_or(set.name);
                set.extensions = extension_ids.unwrap_or(set.extensions);
                write_set(conn, &set, now)?;
                Ok(set)
            })
            .await
    }

    pub async fn delete_set(&self, id: ExtensionSetId) -> Result<(), StoreError> {
        let (now, keys) = (self.store.now_ms(), self.store.keys().clone());
        self.store
            .write_bulk(move |conn| {
                conn.prepare_cached("DELETE FROM extension_set WHERE id = ?1")?
                    .execute([id.to_string()])?;
                forget(conn, &keys, now, |chosen| {
                    chosen.sets.retain(|set| *set != id);
                })
            })
            .await
    }

    /// Changes what the profiles have chosen. Answers with the profiles as they were before.
    pub async fn choose(
        &self,
        ids: Vec<ProfileId>,
        change: impl Fn(&mut Chosen, &[ExtensionSet]) + Send + 'static,
    ) -> Result<Vec<ProfileCard>, StoreError> {
        let (now, keys) = (self.store.now_ms(), self.store.keys().clone());
        self.store
            .write_bulk(move |conn| {
                let sets = sets(conn)?;
                let before = profiles::existing(conn, &keys, &ids)?;
                for card in &before {
                    let mut card = card.clone();
                    change(&mut card.extensions, &sets);
                    profiles::write_card(conn, &keys, &card, now)?;
                }
                Ok(before)
            })
            .await
    }
}
