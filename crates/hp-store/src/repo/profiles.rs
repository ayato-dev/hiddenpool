//! Profiles and their tags.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Display;

use hp_domain::command::profiles::{
    ProfileBulkUpdate, ProfileCreate, ProfilePatch, ProfileUpdate, TagUse,
};
use hp_domain::identity::Identity;
use hp_domain::profile::{
    LAUNCH_SCHEMA, MAX_TAGS, Note, ProfileCard, ProfileKind, ProfileName, Tag, numbered_names,
};
use hp_domain::{ProfileId, RouteId};
use rusqlite::{Connection, OptionalExtension as _, Row, ToSql};

use super::{changed, from_text, identities, to_text};
use crate::error::StoreError;
use crate::store::Store;

const TABLE: &str = "profile";

/// The columns [`card`] reads, in its order.
const SELECT: &str = "SELECT id, name, group_id, stage_id, pinned, note, engine, engine_version, \
     route_id, kind, launch_mode, skip_direct_prompt, launch, created_at, updated_at, \
     last_launch_at, last_stop_at, deleted_at, \
     (SELECT json_group_array(name) FROM (SELECT tag.name FROM profile_tag \
      JOIN tag ON tag.id = profile_tag.tag_id WHERE profile_tag.profile_id = profile.id \
      ORDER BY tag.name_key)), extensions \
     FROM profile";

fn bad_row(reason: impl Display) -> StoreError {
    StoreError::bad_row(TABLE, reason)
}

fn card(row: &Row<'_>) -> Result<ProfileCard, StoreError> {
    let optional_id = |index: usize| row.get::<_, Option<String>>(index);
    Ok(ProfileCard {
        id: row.get::<_, String>(0)?.parse().map_err(bad_row)?,
        name: ProfileName::new(&row.get::<_, String>(1)?).map_err(bad_row)?,
        group_id: optional_id(2)?
            .map(|id| id.parse().map_err(bad_row))
            .transpose()?,
        stage_id: optional_id(3)?
            .map(|id| id.parse().map_err(bad_row))
            .transpose()?,
        pinned: row.get(4)?,
        note: Note::new(&row.get::<_, String>(5)?).map_err(bad_row)?,
        engine: row.get::<_, String>(6)?.try_into().map_err(bad_row)?,
        engine_version: row.get(7)?,
        route_id: row.get::<_, String>(8)?.parse().map_err(bad_row)?,
        kind: from_text(TABLE, row.get(9)?)?,
        launch_mode: from_text(TABLE, row.get(10)?)?,
        skip_direct_prompt: row.get(11)?,
        launch: serde_json::from_str(&row.get::<_, String>(12)?)?,
        created_at: row.get(13)?,
        updated_at: row.get(14)?,
        last_launch_at: row.get(15)?,
        last_stop_at: row.get(16)?,
        deleted_at: row.get(17)?,
        tags: serde_json::from_str(&row.get::<_, String>(18)?)?,
        extensions: serde_json::from_str(&row.get::<_, String>(19)?)?,
    })
}

fn select(
    conn: &Connection,
    condition: &str,
    params: &[&dyn ToSql],
) -> Result<Vec<ProfileCard>, StoreError> {
    let mut statement = conn.prepare_cached(&format!("{SELECT} {condition}"))?;
    let rows = statement.query_and_then(params, card)?;
    rows.collect()
}

/// A list of ids as one JSON parameter: SQLite limits the number of parameters, not their size.
fn id_list(ids: &[ProfileId]) -> Result<String, StoreError> {
    Ok(serde_json::to_string(ids)?)
}

const IN_LIST: &str = "WHERE id IN (SELECT value FROM json_each(?1))";

/// The profiles outside the bin with these ids. A missing one fails the whole request.
pub(super) fn existing(
    conn: &Connection,
    ids: &[ProfileId],
) -> Result<Vec<ProfileCard>, StoreError> {
    let cards = select(conn, IN_LIST, &[&id_list(ids)?])?;
    let found: HashSet<ProfileId> = cards.iter().map(|card| card.id).collect();
    if let Some(missing) = ids.iter().find(|id| !found.contains(id)) {
        return Err(StoreError::ProfileNotFound(*missing));
    }
    if let Some(card) = cards.iter().find(|card| card.deleted_at.is_some()) {
        return Err(StoreError::ProfileInTrash(card.id));
    }
    Ok(cards)
}

/// Tags that differ only in case are one tag; the first spelling wins.
fn distinct(tags: impl IntoIterator<Item = Tag>) -> Vec<Tag> {
    let mut by_key = BTreeMap::new();
    for tag in tags {
        by_key.entry(tag.key()).or_insert(tag);
    }
    by_key.into_values().collect()
}

/// Makes `tags` the tags of the profile. Tags nobody has are left for [`drop_unused_tags`].
fn set_tags(conn: &Connection, id: ProfileId, tags: Vec<Tag>) -> Result<(), StoreError> {
    let tags = distinct(tags);
    if tags.len() > MAX_TAGS {
        return Err(StoreError::TooManyTags);
    }
    let id = id.to_string();
    conn.prepare_cached("DELETE FROM profile_tag WHERE profile_id = ?1")?
        .execute([&id])?;
    for tag in &tags {
        let key = tag.key();
        conn.prepare_cached(
            "INSERT INTO tag (name, name_key) VALUES (?1, ?2) ON CONFLICT(name_key) DO NOTHING",
        )?
        .execute((tag.as_str(), &key))?;
        conn.prepare_cached(
            "INSERT INTO profile_tag (profile_id, tag_id) \
             SELECT ?1, id FROM tag WHERE name_key = ?2",
        )?
        .execute((&id, &key))?;
    }
    Ok(())
}

fn drop_unused_tags(conn: &Connection) -> Result<(), StoreError> {
    conn.prepare_cached("DELETE FROM tag WHERE id NOT IN (SELECT tag_id FROM profile_tag)")?
        .execute([])?;
    Ok(())
}

/// The profiles that have chosen anything, the ones in the bin too.
pub(super) fn with_extensions(conn: &Connection) -> Result<Vec<ProfileCard>, StoreError> {
    select(conn, "WHERE extensions <> '{}'", &[])
}

/// Writes every column a person can change; the tags are written by [`set_tags`].
pub(super) fn write_card(
    conn: &Connection,
    card: &ProfileCard,
    now: i64,
) -> Result<(), StoreError> {
    conn.prepare_cached(
        "UPDATE profile SET name = ?2, name_key = ?3, group_id = ?4, stage_id = ?5, \
         pinned = ?6, note = ?7, kind = ?8, launch_mode = ?9, launch = ?10, launch_schema = ?11, \
         skip_direct_prompt = ?12, updated_at = ?13, route_id = ?14, extensions = ?15 \
         WHERE id = ?1",
    )?
    .execute((
        card.id.to_string(),
        card.name.as_str(),
        card.name.key(),
        card.group_id.map(|id| id.to_string()),
        card.stage_id.map(|id| id.to_string()),
        card.pinned,
        card.note.as_str(),
        to_text(TABLE, card.kind)?,
        to_text(TABLE, card.launch_mode)?,
        serde_json::to_string(&card.launch)?,
        LAUNCH_SCHEMA,
        card.skip_direct_prompt,
        now,
        card.route_id.to_string(),
        serde_json::to_string(&card.extensions)?,
    ))?;
    Ok(())
}

fn insert_card(conn: &Connection, card: &ProfileCard) -> Result<(), StoreError> {
    // Name, group and the rest are written by `write_card`; here is what never changes.
    conn.prepare_cached(
        "INSERT INTO profile (id, name, name_key, pinned, note, engine, engine_version, \
         route_id, kind, launch_mode, skip_direct_prompt, launch, launch_schema, dir_name, \
         created_at, updated_at) \
         VALUES (?1, ?2, ?2, 0, '', ?3, ?4, ?5, 'persistent', 'normal', 0, '{}', ?6, ?1, ?7, ?7)",
    )?
    .execute((
        card.id.to_string(),
        card.name.as_str(),
        card.engine.as_str(),
        &card.engine_version,
        card.route_id.to_string(),
        LAUNCH_SCHEMA,
        card.created_at,
    ))?;
    write_card(conn, card, card.updated_at)?;
    set_tags(conn, card.id, card.tags.clone())
}

fn apply(card: &mut ProfileCard, patch: ProfilePatch) -> Result<(), StoreError> {
    if patch.kind == Some(ProfileKind::Disposable) && card.kind == ProfileKind::Persistent {
        return Err(StoreError::KindIsFinal);
    }
    let ProfilePatch {
        name,
        group_id,
        stage_id,
        pinned,
        tags,
        note,
        kind,
        launch_mode,
        launch,
        skip_direct_prompt,
        route_id,
    } = patch;
    replace(&mut card.name, name);
    replace(&mut card.group_id, group_id);
    replace(&mut card.stage_id, stage_id);
    replace(&mut card.pinned, pinned);
    replace(&mut card.tags, tags);
    replace(&mut card.note, note);
    replace(&mut card.kind, kind);
    replace(&mut card.launch_mode, launch_mode);
    replace(&mut card.launch, launch);
    replace(&mut card.skip_direct_prompt, skip_direct_prompt);
    replace(&mut card.route_id, route_id);
    Ok(())
}

/// The routes one after another, again and again; without any the direct way.
fn in_turn(routes: &[RouteId]) -> impl Iterator<Item = RouteId> {
    let routes = if routes.is_empty() {
        &[RouteId::DIRECT]
    } else {
        routes
    };
    routes.iter().copied().cycle()
}

fn replace<T>(slot: &mut T, new: Option<T>) {
    if let Some(new) = new {
        *slot = new;
    }
}

/// Fails with the group or the stage that does not exist, before the database refuses the
/// foreign key without saying which.
fn check_links(conn: &Connection, card: &ProfileCard) -> Result<(), StoreError> {
    let exists = |table: &str, id: String| -> Result<bool, StoreError> {
        let sql = format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE id = ?1)");
        Ok(conn
            .prepare_cached(&sql)?
            .query_row([id], |row| row.get(0))?)
    };
    if let Some(id) = card.group_id
        && !exists("profile_group", id.to_string())?
    {
        return Err(StoreError::GroupNotFound(id));
    }
    if let Some(id) = card.stage_id
        && !exists("profile_stage", id.to_string())?
    {
        return Err(StoreError::StageNotFound(id));
    }
    if !exists("route", card.route_id.to_string())? {
        return Err(StoreError::RouteNotFound(card.route_id));
    }
    Ok(())
}

fn first_stage(conn: &Connection) -> Result<Option<hp_domain::StageId>, StoreError> {
    conn.prepare_cached("SELECT id FROM profile_stage ORDER BY position, created_at LIMIT 1")?
        .query_row([], |row| row.get::<_, String>(0))
        .optional()?
        .map(|id| id.parse().map_err(bad_row))
        .transpose()
}

fn names_in_use(conn: &Connection) -> Result<Vec<String>, StoreError> {
    let mut statement = conn.prepare_cached("SELECT name FROM profile WHERE deleted_at IS NULL")?;
    let names = statement.query_map([], |row| row.get(0))?;
    Ok(names.collect::<Result<_, _>>()?)
}

#[derive(Debug, Clone)]
pub struct ProfilesRepo {
    store: Store,
}

impl ProfilesRepo {
    pub(crate) fn new(store: Store) -> Self {
        Self { store }
    }

    pub async fn list(&self, in_trash: bool) -> Result<Vec<ProfileCard>, StoreError> {
        let condition = if in_trash {
            "WHERE deleted_at IS NOT NULL"
        } else {
            "WHERE deleted_at IS NULL"
        };
        self.store
            .read(move |conn| select(conn, condition, &[]))
            .await
    }

    pub async fn get(&self, id: ProfileId) -> Result<ProfileCard, StoreError> {
        self.store
            .read(move |conn| {
                select(conn, "WHERE id = ?1", &[&id.to_string()])?
                    .pop()
                    .ok_or(StoreError::ProfileNotFound(id))
            })
            .await
    }

    /// Creates all the profiles the request asks for, or none. `identity` is asked once for
    /// each of them.
    pub async fn create(
        &self,
        request: ProfileCreate,
        engine_version: String,
        identity: impl Fn() -> Identity + Send + 'static,
    ) -> Result<Vec<ProfileCard>, StoreError> {
        let now = self.store.now_ms();
        self.store
            .write_bulk(move |conn| {
                let stage_id = match request.stage_id {
                    Some(chosen) => chosen,
                    None => first_stage(conn)?,
                };
                let names = if request.count == 1 {
                    vec![request.name]
                } else {
                    let taken = names_in_use(conn)?;
                    let count = usize::try_from(request.count).unwrap_or(usize::MAX);
                    numbered_names(&request.name, taken.iter().map(String::as_str))
                        .take(count)
                        .collect()
                };
                let tags = distinct(request.tags);
                let routes = in_turn(&request.route_ids);
                let cards: Vec<ProfileCard> = names
                    .into_iter()
                    .zip(routes)
                    .map(|(name, route_id)| ProfileCard {
                        id: ProfileId::new(),
                        name,
                        group_id: request.group_id,
                        stage_id,
                        pinned: request.pinned,
                        tags: tags.clone(),
                        note: request.note.clone(),
                        engine: request.engine.clone(),
                        engine_version: engine_version.clone(),
                        route_id,
                        extensions: request.extensions.clone(),
                        kind: request.kind,
                        launch_mode: request.launch_mode,
                        skip_direct_prompt: false,
                        launch: request.launch.clone(),
                        created_at: now,
                        updated_at: now,
                        last_launch_at: None,
                        last_stop_at: None,
                        deleted_at: None,
                    })
                    .collect();
                for card in &cards {
                    check_links(conn, card)?;
                    insert_card(conn, card)?;
                    identities::write(conn, card.id, &identity(), now)?;
                }
                let changes = changed(cards.iter().map(|card| card.id));
                Ok((cards, changes))
            })
            .await
    }

    pub async fn update(&self, request: ProfileUpdate) -> Result<ProfileCard, StoreError> {
        let now = self.store.now_ms();
        self.store
            .write(move |conn| {
                let id = request.profile_id;
                let mut card = existing(conn, &[id])?
                    .pop()
                    .ok_or(StoreError::ProfileNotFound(id))?;
                let new_tags = request.patch.tags.is_some();
                apply(&mut card, request.patch)?;
                card.updated_at = now;
                check_links(conn, &card)?;
                write_card(conn, &card, now)?;
                if new_tags {
                    card.tags = distinct(card.tags);
                    set_tags(conn, id, card.tags.clone())?;
                    drop_unused_tags(conn)?;
                }
                Ok((card, changed([id])))
            })
            .await
    }

    /// Answers with the profiles as they were before.
    pub async fn bulk_update(
        &self,
        request: ProfileBulkUpdate,
    ) -> Result<Vec<ProfileCard>, StoreError> {
        let now = self.store.now_ms();
        self.store
            .write_bulk(move |conn| {
                let before = existing(conn, &request.profile_ids)?;
                let removed: HashSet<String> = request.remove_tags.iter().map(Tag::key).collect();
                let new_tags = !request.add_tags.is_empty() || !removed.is_empty();
                for card in &before {
                    let mut card = card.clone();
                    replace(&mut card.group_id, request.set_group_id);
                    replace(&mut card.stage_id, request.set_stage_id);
                    replace(&mut card.pinned, request.set_pinned);
                    check_links(conn, &card)?;
                    write_card(conn, &card, now)?;
                    if new_tags {
                        card.tags.extend(request.add_tags.iter().cloned());
                        card.tags.retain(|tag| !removed.contains(&tag.key()));
                        set_tags(conn, card.id, card.tags)?;
                    }
                }
                if new_tags {
                    drop_unused_tags(conn)?;
                }
                let changes = changed(before.iter().map(|card| card.id));
                Ok((before, changes))
            })
            .await
    }

    /// Gives the profiles the group, the stage, the pin and the tags of `before` back. What has
    /// been deleted since is left out.
    /// Gives the routes to the profiles in turn. Answers with the profiles as they were.
    pub async fn assign_routes(
        &self,
        profiles: Vec<ProfileId>,
        routes: Vec<RouteId>,
    ) -> Result<Vec<ProfileCard>, StoreError> {
        let now = self.store.now_ms();
        self.store
            .write_bulk(move |conn| {
                let before = existing(conn, &profiles)?;
                let chosen: HashMap<_, _> = profiles.iter().zip(in_turn(&routes)).collect();
                for card in &before {
                    let mut card = card.clone();
                    replace(&mut card.route_id, chosen.get(&card.id).copied());
                    check_links(conn, &card)?;
                    write_card(conn, &card, now)?;
                }
                Ok((before, changed(profiles)))
            })
            .await
    }

    pub async fn revert(&self, before: Vec<ProfileCard>) -> Result<(), StoreError> {
        let now = self.store.now_ms();
        self.store
            .write_bulk(move |conn| {
                let ids: Vec<ProfileId> = before.iter().map(|card| card.id).collect();
                let current = select(conn, IN_LIST, &[&id_list(&ids)?])?;
                let mut old: HashMap<ProfileId, ProfileCard> =
                    before.into_iter().map(|card| (card.id, card)).collect();
                for mut card in current {
                    let Some(old) = old.remove(&card.id) else {
                        continue;
                    };
                    card.group_id = old.group_id;
                    card.stage_id = old.stage_id;
                    card.pinned = old.pinned;
                    card.route_id = old.route_id;
                    card.extensions = old.extensions;
                    if check_links(conn, &card).is_ok() {
                        write_card(conn, &card, now)?;
                    }
                    set_tags(conn, card.id, old.tags)?;
                }
                drop_unused_tags(conn)?;
                Ok(((), changed(ids)))
            })
            .await
    }

    /// Copies everything a person has set. The new profile is not pinned, has no history and
    /// another `identity`.
    pub async fn duplicate(
        &self,
        source: ProfileId,
        identity: Identity,
        change: impl FnOnce(&mut ProfileCard) + Send + 'static,
    ) -> Result<ProfileCard, StoreError> {
        let now = self.store.now_ms();
        self.store
            .write(move |conn| {
                let mut card = existing(conn, &[source])?
                    .pop()
                    .ok_or(StoreError::ProfileNotFound(source))?;
                card.id = ProfileId::new();
                card.pinned = false;
                card.created_at = now;
                card.updated_at = now;
                card.last_launch_at = None;
                card.last_stop_at = None;
                change(&mut card);
                insert_card(conn, &card)?;
                identities::write(conn, card.id, &identity, now)?;
                let changes = changed([card.id]);
                Ok((card, changes))
            })
            .await
    }

    /// Writes down that the profile was opened, or closed, just now.
    pub async fn note_session(&self, id: ProfileId, opened: bool) -> Result<(), StoreError> {
        let now = self.store.now_ms();
        self.store
            .write(move |conn| {
                let column = if opened {
                    "last_launch_at"
                } else {
                    "last_stop_at"
                };
                conn.prepare_cached(&format!("UPDATE profile SET {column} = ?2 WHERE id = ?1"))?
                    .execute((id.to_string(), now))?;
                Ok(((), changed([id])))
            })
            .await
    }

    /// The place the person lets this profile go online from as it is, as JSON.
    pub async fn accepted_place(&self, id: ProfileId) -> Result<Option<String>, StoreError> {
        self.store
            .read(move |conn| {
                let sql = "SELECT accepted_place FROM profile WHERE id = ?1";
                let mut statement = conn.prepare_cached(sql)?;
                let place = statement.query_row([id.to_string()], |row| row.get(0));
                place.optional()?.ok_or(StoreError::ProfileNotFound(id))
            })
            .await
    }

    pub async fn accept_place(&self, id: ProfileId, place: String) -> Result<(), StoreError> {
        self.store
            .write(move |conn| {
                conn.prepare_cached("UPDATE profile SET accepted_place = ?2 WHERE id = ?1")?
                    .execute((id.to_string(), place))?;
                Ok(((), changed([id])))
            })
            .await
    }

    pub async fn trash(&self, ids: Vec<ProfileId>) -> Result<usize, StoreError> {
        let now = self.store.now_ms();
        self.set_deleted_at(ids, Some(now)).await
    }

    pub async fn restore(&self, ids: Vec<ProfileId>) -> Result<usize, StoreError> {
        self.set_deleted_at(ids, None).await
    }

    /// Profiles that are already where they should be are left alone.
    async fn set_deleted_at(
        &self,
        ids: Vec<ProfileId>,
        deleted_at: Option<i64>,
    ) -> Result<usize, StoreError> {
        self.store
            .write_bulk(move |conn| {
                let sql = format!(
                    "UPDATE profile SET deleted_at = ?2 {IN_LIST} \
                     AND (deleted_at IS NULL) = (?2 IS NOT NULL)"
                );
                let count = conn
                    .prepare_cached(&sql)?
                    .execute((id_list(&ids)?, deleted_at))?;
                Ok((count, changed(ids)))
            })
            .await
    }

    /// Profiles in the bin that were put there before `moment`.
    pub async fn in_trash_since(&self, moment: i64) -> Result<Vec<ProfileId>, StoreError> {
        self.store
            .read(move |conn| {
                let mut statement =
                    conn.prepare_cached("SELECT id FROM profile WHERE deleted_at <= ?1")?;
                let ids = statement.query_and_then([moment], |row| {
                    row.get::<_, String>(0)?.parse().map_err(bad_row)
                })?;
                ids.collect()
            })
            .await
    }

    /// Deletes rows for good. Only profiles in the bin; the others are left alone.
    pub async fn delete(&self, ids: Vec<ProfileId>) -> Result<usize, StoreError> {
        self.store
            .write_bulk(move |conn| {
                let sql = format!("DELETE FROM profile {IN_LIST} AND deleted_at IS NOT NULL");
                let count = conn.prepare_cached(&sql)?.execute([id_list(&ids)?])?;
                drop_unused_tags(conn)?;
                Ok((count, changed(ids)))
            })
            .await
    }

    /// Tags of the profiles outside the bin, in the order of the alphabet.
    pub async fn tags(&self) -> Result<Vec<TagUse>, StoreError> {
        self.store
            .read(|conn| {
                let mut statement = conn.prepare_cached(
                    "SELECT tag.name, COUNT(*) FROM tag \
                     JOIN profile_tag ON profile_tag.tag_id = tag.id \
                     JOIN profile ON profile.id = profile_tag.profile_id \
                     WHERE profile.deleted_at IS NULL GROUP BY tag.id ORDER BY tag.name_key",
                )?;
                let tags = statement.query_and_then([], |row| {
                    Ok(TagUse {
                        tag: Tag::new(&row.get::<_, String>(0)?).map_err(bad_row)?,
                        count: row.get(1)?,
                    })
                })?;
                tags.collect()
            })
            .await
    }

    /// Renames a tag in every profile or, without `to`, takes it away. Answers with the number
    /// of profiles that had it.
    pub async fn replace_tag(&self, from: Tag, to: Option<Tag>) -> Result<usize, StoreError> {
        self.store
            .write_bulk(move |conn| {
                let holders = select(
                    conn,
                    "WHERE id IN (SELECT profile_id FROM profile_tag \
                     JOIN tag ON tag.id = tag_id WHERE tag.name_key = ?1)",
                    &[&from.key()],
                )?;
                // Without holders nothing keeps the old spelling, so a change of case alone
                // is stored as well.
                for card in &holders {
                    set_tags(conn, card.id, Vec::new())?;
                }
                drop_unused_tags(conn)?;
                for card in &holders {
                    let kept = card.tags.iter().filter(|tag| tag.key() != from.key());
                    set_tags(conn, card.id, to.iter().chain(kept).cloned().collect())?;
                }
                drop_unused_tags(conn)?;
                let changes = changed(holders.iter().map(|card| card.id));
                Ok((holders.len(), changes))
            })
            .await
    }
}

// The JSON of `launch` must stay readable for a database written before a field was added.
#[cfg(test)]
mod tests {
    use hp_domain::profile::LaunchOptions;

    #[test]
    fn an_empty_launch_is_the_default() {
        let launch: LaunchOptions = serde_json::from_str("{}").unwrap();
        assert_eq!(launch, LaunchOptions::default());
    }
}
