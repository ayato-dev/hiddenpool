//! Profiles and their tags.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Display;

use hp_domain::command::profiles::{
    ProfileBulkUpdate, ProfileCreate, ProfilePart, ProfilePatch, ProfileRevert, ProfileUpdate,
    TagUse,
};
use hp_domain::identity::Identity;
use hp_domain::profile::{
    EngineId, LAUNCH_SCHEMA, MAX_TAGS, Note, ProfileCard, ProfileKind, ProfileName, Seal, Tag,
    VersionId,
};
use hp_domain::{ProfileId, RouteId};
use rusqlite::{Connection, OptionalExtension as _, Row, ToSql, params};

use super::seals::{self, Keyring};
use super::{from_text, identities, to_text};
use crate::error::StoreError;
use crate::store::Store;

const TABLE: &str = "profile";
/// Those that were deleted for good and may still be in an older copy of the database.
pub(crate) const DELETED: &str = "deleted_profile";

/// The columns [`card`] reads, in its order.
const SELECT: &str = "SELECT id, name, group_id, stage_id, pinned, note, engine, engine_version, \
     route_id, kind, launch_mode, skip_direct_prompt, launch, created_at, updated_at, \
     last_launch_at, last_stop_at, deleted_at, \
     (SELECT json_group_array(name) FROM (SELECT tag.name FROM profile_tag \
      JOIN tag ON tag.id = profile_tag.tag_id WHERE profile_tag.profile_id = profile.id \
      ORDER BY tag.name_key)), extensions, sealed, \
     (SELECT archive_bytes FROM profile_seal WHERE profile_id = profile.id), \
     (SELECT sealed_at FROM profile_seal WHERE profile_id = profile.id), picture, \
     (SELECT payload ->> '$.device.kind' FROM identity WHERE profile_id = profile.id), \
     ignores_new_address FROM profile";

/// A version of a browser. `None`: what stands there is no version.
pub type Pin = (EngineId, Option<VersionId>);

fn bad_row(reason: impl Display) -> StoreError {
    StoreError::bad_row(TABLE, reason)
}

/// Of a row that begins with it.
fn id_of(row: &Row<'_>) -> Result<ProfileId, StoreError> {
    row.get::<_, String>(0)?.parse().map_err(bad_row)
}

/// The part of a sealed profile that lies in the open.
fn open_part(row: &Row<'_>) -> Result<ProfileCard, StoreError> {
    let group_id: Option<String> = row.get(2)?;
    let seal = Seal {
        is_locked: true,
        size: row.get(21)?,
        sealed_at: row.get(22)?,
    };
    let id = id_of(row)?;
    let name = ProfileName::new(&row.get::<_, String>(1)?).map_err(bad_row)?;
    Ok(ProfileCard {
        group_id: group_id.map(|id| id.parse().map_err(bad_row)).transpose()?,
        created_at: row.get(13)?,
        updated_at: row.get(14)?,
        deleted_at: row.get(17)?,
        seal: Some(seal),
        ..ProfileCard::blank(id, name)
    })
}

fn card(row: &Row<'_>) -> Result<ProfileCard, StoreError> {
    if row.get(20)? {
        return open_part(row);
    }
    let optional_id = |index: usize| row.get::<_, Option<String>>(index);
    Ok(ProfileCard {
        id: id_of(row)?,
        name: ProfileName::new(&row.get::<_, String>(1)?).map_err(bad_row)?,
        group_id: optional_id(2)?
            .map(|id| id.parse().map_err(bad_row))
            .transpose()?,
        stage_id: optional_id(3)?
            .map(|id| id.parse().map_err(bad_row))
            .transpose()?,
        pinned: row.get(4)?,
        note: Note::new(&row.get::<_, String>(5)?).map_err(bad_row)?,
        picture: row
            .get::<_, Option<String>>(23)?
            .map(|picture| serde_json::from_str(&picture))
            .transpose()?,
        engine: row.get::<_, String>(6)?.try_into().map_err(bad_row)?,
        engine_version: row.get::<_, String>(7)?.try_into().ok(),
        // Missing: this computer.
        device: row
            .get::<_, Option<String>>(24)?
            .map(|kind| from_text(TABLE, kind))
            .transpose()?
            .unwrap_or_default(),
        route_id: row.get::<_, String>(8)?.parse().map_err(bad_row)?,
        kind: from_text(TABLE, row.get(9)?)?,
        launch_mode: from_text(TABLE, row.get(10)?)?,
        skip_direct_prompt: row.get(11)?,
        // Missing: nobody has chosen.
        ignores_new_address: row.get::<_, Option<bool>>(25)?.unwrap_or_default(),
        launch: serde_json::from_str(&row.get::<_, String>(12)?)?,
        created_at: row.get(13)?,
        updated_at: row.get(14)?,
        last_launch_at: row.get(15)?,
        last_stop_at: row.get(16)?,
        deleted_at: row.get(17)?,
        tags: serde_json::from_str(&row.get::<_, String>(18)?)?,
        extensions: serde_json::from_str(&row.get::<_, String>(19)?)?,
        seal: None,
    })
}

fn select(
    conn: &Connection,
    keys: &Keyring,
    condition: &str,
    params: &[&dyn ToSql],
) -> Result<Vec<ProfileCard>, StoreError> {
    let mut statement = conn.prepare_cached(&format!("{SELECT} {condition}"))?;
    let rows = statement.query_and_then(params, card)?;
    let cards = rows.map(|card| reveal(conn, keys, card?));
    cards.collect()
}

/// The whole card of a sealed profile, if its password has been given.
fn reveal(conn: &Connection, keys: &Keyring, open: ProfileCard) -> Result<ProfileCard, StoreError> {
    let Some(key) = keys.get(open.id).filter(|_| open.seal.is_some()) else {
        return Ok(open);
    };
    let Some(hidden) = seals::hidden_by(conn, &key, open.id)? else {
        return Ok(open);
    };
    let device = hidden.identity.kind();
    let hidden = ProfileCard {
        device,
        ..hidden.card
    };
    merged(conn, open, hidden)
}

/// `open`: what the row of a sealed profile tells of it. The rest is `hidden`.
pub(super) fn merged(
    conn: &Connection,
    open: ProfileCard,
    hidden: ProfileCard,
) -> Result<ProfileCard, StoreError> {
    let mut card = ProfileCard {
        name: open.name,
        group_id: open.group_id,
        created_at: open.created_at,
        updated_at: open.updated_at,
        deleted_at: open.deleted_at,
        seal: open.seal.map(|seal| Seal {
            is_locked: false,
            ..seal
        }),
        ..hidden
    };
    // Its stage may have been deleted while nobody could know of it.
    if let Some(id) = card.stage_id
        && !exists(conn, "profile_stage", id.to_string())?
    {
        card.stage_id = None;
    }
    Ok(card)
}

pub(super) fn exists(conn: &Connection, table: &str, id: String) -> Result<bool, StoreError> {
    let sql = format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE id = ?1)");
    Ok(conn
        .prepare_cached(&sql)?
        .query_row([id], |row| row.get(0))?)
}

/// Whether the link leads somewhere. No link at all is a good one too.
fn is_good(
    conn: &Connection,
    table: &str,
    link: Option<impl ToString>,
) -> Result<bool, StoreError> {
    link.map_or(Ok(true), |id| exists(conn, table, id.to_string()))
}

/// The profile with this id, wherever it is.
pub(super) fn get(
    conn: &Connection,
    keys: &Keyring,
    id: ProfileId,
) -> Result<ProfileCard, StoreError> {
    select(conn, keys, "WHERE id = ?1", &[&id.to_string()])?
        .pop()
        .ok_or(StoreError::ProfileNotFound(id))
}

/// The profiles with a password that is known. What tables tell of the others is not true of
/// them.
pub(super) fn unlocked(conn: &Connection, keys: &Keyring) -> Result<Vec<ProfileCard>, StoreError> {
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let mut cards = select(conn, keys, "WHERE sealed = 1", &[])?;
    cards.retain(|card| !card.is_locked());
    Ok(cards)
}

/// A list of ids as one JSON parameter: SQLite limits the number of parameters, not their size.
fn id_list(ids: &[ProfileId]) -> Result<String, StoreError> {
    Ok(serde_json::to_string(ids)?)
}

const IN_LIST: &str = "WHERE id IN (SELECT value FROM json_each(?1))";

/// Those of the profiles that are here, wherever they are.
pub(super) fn known(
    conn: &Connection,
    keys: &Keyring,
    ids: &[ProfileId],
) -> Result<Vec<ProfileCard>, StoreError> {
    select(conn, keys, IN_LIST, &[&id_list(ids)?])
}

/// The profiles outside the bin with these ids. A missing one fails the whole request.
pub(super) fn existing(
    conn: &Connection,
    keys: &Keyring,
    ids: &[ProfileId],
) -> Result<Vec<ProfileCard>, StoreError> {
    let cards = known(conn, keys, ids)?;
    let found: HashSet<ProfileId> = cards.iter().map(|card| card.id).collect();
    if let Some(missing) = ids.iter().find(|id| !found.contains(id)) {
        return Err(StoreError::ProfileNotFound(*missing));
    }
    if let Some(card) = cards.iter().find(|card| card.deleted_at.is_some()) {
        return Err(StoreError::ProfileInTrash(card.id));
    }
    Ok(cards)
}

/// Tags that differ only in case are one tag; the first spelling wins. `whose`: the profile they
/// are for, unless it is a new one.
pub(super) fn distinct(
    whose: Option<ProfileId>,
    tags: impl IntoIterator<Item = Tag>,
) -> Result<Vec<Tag>, StoreError> {
    let mut by_key = BTreeMap::new();
    for tag in tags {
        by_key.entry(tag.key()).or_insert(tag);
    }
    if by_key.len() > MAX_TAGS {
        return Err(StoreError::TooManyTags(whose));
    }
    Ok(by_key.into_values().collect())
}

/// Writes the tags of the card, which are [`distinct`]. Tags nobody has are left for
/// [`drop_unused_tags`]. Those of a sealed profile lie with the rest of its card.
fn write_tags(conn: &Connection, card: &ProfileCard) -> Result<(), StoreError> {
    if card.seal.is_some() {
        return Ok(());
    }
    let id = card.id.to_string();
    conn.prepare_cached("DELETE FROM profile_tag WHERE profile_id = ?1")?
        .execute([&id])?;
    for tag in &card.tags {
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
pub(super) fn with_extensions(
    conn: &Connection,
    keys: &Keyring,
) -> Result<Vec<ProfileCard>, StoreError> {
    let mut cards = select(conn, keys, "WHERE extensions <> '{}' AND sealed = 0", &[])?;
    cards.extend(unlocked(conn, keys)?);
    Ok(cards)
}

/// Writes what a person can change; the tags of an open card are written by [`write_tags`].
pub(super) fn write_card(
    conn: &Connection,
    keys: &Keyring,
    card: &ProfileCard,
    now: i64,
) -> Result<(), StoreError> {
    if card.seal.is_some() {
        return write_sealed(conn, keys, card, now);
    }
    conn.prepare_cached(
        "UPDATE profile SET name = ?2, name_key = ?3, group_id = ?4, stage_id = ?5, \
         pinned = ?6, note = ?7, kind = ?8, launch_mode = ?9, launch = ?10, launch_schema = ?11, \
         skip_direct_prompt = ?12, updated_at = ?13, route_id = ?14, extensions = ?15, \
         picture = ?16, ignores_new_address = ?17 \
         WHERE id = ?1",
    )?
    .execute(params![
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
        card.picture
            .map(|picture| serde_json::to_string(&picture))
            .transpose()?,
        card.ignores_new_address,
    ])?;
    Ok(())
}

/// The row of a sealed profile: nothing but what lies in the open.
pub(super) fn insert_open_part(conn: &Connection, card: &ProfileCard) -> Result<(), StoreError> {
    conn.prepare_cached(
        "INSERT INTO profile (id, name, name_key, group_id, sealed, note, dir_name, \
         created_at, updated_at) VALUES (?1, ?2, ?3, ?4, 1, NULL, ?1, ?5, ?5)",
    )?
    .execute((
        card.id.to_string(),
        card.name.as_str(),
        card.name.key(),
        card.group_id.map(|id| id.to_string()),
        card.created_at,
    ))?;
    Ok(())
}

fn write_sealed(
    conn: &Connection,
    keys: &Keyring,
    card: &ProfileCard,
    now: i64,
) -> Result<(), StoreError> {
    if !card.is_locked() {
        let mut hidden = seals::hidden(conn, keys, card.id)?.ok_or(StoreError::Locked(card.id))?;
        hidden.card = card.clone();
        seals::hide(conn, keys, card.id, &hidden)?;
    } else if *card != card.concealed() {
        // Somebody wants to change what they cannot even see.
        return Err(StoreError::Locked(card.id));
    }
    conn.prepare_cached(
        "UPDATE profile SET name = ?2, name_key = ?3, group_id = ?4, updated_at = ?5 \
         WHERE id = ?1",
    )?
    .execute((
        card.id.to_string(),
        card.name.as_str(),
        card.name.key(),
        card.group_id.map(|id| id.to_string()),
        now,
    ))?;
    Ok(())
}

/// Those of the profiles that are here and have no password here.
pub(crate) fn without_password(
    conn: &Connection,
    ids: &[ProfileId],
) -> Result<Vec<ProfileId>, StoreError> {
    of_these(conn, ids, "AND sealed = 0")
}

/// Those of the profiles that are here.
pub(crate) fn here(conn: &Connection, ids: &[ProfileId]) -> Result<Vec<ProfileId>, StoreError> {
    of_these(conn, ids, "")
}

fn of_these(
    conn: &Connection,
    ids: &[ProfileId],
    condition: &str,
) -> Result<Vec<ProfileId>, StoreError> {
    let sql = format!("SELECT id FROM profile {IN_LIST} {condition}");
    let mut statement = conn.prepare(&sql)?;
    let ids = statement.query_and_then([id_list(ids)?], id_of)?;
    ids.collect()
}

pub(crate) fn with_password(conn: &Connection) -> Result<Vec<ProfileId>, StoreError> {
    let mut statement = conn.prepare("SELECT id FROM profile WHERE sealed = 1")?;
    let ids = statement.query_and_then([], id_of)?;
    ids.collect()
}

/// Deletes rows for good, those of profiles outside the bin too. Everything about them goes along.
pub(crate) fn forget(conn: &Connection, ids: &[ProfileId]) -> Result<(), StoreError> {
    conn.execute(&format!("DELETE FROM profile {IN_LIST}"), [id_list(ids)?])?;
    drop_unused_tags(conn)
}

/// See [`DELETED`].
pub(crate) fn deleted(conn: &Connection) -> Result<Vec<ProfileId>, StoreError> {
    let mut statement = conn.prepare(&format!("SELECT id FROM {DELETED}"))?;
    let ids = statement.query_and_then([], id_of)?;
    ids.collect()
}

pub(crate) fn remember_deleted(conn: &Connection, ids: &[ProfileId]) -> Result<(), StoreError> {
    let sql = format!("INSERT OR IGNORE INTO {DELETED} SELECT value FROM json_each(?1)");
    conn.execute(&sql, [id_list(ids)?])?;
    Ok(())
}

/// No older copy knows of these any more, or they are here again.
pub(crate) fn forget_deleted(conn: &Connection, ids: &[ProfileId]) -> Result<(), StoreError> {
    let sql = format!("DELETE FROM {DELETED} {IN_LIST}");
    conn.execute(&sql, [id_list(ids)?])?;
    Ok(())
}

/// The profile gets a password: nothing but what is named here may tell anything any more (09 §5.1).
/// An older copy of the database has fewer columns.
pub(super) fn empty_open_columns(conn: &Connection, id: ProfileId) -> Result<(), StoreError> {
    let nothing: String = conn
        .prepare_cached(
            "SELECT group_concat(name || ' = ' || iif(\"notnull\", dflt_value, 'NULL')) \
             FROM pragma_table_info('profile') WHERE name NOT IN ('id', 'name', 'name_key', \
             'group_id', 'sealed', 'dir_name', 'created_at', 'updated_at', 'deleted_at')",
        )?
        .query_row([], |row| row.get(0))?;
    let id = id.to_string();
    let sql = format!("UPDATE profile SET sealed = 1, {nothing} WHERE id = ?1");
    conn.prepare_cached(&sql)?.execute([&id])?;
    conn.prepare_cached("DELETE FROM profile_tag WHERE profile_id = ?1")?
        .execute([&id])?;
    drop_unused_tags(conn)
}

/// The profile has no password any more: everything goes back into its columns.
pub(super) fn fill_open_columns(
    conn: &Connection,
    keys: &Keyring,
    card: &ProfileCard,
    accepted_place: Option<&str>,
    now: i64,
) -> Result<(), StoreError> {
    let mut card = card.clone();
    card.seal = None;
    if !exists(conn, "route", card.route_id.to_string())? {
        return Err(StoreError::RouteNotFound(card.route_id));
    }
    conn.prepare_cached(
        "UPDATE profile SET sealed = 0, pinned = 0, note = '', engine = ?2, \
         engine_version = ?3, route_id = ?4, kind = 'persistent', launch_mode = 'normal', \
         skip_direct_prompt = 0, launch = '{}', launch_schema = ?5, last_launch_at = ?6, \
         last_stop_at = ?7, accepted_place = ?8 WHERE id = ?1",
    )?
    .execute((
        card.id.to_string(),
        card.engine.as_str(),
        version_of(&card),
        card.route_id.to_string(),
        LAUNCH_SCHEMA,
        card.last_launch_at,
        card.last_stop_at,
        accepted_place,
    ))?;
    write_card(conn, keys, &card, now)?;
    write_tags(conn, &card)
}

/// Empty: none.
fn version_of(card: &ProfileCard) -> &str {
    card.engine_version.as_ref().map_or("", VersionId::as_str)
}

/// See [`ProfilesRepo::accepted_place`].
pub(super) fn open_accepted_place(
    conn: &Connection,
    id: ProfileId,
) -> Result<Option<String>, StoreError> {
    let mut statement = conn.prepare_cached("SELECT accepted_place FROM profile WHERE id = ?1")?;
    let place = statement.query_row([id.to_string()], |row| row.get(0));
    place.optional()?.ok_or(StoreError::ProfileNotFound(id))
}

fn insert_card(conn: &Connection, keys: &Keyring, card: &ProfileCard) -> Result<(), StoreError> {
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
        version_of(card),
        card.route_id.to_string(),
        LAUNCH_SCHEMA,
        card.created_at,
    ))?;
    write_card(conn, keys, card, card.updated_at)?;
    write_tags(conn, card)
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
        picture,
        kind,
        launch_mode,
        launch,
        skip_direct_prompt,
        ignores_new_address,
        route_id,
    } = patch;
    replace(&mut card.name, name);
    replace(&mut card.group_id, group_id);
    replace(&mut card.stage_id, stage_id);
    replace(&mut card.pinned, pinned);
    replace(&mut card.tags, tags);
    replace(&mut card.note, note);
    replace(&mut card.picture, picture);
    replace(&mut card.kind, kind);
    replace(&mut card.launch_mode, launch_mode);
    replace(&mut card.launch, launch);
    replace(&mut card.skip_direct_prompt, skip_direct_prompt);
    replace(&mut card.ignores_new_address, ignores_new_address);
    replace(&mut card.route_id, route_id);
    Ok(())
}

/// Gives the card one part of what it was, unless that has been deleted since.
fn put_back(
    conn: &Connection,
    card: &mut ProfileCard,
    old: &ProfileCard,
    part: ProfilePart,
) -> Result<(), StoreError> {
    match part {
        ProfilePart::Name => card.name.clone_from(&old.name),
        ProfilePart::Group => {
            if is_good(conn, "profile_group", old.group_id)? {
                card.group_id = old.group_id;
            }
        }
        ProfilePart::Stage => {
            if is_good(conn, "profile_stage", old.stage_id)? {
                card.stage_id = old.stage_id;
            }
        }
        ProfilePart::Route => {
            if is_good(conn, "route", Some(old.route_id))? {
                card.route_id = old.route_id;
            }
        }
        ProfilePart::Pin => card.pinned = old.pinned,
        ProfilePart::Tags => card.tags = distinct(Some(card.id), old.tags.iter().cloned())?,
        ProfilePart::Note => card.note.clone_from(&old.note),
        ProfilePart::Picture => card.picture = old.picture,
        ProfilePart::LaunchMode => card.launch_mode = old.launch_mode,
        ProfilePart::NewAddress => card.ignores_new_address = old.ignores_new_address,
        ProfilePart::Launch => card.launch.clone_from(&old.launch),
        ProfilePart::Extensions => card.extensions.clone_from(&old.extensions),
    }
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
///
/// `before`: only what differs from it is looked at. The proxy of a sealed profile may be gone,
/// and its note can be changed all the same.
pub(super) fn check_links(
    conn: &Connection,
    card: &ProfileCard,
    before: Option<&ProfileCard>,
) -> Result<(), StoreError> {
    if let Some(id) = card.group_id
        && before.is_none_or(|before| before.group_id != Some(id))
        && !exists(conn, "profile_group", id.to_string())?
    {
        return Err(StoreError::GroupNotFound(id));
    }
    if let Some(id) = card.stage_id
        && before.is_none_or(|before| before.stage_id != Some(id))
        && !exists(conn, "profile_stage", id.to_string())?
    {
        return Err(StoreError::StageNotFound(id));
    }
    if before.is_none_or(|before| before.route_id != card.route_id)
        && !exists(conn, "route", card.route_id.to_string())?
    {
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

/// Their keys.
fn names_in_use(conn: &Connection) -> Result<HashSet<String>, StoreError> {
    let sql = "SELECT name_key FROM profile WHERE deleted_at IS NULL";
    let mut statement = conn.prepare_cached(sql)?;
    let keys = statement.query_map([], |row| row.get(0))?;
    Ok(keys.collect::<Result<_, _>>()?)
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
        let keys = self.store.keys().clone();
        self.store
            .read(move |conn| select(conn, &keys, condition, &[]))
            .await
    }

    pub async fn get(&self, id: ProfileId) -> Result<ProfileCard, StoreError> {
        let keys = self.store.keys().clone();
        self.store.read(move |conn| get(conn, &keys, id)).await
    }

    /// Those of the profiles that are here, in one go.
    pub async fn get_all(&self, ids: Vec<ProfileId>) -> Result<Vec<ProfileCard>, StoreError> {
        let keys = self.store.keys().clone();
        self.store.read(move |conn| known(conn, &keys, &ids)).await
    }

    /// How many profiles are pinned to each version. Those in the bin may come back, and what a
    /// locked one is pinned to nobody sees.
    pub async fn pins(&self) -> Result<HashMap<Pin, usize>, StoreError> {
        let keys = self.store.keys().clone();
        let count = move |conn: &Connection| {
            let mut pins = HashMap::new();
            let mut open = conn.prepare_cached(
                "SELECT engine, engine_version, COUNT(*) FROM profile WHERE sealed = 0 \
                 GROUP BY engine, engine_version",
            )?;
            let mut rows = open.query([])?;
            while let Some(row) = rows.next()? {
                let engine = row.get::<_, String>(0)?.try_into().map_err(bad_row)?;
                let version = row.get::<_, String>(1)?.try_into().ok();
                *pins.entry((engine, version)).or_default() += row.get::<_, usize>(2)?;
            }
            for card in unlocked(conn, &keys)? {
                *pins.entry((card.engine, card.engine_version)).or_default() += 1;
            }
            Ok(pins)
        };
        self.store.read(count).await
    }

    /// Creates a profile for each of the `identities`, or none.
    pub async fn create(
        &self,
        request: ProfileCreate,
        engine_version: VersionId,
        identities: Vec<Identity>,
    ) -> Result<Vec<ProfileCard>, StoreError> {
        let (now, keys) = (self.store.now_ms(), self.store.keys().clone());
        self.store
            .write_bulk(move |conn| {
                let stage_id = match request.stage_id {
                    Some(chosen) => chosen,
                    None => first_stage(conn)?,
                };
                let names = if identities.len() == 1 {
                    vec![request.name]
                } else {
                    let names = request.name.each_numbered(names_in_use(conn)?);
                    names.take(identities.len()).collect()
                };
                let tags = distinct(None, request.tags)?;
                let routes = in_turn(&request.route_ids);
                let cards: Vec<ProfileCard> = names
                    .into_iter()
                    .zip(routes)
                    .zip(&identities)
                    .map(|((name, route_id), identity)| ProfileCard {
                        id: ProfileId::new(),
                        name,
                        group_id: request.group_id,
                        stage_id,
                        pinned: request.pinned,
                        tags: tags.clone(),
                        note: request.note.clone(),
                        picture: request.picture,
                        engine: request.engine.clone(),
                        engine_version: Some(engine_version.clone()),
                        device: identity.kind(),
                        route_id,
                        extensions: request.extensions.clone(),
                        kind: request.kind,
                        launch_mode: request.launch_mode,
                        skip_direct_prompt: false,
                        ignores_new_address: false,
                        launch: request.launch.clone(),
                        created_at: now,
                        updated_at: now,
                        last_launch_at: None,
                        last_stop_at: None,
                        deleted_at: None,
                        seal: None,
                    })
                    .collect();
                for (card, identity) in cards.iter().zip(&identities) {
                    check_links(conn, card, None)?;
                    insert_card(conn, &keys, card)?;
                    identities::write(conn, card.id, identity, now)?;
                }
                Ok(cards)
            })
            .await
    }

    pub async fn update(&self, request: ProfileUpdate) -> Result<ProfileCard, StoreError> {
        let (now, keys) = (self.store.now_ms(), self.store.keys().clone());
        self.store
            .write(move |conn| {
                let id = request.profile_id;
                let before = existing(conn, &keys, &[id])?
                    .pop()
                    .ok_or(StoreError::ProfileNotFound(id))?;
                let mut card = before.clone();
                let new_tags = request.patch.tags.is_some();
                apply(&mut card, request.patch)?;
                card.updated_at = now;
                card.tags = distinct(Some(id), card.tags)?;
                check_links(conn, &card, Some(&before))?;
                write_card(conn, &keys, &card, now)?;
                if new_tags {
                    write_tags(conn, &card)?;
                    drop_unused_tags(conn)?;
                }
                Ok(card)
            })
            .await
    }

    /// Answers with the profiles as they were before.
    pub async fn bulk_update(
        &self,
        request: ProfileBulkUpdate,
    ) -> Result<Vec<ProfileCard>, StoreError> {
        let (now, keys) = (self.store.now_ms(), self.store.keys().clone());
        self.store
            .write_bulk(move |conn| {
                let before = existing(conn, &keys, &request.profile_ids)?;
                let removed: HashSet<String> = request.remove_tags.iter().map(Tag::key).collect();
                let new_tags = !request.add_tags.is_empty() || !removed.is_empty();
                for card_before in &before {
                    let mut card = card_before.clone();
                    replace(&mut card.group_id, request.set_group_id);
                    replace(&mut card.stage_id, request.set_stage_id);
                    replace(&mut card.pinned, request.set_pinned);
                    let is_quiet = request.set_skip_direct_prompt;
                    replace(&mut card.skip_direct_prompt, is_quiet);
                    let ignores = request.set_ignores_new_address;
                    replace(&mut card.ignores_new_address, ignores);
                    check_links(conn, &card, Some(card_before))?;
                    if new_tags {
                        card.tags.extend(request.add_tags.iter().cloned());
                        card.tags.retain(|tag| !removed.contains(&tag.key()));
                        card.tags = distinct(Some(card.id), card.tags)?;
                        write_tags(conn, &card)?;
                    }
                    write_card(conn, &keys, &card, now)?;
                }
                if new_tags {
                    drop_unused_tags(conn)?;
                }
                Ok(before)
            })
            .await
    }

    /// Gives the routes to the profiles in turn. Answers with the profiles as they were.
    pub async fn assign_routes(
        &self,
        profiles: Vec<ProfileId>,
        routes: Vec<RouteId>,
    ) -> Result<Vec<ProfileCard>, StoreError> {
        let (now, keys) = (self.store.now_ms(), self.store.keys().clone());
        self.store
            .write_bulk(move |conn| {
                let before = existing(conn, &keys, &profiles)?;
                let chosen: HashMap<_, _> = profiles.iter().zip(in_turn(&routes)).collect();
                for card_before in &before {
                    let mut card = card_before.clone();
                    replace(&mut card.route_id, chosen.get(&card.id).copied());
                    check_links(conn, &card, Some(card_before))?;
                    write_card(conn, &keys, &card, now)?;
                }
                Ok(before)
            })
            .await
    }

    /// Gives the profiles these parts of `before` back. What has been deleted since is left out,
    /// and so is what a locked profile does not tell.
    pub async fn revert(&self, request: ProfileRevert) -> Result<(), StoreError> {
        let (now, keys) = (self.store.now_ms(), self.store.keys().clone());
        let ProfileRevert {
            profiles: before,
            parts,
        } = request;
        self.store
            .write_bulk(move |conn| {
                let ids: Vec<ProfileId> = before.iter().map(|card| card.id).collect();
                let current = known(conn, &keys, &ids)?;
                let mut old: HashMap<ProfileId, ProfileCard> =
                    before.into_iter().map(|card| (card.id, card)).collect();
                for mut card in current {
                    let Some(old) = old.remove(&card.id) else {
                        continue;
                    };
                    let is_told = !card.is_locked() && !old.is_locked();
                    for part in &parts {
                        if is_told || matches!(part, ProfilePart::Name | ProfilePart::Group) {
                            put_back(conn, &mut card, &old, *part)?;
                        }
                    }
                    if is_told && parts.contains(&ProfilePart::Tags) {
                        write_tags(conn, &card)?;
                    }
                    write_card(conn, &keys, &card, now)?;
                }
                drop_unused_tags(conn)?;
                Ok(())
            })
            .await
    }

    /// Copies everything a person has set. The new profile is not pinned, has no history and
    /// another `identity`. The copy of a sealed profile has the same password.
    pub async fn duplicate(
        &self,
        source: ProfileId,
        identity: Identity,
        change: impl FnOnce(&mut ProfileCard) + Send + 'static,
    ) -> Result<ProfileCard, StoreError> {
        let (now, keys) = (self.store.now_ms(), self.store.keys().clone());
        self.store
            .write(move |conn| {
                let mut card = existing(conn, &keys, &[source])?
                    .pop()
                    .ok_or(StoreError::ProfileNotFound(source))?;
                if card.is_locked() {
                    return Err(StoreError::Locked(source));
                }
                card.id = ProfileId::new();
                card.pinned = false;
                card.created_at = now;
                card.updated_at = now;
                card.last_launch_at = None;
                card.last_stop_at = None;
                change(&mut card);
                if card.seal.is_some() {
                    insert_open_part(conn, &card)?;
                    seals::insert_copy(conn, &keys, source, &card, identity, now)?;
                } else {
                    insert_card(conn, &keys, &card)?;
                    identities::write(conn, card.id, &identity, now)?;
                }
                Ok(card)
            })
            .await
    }

    /// Pins the profiles of the version `old` to the version `new`, those in the bin too: all of
    /// them, or `only` these. What a locked one is pinned to nobody sees. `old` is `None` for those
    /// that have no version. What sites see in the new one nobody has looked at yet.
    pub async fn change_version(
        &self,
        engine: EngineId,
        old: Option<VersionId>,
        new: VersionId,
        only: Option<Vec<ProfileId>>,
    ) -> Result<(), StoreError> {
        let keys = self.store.keys().clone();
        self.store
            .write_bulk(move |conn| {
                let mut cards = match only {
                    Some(ids) => known(conn, &keys, &ids)?,
                    None => select(conn, &keys, "", &[])?,
                };
                cards.retain(|card| {
                    !card.is_locked() && card.engine == engine && card.engine_version == old
                });
                for card in cards {
                    if let Some(mut hidden) = seals::hidden(conn, &keys, card.id)? {
                        hidden.card.engine_version = Some(new.clone());
                        hidden.checked = None;
                        seals::hide(conn, &keys, card.id, &hidden)?;
                        continue;
                    }
                    conn.prepare_cached("UPDATE profile SET engine_version = ?2 WHERE id = ?1")?
                        .execute((card.id.to_string(), new.as_str()))?;
                    identities::forget_check(conn, card.id)?;
                }
                Ok(())
            })
            .await
    }

    /// Writes down that the profile was opened, or closed, just now.
    pub async fn note_session(&self, id: ProfileId, opened: bool) -> Result<(), StoreError> {
        let (now, keys) = (self.store.now_ms(), self.store.keys().clone());
        self.store
            .write(move |conn| {
                if let Some(mut hidden) = seals::hidden(conn, &keys, id)? {
                    let card = &mut hidden.card;
                    let moment = if opened {
                        &mut card.last_launch_at
                    } else {
                        &mut card.last_stop_at
                    };
                    *moment = Some(now);
                    seals::hide(conn, &keys, id, &hidden)?;
                    return Ok(());
                }
                let column = if opened {
                    "last_launch_at"
                } else {
                    "last_stop_at"
                };
                conn.prepare_cached(&format!("UPDATE profile SET {column} = ?2 WHERE id = ?1"))?
                    .execute((id.to_string(), now))?;
                Ok(())
            })
            .await
    }

    /// The place the person lets this profile go online from as it is, as JSON.
    pub async fn accepted_place(&self, id: ProfileId) -> Result<Option<String>, StoreError> {
        let keys = self.store.keys().clone();
        self.store
            .read(move |conn| match seals::hidden(conn, &keys, id)? {
                Some(hidden) => Ok(hidden.accepted_place),
                None => open_accepted_place(conn, id),
            })
            .await
    }

    pub async fn accept_place(&self, id: ProfileId, place: String) -> Result<(), StoreError> {
        let keys = self.store.keys().clone();
        self.store
            .write(move |conn| {
                if let Some(mut hidden) = seals::hidden(conn, &keys, id)? {
                    hidden.accepted_place = Some(place);
                    seals::hide(conn, &keys, id, &hidden)?;
                    return Ok(());
                }
                conn.prepare_cached("UPDATE profile SET accepted_place = ?2 WHERE id = ?1")?
                    .execute((id.to_string(), place))?;
                Ok(())
            })
            .await
    }

    pub async fn trash(&self, ids: Vec<ProfileId>) -> Result<usize, StoreError> {
        let now = self.store.now_ms();
        self.set_deleted_at(ids, Some(now)).await
    }

    /// Those of the profiles that are in the bin.
    pub async fn in_trash(&self, ids: Vec<ProfileId>) -> Result<Vec<ProfileId>, StoreError> {
        self.store
            .read(move |conn| {
                let sql = format!("SELECT id FROM profile {IN_LIST} AND deleted_at IS NOT NULL");
                let mut statement = conn.prepare_cached(&sql)?;
                let found = statement.query_and_then([id_list(&ids)?], id_of)?;
                found.collect()
            })
            .await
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
                Ok(count)
            })
            .await
    }

    /// Profiles in the bin that were put there before `moment`.
    pub async fn in_trash_since(&self, moment: i64) -> Result<Vec<ProfileId>, StoreError> {
        self.store
            .read(move |conn| {
                let mut statement =
                    conn.prepare_cached("SELECT id FROM profile WHERE deleted_at <= ?1")?;
                let ids = statement.query_and_then([moment], id_of)?;
                ids.collect()
            })
            .await
    }

    /// Deletes rows for good, before long in the older copies of the database too. Only profiles
    /// in the bin; the others are left alone. Answers with those that are gone.
    pub async fn delete(&self, ids: Vec<ProfileId>) -> Result<Vec<ProfileId>, StoreError> {
        let gone = self
            .store
            .write_bulk(move |conn| {
                let sql = format!(
                    "DELETE FROM profile {IN_LIST} AND deleted_at IS NOT NULL RETURNING id"
                );
                let mut statement = conn.prepare_cached(&sql)?;
                let gone = statement.query_and_then([id_list(&ids)?], id_of)?;
                let gone = gone.collect::<Result<Vec<ProfileId>, StoreError>>()?;
                drop_unused_tags(conn)?;
                remember_deleted(conn, &gone)?;
                Ok(gone)
            })
            .await?;
        self.store.hide_in_copies();
        self.store.wipe_journal().await?;
        Ok(gone)
    }

    /// Tags of the profiles outside the bin, in the order of the alphabet.
    pub async fn tags(&self) -> Result<Vec<TagUse>, StoreError> {
        let keys = self.store.keys().clone();
        self.store
            .read(move |conn| {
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
                let mut tags = tags.collect::<Result<Vec<TagUse>, StoreError>>()?;
                let unlocked = unlocked(conn, &keys)?.into_iter();
                let unlocked = unlocked.filter(|card| card.deleted_at.is_none());
                for tag in unlocked.flat_map(|card| card.tags) {
                    match tags.iter_mut().find(|known| known.tag.key() == tag.key()) {
                        Some(known) => known.count += 1,
                        None => tags.push(TagUse { tag, count: 1 }),
                    }
                }
                tags.sort_by_cached_key(|known| known.tag.key());
                Ok(tags)
            })
            .await
    }

    /// Renames a tag in every profile or, without `to`, takes it away. Answers with the number
    /// of profiles that had it.
    pub async fn replace_tag(&self, from: Tag, to: Option<Tag>) -> Result<usize, StoreError> {
        let (now, keys) = (self.store.now_ms(), self.store.keys().clone());
        self.store
            .write_bulk(move |conn| {
                let mut holders = select(
                    conn,
                    &keys,
                    "WHERE id IN (SELECT profile_id FROM profile_tag \
                     JOIN tag ON tag.id = tag_id WHERE tag.name_key = ?1)",
                    &[&from.key()],
                )?;
                // Without holders nothing keeps the old spelling, so a change of case alone
                // is stored as well.
                let has_it =
                    |card: &ProfileCard| card.tags.iter().any(|tag| tag.key() == from.key());
                holders.extend(unlocked(conn, &keys)?.into_iter().filter(has_it));
                let all = holders.clone();
                for card in &mut holders {
                    card.tags.clear();
                    write_tags(conn, card)?;
                }
                drop_unused_tags(conn)?;
                for mut card in all {
                    card.tags.retain(|tag| tag.key() != from.key());
                    card.tags = distinct(Some(card.id), to.iter().cloned().chain(card.tags))?;
                    write_tags(conn, &card)?;
                    if card.seal.is_some() {
                        write_card(conn, &keys, &card, now)?;
                    }
                }
                drop_unused_tags(conn)?;
                Ok(holders.len())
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
