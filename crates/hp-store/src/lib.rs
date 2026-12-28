//! SQLite storage: one writer actor, a pool of readers, migrations and one repository per area.

mod backup;
mod error;
mod migrations;
mod open;
mod read_pool;
mod repo;
mod store;
mod vault;
mod writer;

pub use backup::{copies, is_copy, latest_whole, want_back};
pub use error::StoreError;
pub use migrations::{LATEST_SCHEMA, migrations};
pub use open::{APPLICATION_ID, DB_FILE_NAME, database_path, open_database};
pub use repo::agents::{AgentsRepo, KeyMark};
pub use repo::extensions::{ExtensionsRepo, Stored, Version};
pub use repo::identities::IdentitiesRepo;
pub use repo::labels::{GroupsRepo, StagesRepo};
pub use repo::presets::PresetsRepo;
pub use repo::profiles::{Pin, ProfilesRepo};
pub use repo::routes::{NewRoute, RouteEdit, RoutesRepo};
pub use repo::seals::{PackedSeal, SealRow, SealsRepo, Unlocked, Written};
pub use repo::settings::SettingsRepo;
pub use repo::subscriptions::Fetched;
pub use repo::transfer::{
    Known, Luggage, PackedExtension, PackedProfile, PackedRoute, TransferRepo,
};
pub use store::Store;
#[cfg(any(test, feature = "test-support"))]
pub use store::WriterHold;
pub use vault::{Vault, VaultKey, forget_key};
