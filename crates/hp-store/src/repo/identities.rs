//! Fingerprints of profiles and those they had before.

use hp_domain::identity::{
    Geo, IDENTITY_SCHEMA, Identity, MAX_HISTORY, ReplaceReason, ReplacedIdentity, SelfCheck,
};
use hp_domain::{HistoryId, ProfileId};
use rusqlite::{Connection, OptionalExtension as _};

use super::{changed, from_text, to_text};
use crate::error::StoreError;
use crate::store::Store;

const TABLE: &str = "identity";

/// Writes the identity of a profile over the one it had.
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

fn read(conn: &Connection, profile: ProfileId) -> Result<Identity, StoreError> {
    let payload: Option<String> = conn
        .prepare_cached("SELECT payload FROM identity WHERE profile_id = ?1")?
        .query_row([profile.to_string()], |row| row.get(0))
        .optional()?;
    let payload = payload.ok_or(StoreError::ProfileNotFound(profile))?;
    Ok(serde_json::from_str(&payload)?)
}

fn history(conn: &Connection, profile: ProfileId) -> Result<Vec<ReplacedIdentity>, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT id, reason, replaced_at FROM identity_history WHERE profile_id = ?1 \
         ORDER BY replaced_at DESC, rowid DESC",
    )?;
    let entries = statement.query_and_then([profile.to_string()], |row| {
        Ok(ReplacedIdentity {
            id: row
                .get::<_, String>(0)?
                .parse()
                .map_err(|e| StoreError::bad_row(TABLE, e))?,
            reason: from_text(TABLE, row.get(1)?)?,
            replaced_at: row.get(2)?,
        })
    })?;
    entries.collect()
}

/// Puts `identity` in the place of the present one, which goes to the history.
fn replace(
    conn: &Connection,
    profile: ProfileId,
    identity: &Identity,
    reason: ReplaceReason,
    now: i64,
) -> Result<(), StoreError> {
    let id = profile.to_string();
    let kept = conn
        .prepare_cached(
            "INSERT INTO identity_history (id, profile_id, schema, payload, reason, replaced_at) \
             SELECT ?1, profile_id, schema, payload, ?2, ?3 FROM identity WHERE profile_id = ?4",
        )?
        .execute((
            HistoryId::new().to_string(),
            to_text(TABLE, reason)?,
            now,
            &id,
        ))?;
    if kept == 0 {
        return Err(StoreError::ProfileNotFound(profile));
    }
    write(conn, profile, identity, now)?;
    conn.prepare_cached(
        "DELETE FROM identity_history WHERE profile_id = ?1 AND id NOT IN (\
         SELECT id FROM identity_history WHERE profile_id = ?1 \
         ORDER BY replaced_at DESC, rowid DESC LIMIT ?2)",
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
        self.store
            .read(move |conn| Ok((read(conn, profile)?, history(conn, profile)?)))
            .await
    }

    /// What a page saw of the present identity last.
    pub async fn last_check(&self, profile: ProfileId) -> Result<Option<SelfCheck>, StoreError> {
        self.store
            .read(move |conn| {
                let check: Option<String> = conn
                    .prepare_cached("SELECT checked FROM identity WHERE profile_id = ?1")?
                    .query_row([profile.to_string()], |row| row.get(0))
                    .optional()?
                    .flatten();
                Ok(check
                    .map(|check| serde_json::from_str(&check))
                    .transpose()?)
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
        self.store
            .write(move |conn| {
                if read(conn, profile)? == identity {
                    conn.prepare_cached("UPDATE identity SET checked = ?2 WHERE profile_id = ?1")?
                        .execute((profile.to_string(), serde_json::to_string(&check)?))?;
                }
                Ok(((), changed([profile])))
            })
            .await
    }

    /// Gives every one of the profiles its new identity, or none of them.
    pub async fn regenerate(
        &self,
        identities: Vec<(ProfileId, Identity)>,
    ) -> Result<usize, StoreError> {
        let now = self.store.now_ms();
        self.store
            .write_bulk(move |conn| {
                for (profile, identity) in &identities {
                    replace(conn, *profile, identity, ReplaceReason::Regenerate, now)?;
                }
                let changes = changed(identities.iter().map(|(profile, _)| *profile));
                Ok((identities.len(), changes))
            })
            .await
    }

    /// Puts another identity in the place of the present one, which goes to the history.
    pub async fn replace(
        &self,
        profile: ProfileId,
        identity: Identity,
        reason: ReplaceReason,
    ) -> Result<(), StoreError> {
        let now = self.store.now_ms();
        self.store
            .write(move |conn| {
                replace(conn, profile, &identity, reason, now)?;
                Ok(((), changed([profile])))
            })
            .await
    }

    /// Changes the place a profile tells of.
    pub async fn fit(&self, profile: ProfileId, geo: Geo) -> Result<Identity, StoreError> {
        let now = self.store.now_ms();
        self.store
            .write(move |conn| {
                let mut identity = read(conn, profile)?;
                identity.geo = Some(geo);
                replace(conn, profile, &identity, ReplaceReason::Fit, now)?;
                Ok((identity, changed([profile])))
            })
            .await
    }

    /// Swaps the present identity with one from the history.
    pub async fn restore(&self, profile: ProfileId, entry: HistoryId) -> Result<(), StoreError> {
        let now = self.store.now_ms();
        self.store
            .write(move |conn| {
                let payload: Option<String> = conn
                    .prepare_cached(
                        "DELETE FROM identity_history WHERE id = ?1 AND profile_id = ?2 \
                         RETURNING payload",
                    )?
                    .query_row([entry.to_string(), profile.to_string()], |row| row.get(0))
                    .optional()?;
                let payload = payload.ok_or(StoreError::HistoryGone)?;
                let identity = serde_json::from_str(&payload)?;
                replace(conn, profile, &identity, ReplaceReason::Restore, now)?;
                Ok(((), changed([profile])))
            })
            .await
    }
}
