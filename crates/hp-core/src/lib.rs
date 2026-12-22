//! The application core: the command bus pipeline, operations and the settings service.

#[cfg(windows)]
mod agents;
mod app_env;
mod bus;
#[cfg(windows)]
mod checks;
#[cfg(windows)]
pub mod control_server;
mod engines;
mod error;
mod extensions;
#[cfg(windows)]
mod network;
mod operations;
#[cfg(windows)]
mod pages;
mod places;
mod profiles;
mod request_cache;
mod routes;
#[cfg(windows)]
mod run_state;
#[cfg(windows)]
mod seal;
mod sessions;
pub mod settings;
mod subscriptions;
mod tools;
#[cfg(windows)]
mod transfer;
mod updates;
mod way_out;

pub use app_env::{AppEnv, crash_reports, forget_autostart};
#[cfg(feature = "test-support")]
pub use bus::TestHooks;
pub use bus::{Core, CoreDeps, ShutdownSignal, quit};
#[cfg(windows)]
pub use control_server::{ActivateHandler, ControlServer};
pub use error::CoreError;
pub use hp_engines::EngineIndex;
pub use operations::{OperationRegistry, WaitError};
pub use profiles::ReadComputer;
pub use request_cache::{CacheKey, RequestCache};
pub use settings::{FileSettingsLoad, SettingsService, load_file_settings, save_file_settings};
pub use updates::{AfterQuit, UpdateSource};
