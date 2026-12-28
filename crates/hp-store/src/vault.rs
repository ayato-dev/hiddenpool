//! The key to the secrets of the database (08 §3). The database keeps the secrets, the system
//! keeps the key, and neither is of use without the other.

use std::sync::Arc;

use hp_crypto::{Key, Sealed};
use hp_domain::Secret;
use hp_domain::command::routes::KeyState;
use hp_platform::keychain::Keychain;
use rusqlite::{Connection, OptionalExtension as _};
use tokio::sync::Mutex;
use zeroize::Zeroizing;

use crate::error::StoreError;
use crate::store::Store;

const CHECK: &[u8] = b"hp-dek-check-v1";
/// Keys are not changed yet.
const FIRST_VERSION: i64 = 1;

/// The key of the secrets and its number.
#[derive(Debug)]
pub struct VaultKey {
    key: Key,
    version: i64,
}

/// Whose secret it is.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Place<'a> {
    pub owner_kind: &'a str,
    pub owner_id: &'a str,
    pub field: &'a str,
}

impl Place<'_> {
    /// A secret does not open in the row of another owner.
    fn bound(&self, version: i64) -> String {
        let Self {
            owner_kind,
            owner_id,
            field,
        } = self;
        format!("hp-secret/v1/{owner_kind}/{owner_id}/{field}/{version}")
    }
}

impl VaultKey {
    /// See [`Key::mark`].
    pub(crate) fn mark(&self, text: &str) -> String {
        self.key.mark(text.as_bytes())
    }

    /// The value for a table of its owner, with the number of the key it is under.
    pub(crate) fn wrap(&self, place: Place<'_>, value: &[u8]) -> Result<(i64, Sealed), StoreError> {
        let sealed = self.key.seal(place.bound(self.version), value)?;
        Ok((self.version, sealed))
    }

    pub(crate) fn unwrap(
        &self,
        place: Place<'_>,
        version: i64,
        sealed: &Sealed,
    ) -> Result<Zeroizing<Vec<u8>>, StoreError> {
        Ok(self.key.open(place.bound(version), sealed)?)
    }

    pub(crate) fn put(
        &self,
        conn: &Connection,
        place: Place<'_>,
        value: &str,
        now: i64,
    ) -> Result<(), StoreError> {
        let sealed = self.key.seal(place.bound(self.version), value.as_bytes())?;
        conn.prepare_cached(
            "INSERT INTO secret VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
             ON CONFLICT DO UPDATE SET key_version = ?4, nonce = ?5, ciphertext = ?6, \
             updated_at = ?7",
        )?
        .execute((
            place.owner_kind,
            place.owner_id,
            place.field,
            self.version,
            sealed.nonce,
            sealed.ciphertext,
            now,
        ))?;
        Ok(())
    }

    /// `None` when nothing is kept there.
    pub(crate) fn take(
        &self,
        conn: &Connection,
        place: Place<'_>,
    ) -> Result<Option<Secret<String>>, StoreError> {
        let mut statement = conn.prepare_cached(
            "SELECT key_version, nonce, ciphertext FROM secret \
             WHERE owner_kind = ?1 AND owner_id = ?2 AND field = ?3",
        )?;
        let row = statement
            .query_row((place.owner_kind, place.owner_id, place.field), |row| {
                let sealed = Sealed {
                    nonce: row.get(1)?,
                    ciphertext: row.get(2)?,
                };
                Ok((row.get::<_, i64>(0)?, sealed))
            })
            .optional()?;
        let Some((version, sealed)) = row else {
            return Ok(None);
        };
        let value = self.key.open(place.bound(version), &sealed)?;
        let text = String::from_utf8(value.to_vec());
        let text = text.map_err(|e| StoreError::bad_row("secret", e.utf8_error()))?;
        Ok(Some(Secret::new(text)))
    }
}

/// Finds the key when somebody needs it. The first secret makes one.
#[derive(Debug, Clone)]
pub struct Vault {
    store: Store,
    keychain: Arc<dyn Keychain>,
    /// Keeps the keys of two data folders apart.
    instance: String,
    kept: Arc<Mutex<Kept>>,
}

/// What the system has answered.
#[derive(Debug, Default)]
struct Kept {
    key: Option<Arc<VaultKey>>,
    is_refused: bool,
}

/// How the names of all the keys begin.
const ENTRIES: &str = "HiddenPool vault-dek-";

fn entry(instance: &str, version: i64) -> String {
    format!("{ENTRIES}{instance}-v{version}")
}

fn read(keychain: &dyn Keychain, entry: &str) -> Result<Option<Key>, StoreError> {
    let bytes = keychain.read(entry)?;
    Ok(bytes.and_then(|bytes| Key::from_bytes(bytes.expose())))
}

fn write(keychain: &dyn Keychain, entry: &str, key: &Key) -> Result<(), StoreError> {
    Ok(keychain.write(entry, &Secret::new(key.expose().to_vec()))?)
}

/// Takes the key of the secrets out of the system, together with the data they belong to.
pub fn forget_key(keychain: &dyn Keychain, instance: &str) -> Result<(), StoreError> {
    Ok(keychain.remove(&entry(instance, FIRST_VERSION))?)
}

impl Vault {
    #[must_use]
    pub fn new(store: Store, keychain: Arc<dyn Keychain>, instance: &str) -> Self {
        Self {
            store,
            keychain,
            instance: instance.to_owned(),
            kept: Arc::default(),
        }
    }

    fn entry(&self, version: i64) -> String {
        entry(&self.instance, version)
    }

    /// The key; a new one when there has never been a secret.
    pub async fn key(&self) -> Result<Arc<VaultKey>, StoreError> {
        let mut kept = self.kept.lock().await;
        if let Some(key) = &kept.key {
            return Ok(Arc::clone(key));
        }
        let key = match self.check_value().await? {
            Some((version, check)) => self.find(version, check).await,
            None => self.make().await,
        };
        kept.is_refused = matches!(key, Err(StoreError::Keychain(_)));
        let key = Arc::new(key?);
        kept.key = Some(Arc::clone(&key));
        Ok(key)
    }

    /// Whether the secrets that are there can be read. Whoever has refused the key is not asked for
    /// it again only because somebody wants to know.
    pub async fn state(&self) -> Result<KeyState, StoreError> {
        {
            let kept = self.kept.lock().await;
            if kept.key.is_some() || self.check_value().await?.is_none() {
                return Ok(KeyState::Known);
            }
            if kept.is_refused {
                return Ok(KeyState::Refused);
            }
        }
        match self.key().await {
            Ok(_) => Ok(KeyState::Known),
            Err(StoreError::VaultKeyMissing) => Ok(KeyState::Lost),
            Err(StoreError::Keychain(_)) => Ok(KeyState::Refused),
            Err(error) => Err(error),
        }
    }

    /// Forgets every secret, for when the key is gone. What had one asks for it again.
    pub async fn reset(&self) -> Result<(), StoreError> {
        let mut kept = self.kept.lock().await;
        let version = self.check_value().await?.map(|(version, _)| version);
        self.store
            .write(|conn| {
                conn.execute_batch("DELETE FROM secret; DELETE FROM vault_meta;")?;
                Ok(())
            })
            .await?;
        *kept = Kept::default();
        if let Some(version) = version {
            let (keychain, entry) = (Arc::clone(&self.keychain), self.entry(version));
            blocking(move || Ok(keychain.remove(&entry)?)).await?;
        }
        Ok(())
    }

    async fn check_value(&self) -> Result<Option<(i64, Sealed)>, StoreError> {
        let read = |conn: &Connection| {
            let sql = "SELECT key_version, check_nonce, check_ciphertext FROM vault_meta";
            let row = conn.query_row(sql, [], |row| {
                let sealed = Sealed {
                    nonce: row.get(1)?,
                    ciphertext: row.get(2)?,
                };
                Ok((row.get(0)?, sealed))
            });
            Ok(row.optional()?)
        };
        self.store.read(read).await
    }

    async fn find(&self, version: i64, check: Sealed) -> Result<VaultKey, StoreError> {
        let (keychain, own) = (Arc::clone(&self.keychain), self.entry(version));
        blocking(move || {
            // Under our name there may be the key of another database.
            let opens = |key: &Key| key.open(check_place(version), &check).is_ok();
            let kept = read(&*keychain, &own)?;
            let is_vacant = kept.is_none();
            if let Some(key) = kept.filter(opens) {
                return Ok(VaultKey { key, version });
            }
            // The folder has moved since, or its drive has got another letter.
            for before in keychain.names(ENTRIES)? {
                let Some(key) = read(&*keychain, &before)?.filter(opens) else {
                    continue;
                };
                // The folder may have been copied, and whoever deletes the other one takes its key
                // along.
                if is_vacant && let Err(error) = write(&*keychain, &own, &key) {
                    tracing::warn!(%error, "the key stays under the name it had before");
                }
                return Ok(VaultKey { key, version });
            }
            Err(StoreError::VaultKeyMissing)
        })
        .await
    }

    async fn make(&self) -> Result<VaultKey, StoreError> {
        let version = FIRST_VERSION;
        let (keychain, entry) = (Arc::clone(&self.keychain), self.entry(version));
        let key = blocking(move || {
            // Copies of this database may have secrets under it.
            if let Some(key) = read(&*keychain, &entry)? {
                return Ok(key);
            }
            let key = Key::random()?;
            write(&*keychain, &entry, &key)?;
            // A keychain that lost the key silently would lose every password later.
            if read(&*keychain, &entry)?.is_none_or(|kept| kept.expose() != key.expose()) {
                return Err(StoreError::VaultKeyMissing);
            }
            Ok(key)
        })
        .await?;
        let check = key.seal(check_place(version), CHECK)?;
        let now = self.store.now_ms();
        self.store
            .write(move |conn| {
                conn.execute(
                    "INSERT INTO vault_meta VALUES (1, 'os_keychain', ?1, ?2, ?3, ?4)",
                    (version, check.nonce, check.ciphertext, now),
                )?;
                Ok(())
            })
            .await?;
        Ok(VaultKey { key, version })
    }
}

fn check_place(version: i64) -> String {
    format!("hp-dek-check/v1/{version}")
}

/// The keychain may ask the system for a while.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, StoreError> + Send + 'static,
) -> Result<T, StoreError> {
    let done = tokio::task::spawn_blocking(work).await;
    done.map_err(|e| StoreError::Task(e.to_string()))?
}
