//! The application core: the command bus pipeline, operations and the settings service.

mod bus;
#[cfg(windows)]
pub mod control_server;
mod error;
mod operations;
mod request_cache;
pub mod settings;

pub use bus::TestHooks;
pub use bus::{Core, CoreDeps, ShutdownSignal};
#[cfg(feature = "test-support")]
#[cfg(windows)]
pub use control_server::{ActivateHandler, ControlServer};
pub use error::CoreError;
pub use operations::{OperationRegistry, WaitError};
pub use request_cache::{CacheKey, RequestCache};
pub use settings::{FileSettingsLoad, SettingsService, load_file_settings, save_file_settings};
