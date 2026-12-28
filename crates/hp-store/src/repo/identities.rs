//! Fingerprints of profiles and those they had before.

use hp_domain::identity::{
    Geo, IDENTITY_SCHEMA, Identity, IdentitySeed, MAX_HISTORY, ReplaceReason, ReplacedIdentity,
    SelfCheck,
};
use hp_domain::profile::ProfileKind;
use hp_domain::{HistoryId, ProfileId};
use rusqlite::{Connection, OptionalExtension as _};

use super::seals::{self, Hidden, Keyring};
use super::{from_text, profiles, to_text};
use crate::error::StoreError;
use crate::store::Store;

const TABLE: &str = "identity";
pub(crate) const HISTORY: &str = "identity_history";
/// Entries there must not be: earlier versions of the program have written them.
pub(crate) const OF_DISPOSABLE: &str =
    "profile_id IN (SELECT id FROM profile WHERE kind = 'disposable')";

/// Writes the identity of a profile without a password over the one it had.
pub(super) fn write(
    conn: &Connection,
    profile: ProfileId,
    identity: &Identity,
    now: i64,
) -> Result<(), StoreError> {
    conn.prepare_cached(
        "INSERT INTO identity (profile_id, seed, data_version, schema, payload, created_at, \
         updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
         ON CONFLICT(profile_id) DO UPDATE SET seed = excluded.seed, \
         data_version = excluded.data_version, schema = excluded.schema, \
         payload = excluded.payload, created_at = excluded.created_at, \
         updated_at = excluded.updated_at, checked = NULL",
    )?
    .execute((
        profile.to_string(),
        identity.seed.to_hex(),
        &identity.data_version,
        IDENTITY_SCHEMA,
        serde_json::to_string(identity)?,
        identity.created_at,
        now,
    ))?;
    Ok(())
}

/// Everything the tables tell of the fingerprints of a profile; the history has the latest
/// first.
type Everything = (
    Identity,
    Option<SelfCheck>,
    Vec<(ReplacedIdentity, Identity)>,
);

/// Of a profile that is about to get a password.
pub(super) fn everything(conn: &Connection, profile: ProfileId) -> Result<Everything, StoreError> {
    let (identity, old) = (open_identity(conn, profile)?, open_history(conn, profile)?);
    Ok((identity, open_check(conn, profile)?, old))
}

/// Of a profile that does not have a password any more.
pub(super) fn fill(
    conn: &Connection,
    profile: ProfileId,
    hidden: &Hidden,
    now: i64,
) -> Result<(), StoreError> {
    write(conn, profile, &hidden.identity, now)?;
    if let Some(check) = &hidden.checked {
        note(conn, profile, check)?;
    }
    // The latest is written last, as it was the first time.
    for (entry, identity) in hidden.history.iter().rev() {
        conn.prepare_cached(
            "INSERT INTO identity_history (id, profile_id, schema, payload, reason, replaced_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?
        .execute((
            entry.id.to_string(),
            profile.to_string(),
            IDENTITY_SCHEMA,
            serde_json::to_string(identity)?,
            to_text(TABLE, entry.reason)?,
            entry.replaced_at,
        ))?;
    }
    Ok(())
}

pub(super) fn delete(conn: &Connection, profile: ProfileId) -> Result<(), StoreError> {
    for table in [TABLE, HISTORY] {
        conn.prepare_cached(&format!("DELETE FROM {table} WHERE profile_id = ?1"))?
            .execute([profile.to_string()])?;
    }
    Ok(())
}

pub(super) fn read(
    conn: &Connection,
    keys: &Keyring,
    profile: ProfileId,
) -> Result<Identity, StoreError> {
    match seals::hidden(conn, keys, profile)? {
        Some(hidden) => Ok(hidden.identity),
        None => open_identity(conn, profile),
    }
}

/// Whether a profile without a password has this seed.
pub(super) fn has_seed(conn: &Connection, seed: IdentitySeed) -> Result<bool, StoreError> {
    let sql = "SELECT EXISTS (SELECT 1 FROM identity WHERE seed = ?1)";
    let mut statement = conn.prepare_cached(sql)?;
    Ok(statement.query_row([seed.to_hex()], |row| row.get(0))?)
}

fn open_identity(conn: &Connection, profile: ProfileId) -> Result<Identity, StoreError> {
    let payload: Option<String> = conn
        .prepare_cached("SELECT payload FROM identity WHERE profile_id = ?1")?
        .query_row([profile.to_string()], |row| row.get(0))
        .optional()?;
    let payload = payload.ok_or(StoreError::ProfileNotFound(profile))?;
    Ok(serde_json::from_str(&payload)?)
}

fn open_history(
    conn: &Connection,
    profile: ProfileId,
) -> Result<Vec<(ReplacedIdentity, Identity)>, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT id, reason, replaced_at, payload FROM identity_history WHERE profile_id = ?1 \
         ORDER BY rowid DESC",
    )?;
    let entries = statement.query_and_then([profile.to_string()], |row| {
        let entry = ReplacedIdentity {
            id: row
                .get::<_, String>(0)?
                .parse()
                .map_err(|e| StoreError::bad_row(TABLE, e))?,
            reason: from_text(TABLE, row.get(1)?)?,
            replaced_at: row.get(2)?,
            device: None,
        };
        Ok((entry, serde_json::from_str(&row.get::<_, String>(3)?)?))
    })?;
    entries.collect()
}

fn open_check(conn: &Connection, profile: ProfileId) -> Result<Option<SelfCheck>, StoreError> {
    let check: Option<String> = conn
        .prepare_cached("SELECT checked FROM identity WHERE profile_id = ?1")?
        .query_row([profile.to_string()], |row| row.get(0))
        .optional()?
        .flatten();
    let check = check.map(|check| serde_json::from_str(&check));
    Ok(check.transpose()?)
}

pub(super) fn forget_check(conn: &Connection, profile: ProfileId) -> Result<(), StoreError> {
    conn.prepare_cached("UPDATE identity SET checked = NULL WHERE profile_id = ?1")?
        .execute([profile.to_string()])?;
    Ok(())
}

fn note(conn: &Connection, profile: ProfileId, check: &SelfCheck) -> Result<(), StoreError> {
    conn.prepare_cached("UPDATE identity SET checked = ?2 WHERE profile_id = ?1")?
        .execute((profile.to_string(), serde_json::to_string(check)?))?;
    Ok(())
}

/// Whether a person may want the `old` identity back. The history is short, and small changes must not
/// push out of it what sites know the profile by. `latest`: the last one that got there. `opened`:
/// when sites have last seen the profile.
fn is_kept(
    reason: ReplaceReason,
    old: &Identity,
    latest: Option<&ReplacedIdentity>,
    opened: Option<i64>,
) -> bool {
    match reason {
        // A place that has come from the proxy comes from there again.
        ReplaceReason::Fit => old.has_own_place,
        ReplaceReason::Edit => latest.is_none_or(|latest| {
            // One that was restored is in the history no more, and sites may know it from before.
            latest.reason == ReplaceReason::Restore || opened > Some(latest.replaced_at)
        }),
        ReplaceReason::Regenerate | ReplaceReason::Restore | ReplaceReason::Computer => true,
    }
}

/// Puts `identity` in the place of the present one, which goes to the history. A disposable
/// profile has none: nobody is to know later what it has passed for.
fn replace(
    conn: &Connection,
    keys: &Keyring,
    profile: ProfileId,
    identity: &Identity,
    reason: ReplaceReason,
    now: i64,
) -> Result<(), StoreError> {
    let card = profiles::get(conn, keys, profile)?;
    let has_history = card.kind == ProfileKind::Persistent;
    if let Some(mut hidden) = seals::hidden(conn, keys, profile)? {
        let old = std::mem::replace(&mut hidden.identity, identity.clone());
        let latest = hidden.history.first().map(|(entry, _)| entry);
        if !has_history {
            hidden.history.clear();
        } else if is_kept(reason, &old, latest, card.last_launch_at) {
            let entry = ReplacedIdentity {
                id: HistoryId::new(),
                reason,
                replaced_at: now,
                device: None,
            };
            hidden.history.insert(0, (entry, old));
            hidden.history.truncate(MAX_HISTORY as usize);
        }
        hidden.checked = None;
        return seals::hide(conn, keys, profile, &hidden);
    }
    let id = profile.to_string();
    let (old, history) = (open_identity(conn, profile)?, open_history(conn, profile)?);
    let latest = history.first().map(|(entry, _)| entry);
    if has_history && is_kept(reason, &old, latest, card.last_launch_at) {
        conn.prepare_cached(
            "INSERT INTO identity_history (id, profile_id, schema, payload, reason, replaced_at) \
             SELECT ?1, profile_id, schema, payload, ?2, ?3 FROM identity WHERE profile_id = ?4",
        )?
        .execute((
            HistoryId::new().to_string(),
            to_text(TABLE, reason)?,
            now,
            &id,
        ))?;
    }
    write(conn, profile, identity, now)?;
    conn.prepare_cached(
        "DELETE FROM identity_history WHERE profile_id = ?1 AND id NOT IN (\
         SELECT id FROM identity_history WHERE profile_id = ?1 \
         ORDER BY rowid DESC LIMIT ?2)",
    )?
    .execute((&id, MAX_HISTORY))?;
    Ok(())
}

#[derive(Debug, Clone)]
pub struct IdentitiesRepo {
    store: Store,
}

impl IdentitiesRepo {
    pub(crate) fn new(store: Store) -> Self {
        Self { store }
    }

    /// The identity and what the profile can go back to, the latest first.
    pub async fn get(
        &self,
        profile: ProfileId,
    ) -> Result<(Identity, Vec<ReplacedIdentity>), StoreError> {
        let keys = self.store.keys().clone();
        self.store
            .read(move |conn| {
                let (identity, history) = match seals::hidden(conn, &keys, profile)? {
                    Some(hidden) => (hidden.identity, hidden.history),
                    None => (open_identity(conn, profile)?, open_history(conn, profile)?),
                };
                let shown = |(entry, old): (ReplacedIdentity, Identity)| ReplacedIdentity {
                    device: old.device,
                    ..entry
                };
                Ok((identity, history.into_iter().map(shown).collect()))
            })
            .await
    }

    /// What a page saw of the present identity last.
    pub async fn last_check(&self, profile: ProfileId) -> Result<Option<SelfCheck>, StoreError> {
        let keys = self.store.keys().clone();
        self.store
            .read(move |conn| match seals::hidden(conn, &keys, profile)? {
                Some(hidden) => Ok(hidden.checked),
                None => open_check(conn, profile),
            })
            .await
    }

    /// Keeps what a page saw of `identity`, unless the profile has another one by now.
    pub async fn note_check(
        &self,
        profile: ProfileId,
        identity: Identity,
        check: SelfCheck,
    ) -> Result<(), StoreError> {
        let keys = self.store.keys().clone();
        self.store
            .write(move |conn| {
                match seals::hidden(conn, &keys, profile)? {
                    Some(mut hidden) if hidden.identity == identity => {
                        hidden.checked = Some(check);
                        seals::hide(conn, &keys, profile, &hidden)?;
                    }
                    None if open_identity(conn, profile)? == identity => {
                        note(conn, profile, &check)?;
                    }
                    _ => {}
                }
                Ok(())
            })
            .await
    }

    /// Gives every one of the profiles its new identity, or none of them. The present ones go to
    /// the history.
    pub async fn replace_all(
        &self,
        identities: Vec<(ProfileId, Identity)>,
        reason: ReplaceReason,
    ) -> Result<usize, StoreError> {
        let (now, keys) = (self.store.now_ms(), self.store.keys().clone());
        let count = self
            .store
            .write_bulk(move |conn| {
                for (profile, identity) in &identities {
                    replace(conn, &keys, *profile, identity, reason, now)?;
                }
                Ok(identities.len())
            })
            .await?;
        // Those of disposable profiles are not only forgotten but overwritten.
        self.store.wipe_journal().await?;
        Ok(count)
    }

    /// Puts another identity in the place of the present one, which goes to the history.
    pub async fn replace(
        &self,
        profile: ProfileId,
        identity: Identity,
        reason: ReplaceReason,
    ) -> Result<(), StoreError> {
        let (now, keys) = (self.store.now_ms(), self.store.keys().clone());
        self.store
            .write(move |conn| {
                replace(conn, &keys, profile, &identity, reason, now)?;
                Ok(())
            })
            .await
    }

    /// Changes the place a profile tells of.
    pub async fn fit(&self, profile: ProfileId, geo: Geo) -> Result<Identity, StoreError> {
        let (now, keys) = (self.store.now_ms(), self.store.keys().clone());
        self.store
            .write(move |conn| {
                let mut identity = read(conn, &keys, profile)?;
                identity.geo = Some(geo);
                replace(conn, &keys, profile, &identity, ReplaceReason::Fit, now)?;
                Ok(identity)
            })
            .await
    }

    /// Swaps the present identity with one from the history.
    pub async fn restore(&self, profile: ProfileId, entry: HistoryId) -> Result<(), StoreError> {
        let (now, keys) = (self.store.now_ms(), self.store.keys().clone());
        self.store
            .write(move |conn| {
                if let Some(mut hidden) = seals::hidden(conn, &keys, profile)? {
                    let mut history = hidden.history.iter();
                    let at = history.position(|(known, _)| known.id == entry);
                    let (_, identity) = hidden.history.remove(at.ok_or(StoreError::HistoryGone)?);
                    seals::hide(conn, &keys, profile, &hidden)?;
                    replace(conn, &keys, profile, &identity, ReplaceReason::Restore, now)?;
                    return Ok(());
                }
                let payload: Option<String> = conn
                    .prepare_cached(
                        "DELETE FROM identity_history WHERE id = ?1 AND profile_id = ?2 \
                         RETURNING payload",
                    )?
                    .query_row([entry.to_string(), profile.to_string()], |row| row.get(0))
                    .optional()?;
                let payload = payload.ok_or(StoreError::HistoryGone)?;
                let identity = serde_json::from_str(&payload)?;
                replace(conn, &keys, profile, &identity, ReplaceReason::Restore, now)?;
                Ok(())
            })
            .await
    }
}
