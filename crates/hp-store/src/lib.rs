//! SQLite storage: one writer actor, a pool of readers, migrations and one repository per area.

mod error;
mod migrations;
mod open;
mod read_pool;
mod repo;
mod store;
mod vault;
mod writer;

pub use error::StoreError;
pub use migrations::{LATEST_SCHEMA, migrations};
pub use open::{APPLICATION_ID, DB_FILE_NAME, database_path, open_database};
pub use repo::agents::{AgentsRepo, KeyMark};
pub use repo::extensions::{ExtensionsRepo, Stored, Version};
pub use repo::identities::IdentitiesRepo;
pub use repo::labels::{GroupsRepo, StagesRepo};
pub use repo::profiles::ProfilesRepo;
pub use repo::routes::{NewRoute, RouteEdit, RoutesRepo};
pub use repo::seals::{SealRow, SealsRepo, Unlocked, Written};
pub use repo::settings::SettingsRepo;
pub use repo::subscriptions::Fetched;
#[cfg(any(test, feature = "test-support"))]
pub use store::WriterHold;
pub use store::{Store, StoreEvent};
pub use vault::{Vault, VaultKey};
