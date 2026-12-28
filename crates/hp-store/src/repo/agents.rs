//! Agents, what they need not ask about any more, and what they have done.

use hp_domain::agent::{AgentCard, Allowed, JournalEntry, Rights};
use hp_domain::profile::{AgentName, ProfileCard, ProfileKind};
use hp_domain::{AgentId, ProfileId};
use rusqlite::{Connection, OptionalExtension as _, Row};

use super::{bring, check_name_is_free, from_text, profiles, to_text};
use crate::error::StoreError;
use crate::store::Store;

const TABLE: &str = "agent";
pub(crate) const JOURNAL: &str = "agent_journal";
const ENTRIES: &str = "SELECT id, at, agent_id, agent, command, profiles, site, params, consent, \
     error, took_ms FROM agent_journal";
/// The parameters of a call the journal does not tell.
const NO_PARAMS: &str = "{}";
/// The columns [`card`] reads, in its order.
const SELECT: &str = "SELECT id, name, rights, hint, created_at, last_used_at FROM agent";
/// How long the journal remembers.
const KEPT_MS: i64 = 90 * 24 * 60 * 60 * 1000;
const MOST_ENTRIES: i64 = 100_000;

/// The hash of a key and its last characters.
#[derive(Debug, Clone)]
pub struct KeyMark {
    pub hash: [u8; 32],
    pub hint: String,
}

fn bad_row(reason: impl std::fmt::Display) -> StoreError {
    StoreError::bad_row(TABLE, reason)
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

/// What the journal may tell of a call to these profiles: of a disposable one nothing, and of one
/// with a password only that something was done. `None`: nothing is left to tell.
fn told(mut entry: JournalEntry, profiles: &[ProfileCard]) -> Option<JournalEntry> {
    let is_disposable = |card: &ProfileCard| card.kind == ProfileKind::Disposable;
    let mut hiding = profiles
        .iter()
        .filter(|card| is_disposable(card) || card.seal.is_some())
        .peekable();
    if hiding.peek().is_none() {
        return Some(entry);
    }
    entry.site = None;
    NO_PARAMS.clone_into(&mut entry.params);
    for card in hiding.filter(|card| is_disposable(card)) {
        entry.profile_ids.retain(|id| *id != card.id);
    }
    (!entry.profile_ids.is_empty()).then_some(entry)
}

/// The profile has a password from now on.
pub(super) fn hide(conn: &Connection, profile: ProfileId) -> Result<(), StoreError> {
    let sql = "UPDATE agent_journal SET site = NULL, params = ?2 \
               WHERE EXISTS (SELECT 1 FROM json_each(profiles) WHERE value = ?1)";
    conn.prepare_cached(sql)?
        .execute((profile.to_string(), NO_PARAMS))?;
    Ok(())
}

/// In the copy that takes the place of the database of `now` agents may do what they may now: whoever
/// was disconnected since stays so, and a key that was replaced opens nothing. Their journal goes on.
pub(crate) fn bring_all(copy: &Connection, now: &Connection) -> Result<(), StoreError> {
    copy.execute_batch(
        "DELETE FROM agent; DELETE FROM agent_journal; DELETE FROM setting WHERE key GLOB 'mcp.*';",
    )?;
    let settings = "SELECT key, value, updated_at FROM setting WHERE key GLOB 'mcp.*'";
    let insert = copy.prepare("INSERT INTO setting VALUES (?1, ?2, ?3)")?;
    bring(now.prepare(settings)?, [], insert)?;
    let agents = "SELECT id, name, name_key, rights, key_hash, hint, created_at, last_used_at \
                  FROM agent";
    let insert = copy.prepare(
        "INSERT INTO agent (id, name, name_key, rights, key_hash, hint, created_at, last_used_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?;
    bring(now.prepare(agents)?, [], insert)?;
    let allowed = "SELECT agent_id, command, profile_id FROM agent_allowed ORDER BY rowid";
    // The copy may not have the profile.
    let insert = copy.prepare(
        "INSERT INTO agent_allowed SELECT ?1, ?2, ?3 \
         WHERE ?3 IS NULL OR EXISTS (SELECT 1 FROM profile WHERE id = ?3)",
    )?;
    bring(now.prepare(allowed)?, [], insert)?;
    let insert = copy.prepare(
        "INSERT INTO agent_journal (id, at, agent_id, agent, command, profiles, site, params, \
         consent, error, took_ms) VALUES (?1, ?2, (SELECT id FROM agent WHERE id = ?3), ?4, ?5, \
         ?6, ?7, ?8, ?9, ?10, ?11)",
    )?;
    bring(now.prepare(ENTRIES)?, [], insert)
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
                check_name_is_free(conn, TABLE, (name.as_str(), &name.key()), "")?;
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
                get(conn, id)
            })
            .await
    }

    pub async fn update(
        &self,
        id: AgentId,
        rights: Option<Rights>,
        forget: Option<Allowed>,
    ) -> Result<AgentCard, StoreError> {
        self.store
            .write(move |conn| {
                get(conn, id)?;
                let own = id.to_string();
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
                get(conn, id)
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
                get(conn, id)
            })
            .await
    }

    pub async fn delete(&self, id: AgentId) -> Result<(), StoreError> {
        self.store
            .write(move |conn| {
                get(conn, id)?;
                conn.execute("DELETE FROM agent WHERE id = ?1", [id.to_string()])?;
                Ok(())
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
                Ok(())
            })
            .await
    }

    /// Notes what an agent has done and when it was here.
    pub async fn note(&self, entry: JournalEntry) -> Result<(), StoreError> {
        let keys = self.store.keys().clone();
        self.store
            .write(move |conn| {
                let agent = entry.agent_id.map(|id| id.to_string());
                // It may have been shown out while it was at work.
                let known = "SELECT id FROM agent WHERE id = ?1";
                let agent: Option<String> = conn
                    .query_row(known, [&agent], |row| row.get(0))
                    .optional()?;
                conn.execute(
                    "UPDATE agent SET last_used_at = ?2 WHERE id = ?1",
                    (&agent, entry.at),
                )?;
                let about = profiles::known(conn, &keys, &entry.profile_ids)?;
                let Some(entry) = told(entry, &about) else {
                    return Ok(());
                };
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
                Ok(())
            })
            .await
    }

    /// Forgets the entries the journal has kept for long enough.
    pub async fn tidy_journal(&self) -> Result<(), StoreError> {
        let now = self.store.now_ms();
        self.store
            .write(move |conn| {
                conn.execute(
                    "DELETE FROM agent_journal WHERE at < ?1 \
                     OR id <= (SELECT MAX(id) FROM agent_journal) - ?2",
                    (now - KEPT_MS, MOST_ENTRIES),
                )?;
                Ok(())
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
        self.store
            .read(move |conn| {
                let mut statement = conn.prepare_cached(&format!(
                    "{ENTRIES} WHERE (?1 IS NULL OR agent_id = ?1) AND id < ?2 \
                     ORDER BY id DESC LIMIT ?3"
                ))?;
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
                Ok(())
            })
            .await
    }
}
