//! SQLite storage: one writer actor, a pool of readers, migrations and the settings repository.

mod error;
mod migrations;
mod open;

pub use error::StoreError;
pub use migrations::{LATEST_SCHEMA, migrations};
pub use open::{APPLICATION_ID, DB_FILE_NAME, database_path, open_database};
