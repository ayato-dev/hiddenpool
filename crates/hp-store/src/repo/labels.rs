//! Groups and stages: two lists of the same shape, each with a name, a colour and an order.

use hp_domain::command::profiles::{GroupUpdate, StageUpdate};
use hp_domain::profile::{Group, GroupName, LabelColor, MAX_STAGES, Stage, StageName};
use hp_domain::{GroupId, StageId};
use rusqlite::{Connection, OptionalExtension as _, Row};

use super::profiles;
use crate::error::StoreError;
use crate::store::Store;
use crate::writer::Change;

/// A list and the column of `profile` that points to it.
struct Kind {
    table: &'static str,
    link: &'static str,
}

const GROUPS: Kind = Kind {
    table: "profile_group",
    link: "group_id",
};
const STAGES: Kind = Kind {
    table: "profile_stage",
    link: "stage_id",
};

/// A row of either list before its values are checked.
struct Raw {
    id: String,
    name: String,
    color: String,
}

/// What to change in a row.
struct Edit<'a> {
    /// The name and its key.
    name: Option<(&'a str, String)>,
    color: Option<LabelColor>,
    order: Option<usize>,
}

impl Raw {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            name: row.get(1)?,
            color: row.get(2)?,
        })
    }

    /// A colour this version does not know is shown as gray.
    fn color(&self) -> LabelColor {
        LabelColor::parse(&self.color).unwrap_or_default()
    }

    fn group(self) -> Result<Group, StoreError> {
        Ok(Group {
            color: self.color(),
            id: self.id.parse().map_err(|e| GROUPS.bad_row(&e))?,
            name: GroupName::new(&self.name).map_err(|e| GROUPS.bad_row(&e))?,
        })
    }

    fn stage(self) -> Result<Stage, StoreError> {
        Ok(Stage {
            color: self.color(),
            id: self.id.parse().map_err(|e| STAGES.bad_row(&e))?,
            name: StageName::new(&self.name).map_err(|e| STAGES.bad_row(&e))?,
        })
    }
}

impl Kind {
    fn bad_row(&self, reason: &dyn std::fmt::Display) -> StoreError {
        StoreError::BadRow {
            table: self.table,
            reason: reason.to_string(),
        }
    }

    fn changed(&self, id: String) -> Vec<Change> {
        vec![Change {
            table: self.table,
            ids: vec![id],
        }]
    }

    fn list(&self, conn: &Connection) -> Result<Vec<Raw>, StoreError> {
        let sql = format!(
            "SELECT id, name, color FROM {} ORDER BY position, created_at",
            self.table
        );
        let mut statement = conn.prepare_cached(&sql)?;
        let rows = statement.query_map([], Raw::from_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    fn get(&self, conn: &Connection, id: &str) -> Result<Option<Raw>, StoreError> {
        let sql = format!("SELECT id, name, color FROM {} WHERE id = ?1", self.table);
        let mut statement = conn.prepare_cached(&sql)?;
        Ok(statement.query_row([id], Raw::from_row).optional()?)
    }

    /// `id` is the row that may keep the name it has.
    fn check_name_is_free(
        &self,
        conn: &Connection,
        (name, key): (&str, &str),
        id: &str,
    ) -> Result<(), StoreError> {
        let sql = format!(
            "SELECT EXISTS (SELECT 1 FROM {} WHERE name_key = ?1 AND id <> ?2)",
            self.table
        );
        let taken: bool = conn
            .prepare_cached(&sql)?
            .query_row([key, id], |row| row.get(0))?;
        if taken {
            return Err(StoreError::NameTaken(name.to_owned()));
        }
        Ok(())
    }

    /// Adds a row to the end of the list.
    fn insert(
        &self,
        conn: &Connection,
        id: &str,
        (name, key): (&str, &str),
        color: LabelColor,
        now: i64,
    ) -> Result<(), StoreError> {
        self.check_name_is_free(conn, (name, key), id)?;
        let sql = format!(
            "INSERT INTO {0} (id, name, name_key, color, position, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, (SELECT COALESCE(MAX(position) + 1, 0) FROM {0}), ?5, ?5)",
            self.table
        );
        conn.prepare_cached(&sql)?
            .execute((id, name, key, color.as_str(), now))?;
        Ok(())
    }

    /// Answers with `false` when there is no such row.
    fn update(
        &self,
        conn: &Connection,
        id: &str,
        edit: &Edit<'_>,
        now: i64,
    ) -> Result<bool, StoreError> {
        if let Some((name, key)) = &edit.name {
            self.check_name_is_free(conn, (name, key), id)?;
        }
        let sql = format!(
            "UPDATE {} SET name = COALESCE(?2, name), name_key = COALESCE(?3, name_key), \
             color = COALESCE(?4, color), updated_at = ?5 WHERE id = ?1",
            self.table
        );
        let updated = conn.prepare_cached(&sql)?.execute((
            id,
            edit.name.as_ref().map(|(name, _)| *name),
            edit.name.as_ref().map(|(_, key)| key),
            edit.color.map(LabelColor::as_str),
            now,
        ))?;
        if updated == 0 {
            return Ok(false);
        }
        if let Some(order) = edit.order {
            self.place(conn, id, order)?;
        }
        Ok(true)
    }

    /// Moves a row to the place `order` and numbers the list anew.
    fn place(&self, conn: &Connection, id: &str, order: usize) -> Result<(), StoreError> {
        let mut ids: Vec<String> = self.list(conn)?.into_iter().map(|raw| raw.id).collect();
        ids.retain(|other| other != id);
        ids.insert(order.min(ids.len()), id.to_owned());
        let sql = format!("UPDATE {} SET position = ?2 WHERE id = ?1", self.table);
        let mut statement = conn.prepare_cached(&sql)?;
        for (position, id) in (0_i64..).zip(&ids) {
            statement.execute((id, position))?;
        }
        Ok(())
    }

    /// Deletes a row and sends its profiles to `heir`. Answers with their number, or with
    /// `None` when there is no such row.
    fn delete(
        &self,
        conn: &Connection,
        id: &str,
        heir: Option<&str>,
    ) -> Result<Option<usize>, StoreError> {
        let move_sql = format!("UPDATE profile SET {0} = ?2 WHERE {0} = ?1", self.link);
        let moved = conn.prepare_cached(&move_sql)?.execute((id, heir))?;
        let delete_sql = format!("DELETE FROM {} WHERE id = ?1", self.table);
        let deleted = conn.prepare_cached(&delete_sql)?.execute([id])?;
        Ok((deleted > 0).then_some(moved))
    }
}

pub(super) fn groups(conn: &Connection) -> Result<Vec<Group>, StoreError> {
    GROUPS.list(conn)?.into_iter().map(Raw::group).collect()
}

pub(super) fn stages(conn: &Connection) -> Result<Vec<Stage>, StoreError> {
    STAGES.list(conn)?.into_iter().map(Raw::stage).collect()
}

/// The group with this id or with this name; the group itself when there is none.
pub(super) fn settle_group(
    conn: &Connection,
    group: &Group,
    now: i64,
) -> Result<GroupId, StoreError> {
    let same = |other: &Group| other.id == group.id || other.name.key() == group.name.key();
    if let Some(known) = groups(conn)?.iter().find(|other| same(other)) {
        return Ok(known.id);
    }
    let key = group.name.key();
    let name = (group.name.as_str(), key.as_str());
    GROUPS.insert(conn, &group.id.to_string(), name, group.color, now)?;
    Ok(group.id)
}

/// As [`settle_group`]. `None`: there may be no more stages than there are.
pub(super) fn settle_stage(
    conn: &Connection,
    stage: &Stage,
    now: i64,
) -> Result<Option<StageId>, StoreError> {
    let same = |other: &Stage| other.id == stage.id || other.name.key() == stage.name.key();
    let known = stages(conn)?;
    if let Some(known) = known.iter().find(|other| same(other)) {
        return Ok(Some(known.id));
    }
    if known.len() >= MAX_STAGES {
        return Ok(None);
    }
    let key = stage.name.key();
    let name = (stage.name.as_str(), key.as_str());
    STAGES.insert(conn, &stage.id.to_string(), name, stage.color, now)?;
    Ok(Some(stage.id))
}

#[derive(Debug, Clone)]
pub struct GroupsRepo {
    store: Store,
}

impl GroupsRepo {
    pub(crate) fn new(store: Store) -> Self {
        Self { store }
    }

    pub async fn list(&self) -> Result<Vec<Group>, StoreError> {
        self.store
            .read(|conn| GROUPS.list(conn)?.into_iter().map(Raw::group).collect())
            .await
    }

    pub async fn create(&self, name: GroupName, color: LabelColor) -> Result<Group, StoreError> {
        let now = self.store.now_ms();
        self.store
            .write(move |conn| {
                let id = GroupId::new();
                let id_text = id.to_string();
                GROUPS.insert(conn, &id_text, (name.as_str(), &name.key()), color, now)?;
                Ok((Group { id, name, color }, GROUPS.changed(id_text)))
            })
            .await
    }

    pub async fn update(&self, request: GroupUpdate) -> Result<Group, StoreError> {
        let now = self.store.now_ms();
        self.store
            .write(move |conn| {
                let id = request.group_id.to_string();
                let edit = Edit {
                    name: request
                        .name
                        .as_ref()
                        .map(|name| (name.as_str(), name.key())),
                    color: request.color,
                    order: request.order,
                };
                let known = GROUPS.update(conn, &id, &edit, now)?;
                let raw = known.then(|| GROUPS.get(conn, &id)).transpose()?.flatten();
                let group = raw
                    .ok_or(StoreError::GroupNotFound(request.group_id))?
                    .group()?;
                Ok((group, GROUPS.changed(id)))
            })
            .await
    }

    /// Its profiles stay without a group; answers with their number.
    pub async fn delete(&self, id: GroupId) -> Result<usize, StoreError> {
        self.store
            .write(move |conn| {
                let moved = GROUPS
                    .delete(conn, &id.to_string(), None)?
                    .ok_or(StoreError::GroupNotFound(id))?;
                Ok((moved, GROUPS.changed(id.to_string())))
            })
            .await
    }
}

#[derive(Debug, Clone)]
pub struct StagesRepo {
    store: Store,
}

impl StagesRepo {
    pub(crate) fn new(store: Store) -> Self {
        Self { store }
    }

    pub async fn list(&self) -> Result<Vec<Stage>, StoreError> {
        self.store
            .read(|conn| STAGES.list(conn)?.into_iter().map(Raw::stage).collect())
            .await
    }

    /// Fills the list of a new database. A list the person has emptied stays empty.
    pub async fn add_defaults(
        &self,
        stages: Vec<(StageName, LabelColor)>,
    ) -> Result<(), StoreError> {
        const DONE: &str = "stages.defaults_added";
        let now = self.store.now_ms();
        self.store
            .write_bulk(move |conn| {
                let first_time = conn.execute(
                    "INSERT INTO setting (key, value, updated_at) VALUES (?1, 'true', ?2) \
                     ON CONFLICT(key) DO NOTHING",
                    (DONE, now),
                )? > 0;
                if first_time {
                    for (name, color) in &stages {
                        let id = StageId::new().to_string();
                        STAGES.insert(conn, &id, (name.as_str(), &name.key()), *color, now)?;
                    }
                }
                Ok(((), Vec::new()))
            })
            .await
    }

    pub async fn create(&self, name: StageName, color: LabelColor) -> Result<Stage, StoreError> {
        let now = self.store.now_ms();
        self.store
            .write(move |conn| {
                if STAGES.list(conn)?.len() >= MAX_STAGES {
                    return Err(StoreError::TooManyStages);
                }
                let id = StageId::new();
                let id_text = id.to_string();
                STAGES.insert(conn, &id_text, (name.as_str(), &name.key()), color, now)?;
                Ok((Stage { id, name, color }, STAGES.changed(id_text)))
            })
            .await
    }

    pub async fn update(&self, request: StageUpdate) -> Result<Stage, StoreError> {
        let now = self.store.now_ms();
        self.store
            .write(move |conn| {
                let id = request.stage_id.to_string();
                let edit = Edit {
                    name: request
                        .name
                        .as_ref()
                        .map(|name| (name.as_str(), name.key())),
                    color: request.color,
                    order: request.order,
                };
                let known = STAGES.update(conn, &id, &edit, now)?;
                let raw = known.then(|| STAGES.get(conn, &id)).transpose()?.flatten();
                let stage = raw
                    .ok_or(StoreError::StageNotFound(request.stage_id))?
                    .stage()?;
                Ok((stage, STAGES.changed(id)))
            })
            .await
    }

    /// Its profiles go to `heir` or stay without a stage; answers with their number.
    pub async fn delete(&self, id: StageId, heir: Option<StageId>) -> Result<usize, StoreError> {
        let (now, keys) = (self.store.now_ms(), self.store.keys().clone());
        self.store
            .write(move |conn| {
                let heir = heir.filter(|heir| *heir != id);
                if let Some(heir) = heir
                    && STAGES.get(conn, &heir.to_string())?.is_none()
                {
                    return Err(StoreError::StageNotFound(heir));
                }
                // The table does not tell which stage a profile with a password has.
                let mut sealed = profiles::unlocked(conn, &keys)?;
                sealed.retain(|profile| profile.stage_id == Some(id));
                for profile in &mut sealed {
                    profile.stage_id = heir;
                    profiles::write_card(conn, &keys, profile, now)?;
                }
                let heir = heir.map(|heir| heir.to_string());
                let moved = STAGES
                    .delete(conn, &id.to_string(), heir.as_deref())?
                    .ok_or(StoreError::StageNotFound(id))?;
                Ok((moved + sealed.len(), STAGES.changed(id.to_string())))
            })
            .await
    }
}
