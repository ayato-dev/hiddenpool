//! Profiles with a password (09 §5): what of them is hidden, and who may see it. The other
//! repositories ask here, so the rest of the program meets a profile like any other as soon as
//! its key is known.

use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};

use hp_crypto::envelope::{DataKey, Envelope};
use hp_crypto::{Key, Sealed};
use hp_domain::ProfileId;
use hp_domain::identity::{Identity, ReplacedIdentity, SelfCheck};
use hp_domain::profile::ProfileCard;
use rusqlite::{Connection, OptionalExtension as _, Row};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::{agents, identities, profiles, transfer};
use crate::error::StoreError;
use crate::store::Store;
use crate::vault::{Place, VaultKey};

const TABLE: &str = "profile_seal";

/// The key of a profile whose password has been given.
#[derive(Debug)]
pub struct Unlocked {
    pub key: DataKey,
    settings: Key,
    /// Made of the password, for a copy with the same one. Nobody has given it when the key
    /// comes from a browser that has outlived the program.
    pub password: Option<Arc<Key>>,
}

impl Unlocked {
    pub fn new(key: DataKey, password: Option<Arc<Key>>) -> Result<Self, StoreError> {
        Ok(Self {
            settings: key.for_settings()?,
            key,
            password,
        })
    }
}

/// The keys of this run of the program. They are never written down.
#[derive(Debug, Clone, Default)]
pub(crate) struct Keyring(Arc<RwLock<HashMap<ProfileId, Arc<Unlocked>>>>);

impl Keyring {
    pub fn get(&self, id: ProfileId) -> Option<Arc<Unlocked>> {
        let keys = self.0.read().unwrap_or_else(PoisonError::into_inner);
        keys.get(&id).cloned()
    }

    pub fn is_empty(&self) -> bool {
        let keys = self.0.read().unwrap_or_else(PoisonError::into_inner);
        keys.is_empty()
    }

    fn put(&self, id: ProfileId, key: Arc<Unlocked>) {
        let mut keys = self.0.write().unwrap_or_else(PoisonError::into_inner);
        keys.insert(id, key);
    }

    fn drop(&self, id: ProfileId) {
        let mut keys = self.0.write().unwrap_or_else(PoisonError::into_inner);
        keys.remove(&id);
    }
}

/// Everything of a profile that its password hides.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Hidden {
    /// Its name, group and times are those of the row.
    pub card: ProfileCard,
    pub identity: Identity,
    #[serde(default)]
    pub checked: Option<SelfCheck>,
    /// The latest first.
    #[serde(default)]
    pub history: Vec<(ReplacedIdentity, Identity)>,
    #[serde(default)]
    pub accepted_place: Option<String>,
}

/// The open part of a sealed profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealRow {
    pub profile_id: ProfileId,
    pub envelope: Envelope,
    pub generation: u64,
    pub archive_bytes: u64,
    pub open_bytes: u64,
    pub is_open: bool,
    pub sealed_at: i64,
    /// `false` after [`SealsRepo::learn`].
    pub has_hidden: bool,
    /// It has come in a file, and nobody has given its password here yet.
    pub is_new_here: bool,
}

impl SealRow {
    fn written(&self) -> Written {
        Written {
            generation: self.generation,
            archive_bytes: self.archive_bytes,
            open_bytes: self.open_bytes,
        }
    }
}

/// An archive that lies whole on the disk.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Written {
    pub generation: u64,
    pub archive_bytes: u64,
    pub open_bytes: u64,
}

/// A sealed profile on its way to another computer. It is as closed there as it is here.
#[derive(Debug, Serialize, Deserialize)]
pub struct PackedSeal {
    /// Only what lies in the open.
    pub card: ProfileCard,
    #[serde(with = "in_text::envelope")]
    pub envelope: Envelope,
    pub written: Written,
    sealed_at: i64,
    #[serde(with = "in_text::sealed")]
    hidden: Sealed,
}

/// Bytes as BASE64.
mod in_text {
    use base64::Engine as _;
    use base64::prelude::BASE64_STANDARD;
    use serde::de::Error as _;
    use serde::{Deserialize as _, Deserializer, Serialize as _, Serializer};

    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
        let bytes = BASE64_STANDARD.decode(String::deserialize(from)?);
        bytes.map_err(D::Error::custom)
    }

    pub mod envelope {
        use hp_crypto::envelope::Envelope;

        use super::*;

        pub fn serialize<S: Serializer>(envelope: &Envelope, into: S) -> Result<S::Ok, S::Error> {
            BASE64_STANDARD.encode(envelope.to_bytes()).serialize(into)
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Envelope, D::Error> {
            let envelope = Envelope::from_bytes(&read(from)?);
            envelope.ok_or_else(|| D::Error::custom("no envelope"))
        }
    }

    pub mod sealed {
        use hp_crypto::Sealed;

        use super::*;

        pub fn serialize<S: Serializer>(sealed: &Sealed, into: S) -> Result<S::Ok, S::Error> {
            let bytes = [&sealed.nonce[..], &sealed.ciphertext].concat();
            BASE64_STANDARD.encode(bytes).serialize(into)
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Sealed, D::Error> {
            let bytes = read(from)?;
            let parts = bytes.split_first_chunk();
            let (nonce, ciphertext) = parts.ok_or_else(|| D::Error::custom("too short"))?;
            Ok(Sealed {
                nonce: *nonce,
                ciphertext: ciphertext.to_vec(),
            })
        }
    }
}

/// The profiles with a password, as far as the database knows what it hides.
pub(crate) fn ids(conn: &Connection) -> Result<Vec<ProfileId>, StoreError> {
    let sql = "SELECT profile_id FROM profile_seal WHERE length(hidden) > 0";
    let mut statement = conn.prepare_cached(sql)?;
    let ids = statement.query_and_then([], |row| {
        let id: String = row.get(0)?;
        id.parse().map_err(|e| StoreError::bad_row(TABLE, e))
    })?;
    ids.collect()
}

/// In an older `copy` of the database the profile becomes what it is `now`.
pub(crate) fn close_in(
    copy: &Connection,
    now: &Connection,
    id: ProfileId,
) -> Result<(), StoreError> {
    let (row, hidden) = {
        // Both of one moment: the profile may be getting another password.
        let now = now.unchecked_transaction()?;
        (find(&now, id)?, sealed_part(&now, id)?)
    };
    let Some((row, hidden)) = row.zip(hidden) else {
        return Ok(());
    };
    let written = row.written();
    write_sealed(copy, id, &row.envelope, hidden, written, row.sealed_at)?;
    empty_open_part(copy, id)
}

/// The opposite: the password was taken away after the `copy` was made. The profile is there what it
/// is `now`, but for its name and group.
pub(crate) fn open_in(
    copy: &Connection,
    now: &Connection,
    id: ProfileId,
) -> Result<(), StoreError> {
    let keys = Keyring::default();
    let mut hidden = collect(now, &keys, id)?;
    hidden.card.route_id = transfer::bring_way(now, copy, &hidden.card)?;
    let open = profiles::get(copy, &keys, id)?;
    let card = profiles::merged(copy, open, hidden.card.clone())?;
    let moment = card.updated_at;
    lay_open(copy, &keys, &card, &hidden, moment)
}

/// The profile has no password any more: everything goes back into its tables.
fn lay_open(
    conn: &Connection,
    keys: &Keyring,
    card: &ProfileCard,
    hidden: &Hidden,
    now: i64,
) -> Result<(), StoreError> {
    conn.prepare_cached("DELETE FROM profile_seal WHERE profile_id = ?1")?
        .execute([card.id.to_string()])?;
    let place = hidden.accepted_place.as_deref();
    profiles::fill_open_columns(conn, keys, card, place, now)?;
    identities::fill(conn, card.id, hidden, now)
}

/// Of a profile that has a password from now on.
fn empty_open_part(conn: &Connection, id: ProfileId) -> Result<(), StoreError> {
    profiles::empty_open_columns(conn, id)?;
    identities::delete(conn, id)
}

const SELECT: &str = "SELECT profile_id, envelope, generation, archive_bytes, open_bytes, \
     is_open, sealed_at, length(hidden) > 0, at_home IS NOT NULL FROM profile_seal";

/// `None`: the profile has no password.
fn find(conn: &Connection, id: ProfileId) -> Result<Option<SealRow>, StoreError> {
    let sql = format!("{SELECT} WHERE profile_id = ?1");
    let mut statement = conn.prepare_cached(&sql)?;
    let mut rows = statement.query_and_then([id.to_string()], read_row)?;
    rows.next().transpose()
}

fn read_row(row: &Row<'_>) -> Result<SealRow, StoreError> {
    let id: String = row.get(0)?;
    let envelope: Vec<u8> = row.get(1)?;
    let envelope = Envelope::from_bytes(&envelope);
    Ok(SealRow {
        profile_id: id.parse().map_err(|e| StoreError::bad_row(TABLE, e))?,
        envelope: envelope.ok_or_else(|| StoreError::bad_row(TABLE, "envelope"))?,
        generation: row.get(2)?,
        archive_bytes: row.get(3)?,
        open_bytes: row.get(4)?,
        is_open: row.get(5)?,
        sealed_at: row.get(6)?,
        has_hidden: row.get(7)?,
        is_new_here: row.get(8)?,
    })
}

/// The place of the hidden part: it does not open in the row of another profile.
fn place(id: ProfileId) -> String {
    format!("hp-hidden/v1/{id}")
}

fn seal(id: ProfileId, key: &Unlocked, hidden: &Hidden) -> Result<Sealed, StoreError> {
    let text = Zeroizing::new(serde_json::to_vec(hidden)?);
    Ok(key.settings.seal(place(id), &text)?)
}

/// The hidden part as it lies there. `None`: the profile has no password.
fn sealed_part(conn: &Connection, id: ProfileId) -> Result<Option<Sealed>, StoreError> {
    let sealed = conn
        .prepare_cached("SELECT nonce, hidden FROM profile_seal WHERE profile_id = ?1")?
        .query_row([id.to_string()], |row| {
            Ok(Sealed {
                nonce: row.get(0)?,
                ciphertext: row.get(1)?,
            })
        });
    Ok(sealed.optional()?)
}

/// `None`: the profile has no password. Without its key it is an error.
pub(super) fn hidden(
    conn: &Connection,
    keys: &Keyring,
    id: ProfileId,
) -> Result<Option<Hidden>, StoreError> {
    match keys.get(id) {
        Some(key) => hidden_by(conn, &key, id),
        None if sealed_part(conn, id)?.is_some() => Err(StoreError::Locked(id)),
        None => Ok(None),
    }
}

/// The same with the key at hand. Whoever has asked for it may not get it a second time: the profile
/// may be locked at any moment.
pub(super) fn hidden_by(
    conn: &Connection,
    key: &Unlocked,
    id: ProfileId,
) -> Result<Option<Hidden>, StoreError> {
    let sealed = sealed_part(conn, id)?;
    sealed.map(|sealed| reveal(id, key, &sealed)).transpose()
}

fn reveal(id: ProfileId, key: &Unlocked, sealed: &Sealed) -> Result<Hidden, StoreError> {
    let text = key.settings.open(place(id), sealed)?;
    let mut hidden: Hidden = serde_json::from_slice(&text)?;
    // Whoever has made a file may have given it the id of another profile in there.
    hidden.card.id = id;
    Ok(hidden)
}

/// Puts the changed hidden part back.
pub(super) fn hide(
    conn: &Connection,
    keys: &Keyring,
    id: ProfileId,
    hidden: &Hidden,
) -> Result<(), StoreError> {
    let key = keys.get(id).ok_or(StoreError::Locked(id))?;
    hide_with(conn, &key, id, hidden)
}

fn hide_with(
    conn: &Connection,
    key: &Unlocked,
    id: ProfileId,
    hidden: &Hidden,
) -> Result<(), StoreError> {
    let sealed = seal(id, key, hidden)?;
    conn.prepare_cached("UPDATE profile_seal SET nonce = ?2, hidden = ?3 WHERE profile_id = ?1")?
        .execute((id.to_string(), sealed.nonce, sealed.ciphertext))?;
    Ok(())
}

/// The hidden part of a copy with the password of `source`. The copy has a key of its own and no
/// data yet. The open part of its row is there already.
pub(super) fn insert_copy(
    conn: &Connection,
    keys: &Keyring,
    source: ProfileId,
    card: &ProfileCard,
    identity: Identity,
    now: i64,
) -> Result<(), StoreError> {
    let locked = || StoreError::Locked(source);
    let password = keys.get(source).and_then(|key| key.password.clone());
    let password = password.ok_or_else(locked)?;
    let of_source = find(conn, source)?.ok_or_else(locked)?;
    let key = DataKey::random()?;
    let envelope = Envelope::new(of_source.envelope.effort, &password, &key)?;
    let key = Unlocked::new(key, Some(password))?;
    let hidden = Hidden {
        card: card.clone(),
        identity,
        checked: None,
        history: Vec::new(),
        accepted_place: None,
    };
    write_new(
        conn,
        card.id,
        &envelope,
        &key,
        &hidden,
        Written::default(),
        now,
    )?;
    keys.put(card.id, Arc::new(key));
    Ok(())
}

fn write_new(
    conn: &Connection,
    id: ProfileId,
    envelope: &Envelope,
    key: &Unlocked,
    hidden: &Hidden,
    written: Written,
    now: i64,
) -> Result<(), StoreError> {
    write_sealed(conn, id, envelope, seal(id, key, hidden)?, written, now)
}

fn write_sealed(
    conn: &Connection,
    id: ProfileId,
    envelope: &Envelope,
    sealed: Sealed,
    written: Written,
    sealed_at: i64,
) -> Result<(), StoreError> {
    conn.prepare_cached(
        "INSERT INTO profile_seal (profile_id, envelope, nonce, hidden, generation, \
         archive_bytes, open_bytes, sealed_at, is_open) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0) \
         ON CONFLICT(profile_id) DO UPDATE SET envelope = ?2, nonce = ?3, hidden = ?4, \
         generation = ?5, archive_bytes = ?6, open_bytes = ?7, sealed_at = ?8, is_open = 0, \
         left_version = NULL, left_nonce = NULL, left_key = NULL",
    )?
    .execute((
        id.to_string(),
        envelope.to_bytes(),
        sealed.nonce,
        sealed.ciphertext,
        written.generation,
        written.archive_bytes,
        written.open_bytes,
        sealed_at,
    ))?;
    Ok(())
}

/// Everything of a sealed profile that lies in the database, still sealed.
pub(super) fn pack(conn: &Connection, card: &ProfileCard) -> Result<PackedSeal, StoreError> {
    let missing = || StoreError::ProfileNotFound(card.id);
    let row = find(conn, card.id)?.ok_or_else(missing)?;
    Ok(PackedSeal {
        card: card.concealed(),
        written: row.written(),
        envelope: row.envelope,
        sealed_at: row.sealed_at,
        hidden: sealed_part(conn, card.id)?.ok_or_else(missing)?,
    })
}

/// The open part of its row is there already. `at_home`: for [`transfer::at_home_at_last`].
pub(super) fn insert_packed(
    conn: &Connection,
    packed: PackedSeal,
    at_home: &str,
) -> Result<(), StoreError> {
    let PackedSeal {
        card,
        envelope,
        written,
        sealed_at,
        hidden,
    } = packed;
    write_sealed(conn, card.id, &envelope, hidden, written, sealed_at)?;
    conn.prepare_cached("UPDATE profile_seal SET at_home = ?2 WHERE profile_id = ?1")?
        .execute((card.id.to_string(), at_home))?;
    Ok(())
}

#[derive(Debug, Clone)]
pub struct SealsRepo {
    store: Store,
}

impl SealsRepo {
    pub(crate) fn new(store: Store) -> Self {
        Self { store }
    }

    /// One that cannot be read is left out: the others have nothing to do with it.
    pub async fn list(&self) -> Result<Vec<SealRow>, StoreError> {
        let read = |conn: &Connection| {
            let mut statement = conn.prepare_cached(SELECT)?;
            let rows = statement.query_and_then([], read_row)?;
            let readable = rows.filter_map(|row| {
                row.inspect_err(|error| tracing::error!(%error, "a password is unreadable"))
                    .ok()
            });
            Ok(readable.collect())
        };
        self.store.read(read).await
    }

    /// `None`: the profile has no password.
    pub async fn get(&self, id: ProfileId) -> Result<Option<SealRow>, StoreError> {
        self.store.read(move |conn| find(conn, id)).await
    }

    /// The key of the profile, if its password has been given.
    #[must_use]
    pub fn key(&self, id: ProfileId) -> Option<Arc<Unlocked>> {
        self.store.keys().get(id)
    }

    /// From now on the profile is like any other.
    pub fn unlock(&self, id: ProfileId, key: Arc<Unlocked>) {
        self.store.keys().put(id, key);
    }

    pub fn lock(&self, id: ProfileId) {
        self.store.keys().drop(id);
    }

    /// What the archive carries besides the files: with it the profile can be made again when
    /// there is no database.
    pub async fn settings(&self, id: ProfileId) -> Result<Zeroizing<Vec<u8>>, StoreError> {
        let keys = self.store.keys().clone();
        self.store
            .read(move |conn| {
                let hidden = match hidden(conn, &keys, id)? {
                    Some(hidden) => hidden,
                    None => collect(conn, &keys, id)?,
                };
                Ok(Zeroizing::new(serde_json::to_vec(&hidden)?))
            })
            .await
    }

    /// An archive tells what password the profile has. What that hides is in there too, for
    /// [`Self::complete`]; it is newer than what the tables know.
    pub async fn learn(
        &self,
        id: ProfileId,
        envelope: Envelope,
        written: Written,
        sealed_at: i64,
    ) -> Result<(), StoreError> {
        self.store
            .write(move |conn| {
                if !profiles::exists(conn, "profile", id.to_string())? {
                    return Ok(());
                }
                let nothing = Sealed {
                    nonce: Default::default(),
                    ciphertext: Vec::new(),
                };
                write_sealed(conn, id, &envelope, nothing, written, sealed_at)?;
                empty_open_part(conn, id)?;
                agents::hide(conn, id)
            })
            .await?;
        self.store.wipe_journal().await
    }

    /// Somebody has given the password for the first time since the profile is here. `settings`:
    /// what an archive has carried, if the row does not have it.
    pub async fn complete(
        &self,
        id: ProfileId,
        key: Arc<Unlocked>,
        settings: Option<Zeroizing<Vec<u8>>>,
    ) -> Result<(), StoreError> {
        self.store
            .write(move |conn| {
                let missing = || StoreError::ProfileNotFound(id);
                let mut hidden = match settings {
                    Some(settings) => serde_json::from_slice(&settings)?,
                    None => reveal(id, &key, &sealed_part(conn, id)?.ok_or_else(missing)?)?,
                };
                let at_home: Option<String> = conn
                    .prepare_cached("SELECT at_home FROM profile_seal WHERE profile_id = ?1")?
                    .query_row([id.to_string()], |row| row.get(0))?;
                if let Some(here) = at_home {
                    hidden = transfer::at_home_at_last(hidden, &here)?;
                }
                hide_with(conn, &key, id, &hidden)?;
                conn.prepare_cached(
                    "UPDATE profile_seal SET at_home = NULL WHERE profile_id = ?1",
                )?
                .execute([id.to_string()])?;
                Ok(())
            })
            .await?;
        self.store.hide_in_copies();
        Ok(())
    }

    /// Before the first byte is unpacked. `vault`: keeps the key until the profile is sealed
    /// again, so that a crash of the program leaves nothing open for good.
    pub async fn opens(
        &self,
        id: ProfileId,
        vault: Option<Arc<VaultKey>>,
    ) -> Result<(), StoreError> {
        let keys = self.store.keys().clone();
        self.store
            .write(move |conn| {
                let key = keys.get(id).ok_or(StoreError::Locked(id))?;
                let left = vault.map(|vault| {
                    // The number of the key and the key itself.
                    let value = Zeroizing::new([&key.key.id[..], key.key.expose()].concat());
                    vault.wrap(open_key(&id.to_string()), &value)
                });
                let (version, left) = left.transpose()?.unzip();
                let (nonce, key) = left.map(|left| (left.nonce, left.ciphertext)).unzip();
                conn.prepare_cached(
                    "UPDATE profile_seal SET is_open = 1, left_version = ?2, left_nonce = ?3, \
                     left_key = ?4 WHERE profile_id = ?1",
                )?
                .execute((id.to_string(), version, nonce, key))?;
                Ok(())
            })
            .await
    }

    /// The key a crash has left for the open data of the profile.
    pub async fn left_key(
        &self,
        id: ProfileId,
        vault: Arc<VaultKey>,
    ) -> Result<Option<DataKey>, StoreError> {
        self.store
            .read(move |conn| {
                let sql = "SELECT left_version, left_nonce, left_key FROM profile_seal \
                           WHERE profile_id = ?1 AND left_key IS NOT NULL";
                let left = conn
                    .prepare_cached(sql)?
                    .query_row([id.to_string()], |row| {
                        let sealed = Sealed {
                            nonce: row.get(1)?,
                            ciphertext: row.get(2)?,
                        };
                        Ok((row.get::<_, i64>(0)?, sealed))
                    })
                    .optional()?;
                let Some((version, sealed)) = left else {
                    return Ok(None);
                };
                let value = vault.unwrap(open_key(&id.to_string()), version, &sealed)?;
                let (number, key) = value.split_at(16.min(value.len()));
                let number = number.try_into();
                Ok(number
                    .ok()
                    .and_then(|number| DataKey::from_bytes(number, key)))
            })
            .await
    }

    /// Nothing of the profile is unpacked any more, and nothing of it has changed.
    pub async fn stays_sealed(&self, id: ProfileId) -> Result<(), StoreError> {
        self.store
            .write(move |conn| {
                conn.prepare_cached(
                    "UPDATE profile_seal SET is_open = 0, left_version = NULL, \
                     left_nonce = NULL, left_key = NULL WHERE profile_id = ?1",
                )?
                .execute([id.to_string()])?;
                Ok(())
            })
            .await?;
        self.store.wipe_journal().await
    }

    /// The new archive counts from now on, and the old one no more.
    pub async fn sealed(&self, id: ProfileId, written: Written) -> Result<(), StoreError> {
        let now = self.store.now_ms();
        self.store
            .write(move |conn| {
                conn.prepare_cached(
                    "UPDATE profile_seal SET generation = ?2, archive_bytes = ?3, \
                     open_bytes = ?4, sealed_at = ?5, is_open = 0, left_version = NULL, \
                     left_nonce = NULL, left_key = NULL WHERE profile_id = ?1",
                )?
                .execute((
                    id.to_string(),
                    written.generation,
                    written.archive_bytes,
                    written.open_bytes,
                    now,
                ))?;
                Ok(())
            })
            .await?;
        self.store.wipe_journal().await
    }

    /// Gives the profile this key: the first one, or another in the place of the one it had.
    /// `written`: the archive that opens with it. The profile stays unlocked.
    pub async fn give_key(
        &self,
        id: ProfileId,
        envelope: Envelope,
        key: Arc<Unlocked>,
        written: Written,
    ) -> Result<(), StoreError> {
        let (now, keys) = (self.store.now_ms(), self.store.keys().clone());
        let new = Arc::clone(&key);
        self.store
            .write(move |conn| {
                let hidden = match hidden(conn, &keys, id)? {
                    Some(hidden) => hidden,
                    None => collect(conn, &keys, id)?,
                };
                write_new(conn, id, &envelope, &new, &hidden, written, now)?;
                empty_open_part(conn, id)?;
                agents::hide(conn, id)
            })
            .await?;
        self.store.keys().put(id, key);
        self.store.hide_in_copies();
        // What lay in the open is not only forgotten but overwritten, in the journal as well.
        self.store.wipe_journal().await
    }

    /// The profile has no password any more: everything it hides goes back into the open.
    pub async fn take_key(&self, id: ProfileId) -> Result<(), StoreError> {
        let (now, keys) = (self.store.now_ms(), self.store.keys().clone());
        self.store
            .write(move |conn| {
                let Some(hidden) = hidden(conn, &keys, id)? else {
                    return Ok(());
                };
                let card = profiles::get(conn, &keys, id)?;
                lay_open(conn, &keys, &card, &hidden, now)
            })
            .await?;
        self.lock(id);
        self.store.wipe_journal().await
    }
}

/// What a profile without a password would hide.
pub(super) fn collect(
    conn: &Connection,
    keys: &Keyring,
    id: ProfileId,
) -> Result<Hidden, StoreError> {
    let (identity, checked, history) = identities::everything(conn, id)?;
    Ok(Hidden {
        card: profiles::get(conn, keys, id)?,
        identity,
        checked,
        history,
        accepted_place: profiles::open_accepted_place(conn, id)?,
    })
}

fn open_key(id: &str) -> Place<'_> {
    Place {
        owner_kind: "profile",
        owner_id: id,
        field: "open_key",
    }
}
