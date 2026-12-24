//! Agents, what they need not ask about any more, and what they have done.

use hp_domain::agent::{AgentCard, Allowed, JournalEntry, Rights};
use hp_domain::profile::AgentName;
use hp_domain::{AgentId, ProfileId};
use rusqlite::{Connection, OptionalExtension as _, Row};

use super::{from_text, to_text};
use crate::error::StoreError;
use crate::store::Store;
use crate::writer::Change;

const TABLE: &str = "agent";
/// The columns [`card`] reads, in its order.
const SELECT: &str = "SELECT id, name, rights, hint, created_at, last_used_at FROM agent";
/// How long the journal remembers.
const KEPT_MS: i64 = 90 * 24 * 60 * 60 * 1000;
const MOST_ENTRIES: i64 = 100_000;
/// The journal is tidied once in so many entries.
const TIDIED_EVERY: i64 = 500;

/// The hash of a key and its last characters.
#[derive(Debug, Clone)]
pub struct KeyMark {
    pub hash: [u8; 32],
    pub hint: String,
}

fn bad_row(reason: impl std::fmt::Display) -> StoreError {
    StoreError::bad_row(TABLE, reason)
}

fn changed(id: AgentId) -> Vec<Change> {
    vec![Change {
        table: TABLE,
        ids: vec![id.to_string()],
    }]
}

fn card(conn: &Connection, row: &Row<'_>) -> Result<AgentCard, StoreError> {
    let id: String = row.get(0)?;
    let mut allowed = conn.prepare_cached(
        "SELECT command, profile_id FROM agent_allowed WHERE agent_id = ?1 ORDER BY rowid",
    )?;
    let allowed = allowed.query_and_then([&id], |row| {
        let profile_id: Option<String> = row.get(1)?;
        Ok::<_, StoreError>(Allowed {
            command: row.get(0)?,
            profile_id: profile_id
                .map(|id| id.parse())
                .transpose()
                .map_err(bad_row)?,
        })
    })?;
    Ok(AgentCard {
        allowed: allowed.collect::<Result<_, _>>()?,
        id: id.parse().map_err(bad_row)?,
        name: AgentName::new(&row.get::<_, String>(1)?).map_err(bad_row)?,
        rights: serde_json::from_str(&row.get::<_, String>(2)?).map_err(bad_row)?,
        hint: row.get(3)?,
        created_at: row.get(4)?,
        last_used_at: row.get(5)?,
    })
}

fn get(conn: &Connection, id: AgentId) -> Result<AgentCard, StoreError> {
    let mut statement = conn.prepare_cached(&format!("{SELECT} WHERE id = ?1"))?;
    let mut rows = statement.query_and_then([id.to_string()], |row| card(conn, row))?;
    rows.next().unwrap_or(Err(StoreError::AgentNotFound(id)))
}

fn make_sure_free(conn: &Connection, name: &AgentName, own: &str) -> Result<(), StoreError> {
    let mut statement =
        conn.prepare_cached("SELECT 1 FROM agent WHERE name_key = ?1 AND id != ?2")?;
    if statement.exists((name.key(), own))? {
        return Err(StoreError::NameTaken(name.to_string()));
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct AgentsRepo {
    store: Store,
}

impl AgentsRepo {
    pub(crate) fn new(store: Store) -> Self {
        Self { store }
    }

    /// The first ones let in come first.
    pub async fn list(&self) -> Result<Vec<AgentCard>, StoreError> {
        self.store
            .read(|conn| {
                let mut statement =
                    conn.prepare_cached(&format!("{SELECT} ORDER BY created_at, id"))?;
                let rows = statement.query_and_then([], |row| card(conn, row))?;
                rows.collect()
            })
            .await
    }

    /// `None`: nobody has this key.
    pub async fn with_key(&self, hash: [u8; 32]) -> Result<Option<AgentCard>, StoreError> {
        self.store
            .read(move |conn| {
                let mut statement =
                    conn.prepare_cached(&format!("{SELECT} WHERE key_hash = ?1"))?;
                let mut rows = statement.query_and_then([hash], |row| card(conn, row))?;
                rows.next().transpose()
            })
            .await
    }

    pub async fn get(&self, id: AgentId) -> Result<AgentCard, StoreError> {
        self.store.read(move |conn| get(conn, id)).await
    }

    pub async fn create(
        &self,
        name: AgentName,
        rights: Rights,
        key: KeyMark,
    ) -> Result<AgentCard, StoreError> {
        let now = self.store.now_ms();
        self.store
            .write(move |conn| {
                make_sure_free(conn, &name, "")?;
                let id = AgentId::new();
                conn.execute(
                    "INSERT INTO agent (id, name, name_key, rights, key_hash, hint, created_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    (
                        id.to_string(),
                        name.as_str(),
                        name.key(),
                        serde_json::to_string(&rights)?,
                        key.hash,
                        key.hint,
                        now,
                    ),
                )?;
                Ok((get(conn, id)?, changed(id)))
            })
            .await
    }

    pub async fn update(
        &self,
        id: AgentId,
        name: Option<AgentName>,
        rights: Option<Rights>,
        forget: Option<Allowed>,
    ) -> Result<AgentCard, StoreError> {
        self.store
            .write(move |conn| {
                get(conn, id)?;
                let own = id.to_string();
                if let Some(name) = name {
                    make_sure_free(conn, &name, &own)?;
                    conn.execute(
                        "UPDATE agent SET name = ?2, name_key = ?3 WHERE id = ?1",
                        (&own, name.as_str(), name.key()),
                    )?;
                }
                if let Some(rights) = rights {
                    conn.execute(
                        "UPDATE agent SET rights = ?2 WHERE id = ?1",
                        (&own, serde_json::to_string(&rights)?),
                    )?;
                }
                if let Some(Allowed {
                    command,
                    profile_id,
                }) = forget
                {
                    conn.execute(
                        "DELETE FROM agent_allowed \
                         WHERE agent_id = ?1 AND command = ?2 AND profile_id IS ?3",
                        (&own, command, profile_id.map(|id| id.to_string())),
                    )?;
                }
                Ok((get(conn, id)?, changed(id)))
            })
            .await
    }

    pub async fn renew(&self, id: AgentId, key: KeyMark) -> Result<AgentCard, StoreError> {
        self.store
            .write(move |conn| {
                conn.execute(
                    "UPDATE agent SET key_hash = ?2, hint = ?3 WHERE id = ?1",
                    (id.to_string(), key.hash, key.hint),
                )?;
                Ok((get(conn, id)?, changed(id)))
            })
            .await
    }

    pub async fn delete(&self, id: AgentId) -> Result<(), StoreError> {
        self.store
            .write(move |conn| {
                get(conn, id)?;
                conn.execute("DELETE FROM agent WHERE id = ?1", [id.to_string()])?;
                Ok(((), changed(id)))
            })
            .await
    }

    /// It need not ask about this any more. Without profiles: with none of them.
    pub async fn allow(
        &self,
        id: AgentId,
        command: String,
        profile_ids: Option<Vec<ProfileId>>,
    ) -> Result<(), StoreError> {
        self.store
            .write(move |conn| {
                let mut statement = conn.prepare_cached(
                    "INSERT OR IGNORE INTO agent_allowed (agent_id, command, profile_id) \
                     VALUES (?1, ?2, ?3)",
                )?;
                let everywhere = profile_ids.is_none();
                let profiles = profile_ids
                    .into_iter()
                    .flatten()
                    .map(|id| Some(id.to_string()));
                for profile in profiles.chain(everywhere.then_some(None)) {
                    statement.execute((id.to_string(), &command, profile))?;
                }
                Ok(((), changed(id)))
            })
            .await
    }

    /// Notes what an agent has done and when it was here.
    pub async fn note(&self, entry: JournalEntry) -> Result<(), StoreError> {
        const JOURNAL: &str = "agent_journal";
        self.store
            .write(move |conn| {
                let agent = entry.agent_id.map(|id| id.to_string());
                // It may have been shown out while it was at work.
                let known = "SELECT id FROM agent WHERE id = ?1";
                let agent: Option<String> = conn
                    .query_row(known, [&agent], |row| row.get(0))
                    .optional()?;
                let consent = entry.consent.map(|consent| to_text(JOURNAL, consent));
                conn.execute(
                    "INSERT INTO agent_journal (at, agent_id, agent, command, profiles, site, \
                     params, consent, error, took_ms) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    (
                        entry.at,
                        &agent,
                        entry.agent,
                        entry.command,
                        serde_json::to_string(&entry.profile_ids)?,
                        entry.site,
                        entry.params,
                        consent.transpose()?,
                        entry.error.map(hp_domain::ErrorCode::as_str),
                        entry.took_ms,
                    ),
                )?;
                let id = conn.last_insert_rowid();
                conn.execute(
                    "UPDATE agent SET last_used_at = ?2 WHERE id = ?1",
                    (&agent, entry.at),
                )?;
                if id % TIDIED_EVERY == 0 {
                    conn.execute(
                        "DELETE FROM agent_journal WHERE at < ?1 OR id <= ?2",
                        (entry.at - KEPT_MS, id - MOST_ENTRIES),
                    )?;
                }
                Ok(((), Vec::new()))
            })
            .await
    }

    /// The latest first, older than `before`.
    pub async fn journal(
        &self,
        agent: Option<AgentId>,
        before: Option<i64>,
        limit: u32,
    ) -> Result<Vec<JournalEntry>, StoreError> {
        const JOURNAL: &str = "agent_journal";
        self.store
            .read(move |conn| {
                let mut statement = conn.prepare_cached(
                    "SELECT id, at, agent_id, agent, command, profiles, site, params, consent, \
                     error, took_ms FROM agent_journal \
                     WHERE (?1 IS NULL OR agent_id = ?1) AND id < ?2 ORDER BY id DESC LIMIT ?3",
                )?;
                let agent = agent.map(|id| id.to_string());
                let before = before.unwrap_or(i64::MAX);
                let rows = statement.query_and_then((agent, before, limit), |row| {
                    let agent: Option<String> = row.get(2)?;
                    let consent: Option<String> = row.get(8)?;
                    let error: Option<String> = row.get(9)?;
                    Ok(JournalEntry {
                        id: row.get(0)?,
                        at: row.get(1)?,
                        agent_id: agent.map(|id| id.parse()).transpose().map_err(bad_row)?,
                        agent: row.get(3)?,
                        command: row.get(4)?,
                        profile_ids: serde_json::from_str(&row.get::<_, String>(5)?)?,
                        site: row.get(6)?,
                        params: row.get(7)?,
                        consent: consent.map(|text| from_text(JOURNAL, text)).transpose()?,
                        error: error.map(|text| from_text(JOURNAL, text)).transpose()?,
                        took_ms: row.get(10)?,
                    })
                })?;
                rows.collect()
            })
            .await
    }

    pub async fn clear_journal(&self) -> Result<(), StoreError> {
        self.store
            .write_bulk(|conn| {
                conn.execute("DELETE FROM agent_journal", [])?;
                Ok(((), Vec::new()))
            })
            .await
    }
}
