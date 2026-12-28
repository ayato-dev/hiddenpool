//! The application core: the command bus pipeline, the services behind it and
//! what they keep running.

mod again;
mod agents;
mod app_env;
mod bus;
mod checks;
pub mod control_server;
mod engines;
mod error;
mod events;
mod extensions;
mod memory;
mod network;
mod operations;
mod pages;
mod places;
mod profiles;
mod routes;
mod run_state;
mod seal;
mod sessions;
pub mod settings;
mod subscriptions;
mod tools;
mod transfer;
mod updates;
mod way_out;

pub use app_env::{
    AppEnv, OPEN, crash_reports, forget_autostart, is_browser_copy, is_crash_report,
};
#[cfg(feature = "test-support")]
pub use bus::TestHooks;
pub use bus::{Core, CoreDeps, ShutdownSignal, quit};
pub use control_server::{ActivateHandler, ControlServer};
pub use error::CoreError;
#[cfg(feature = "test-support")]
pub use hp_engines::Packages;
pub use hp_engines::{ENGINES, EngineIndex, is_download, is_geo_file, is_installation};
pub use operations::{OperationRegistry, WaitError};
pub use profiles::{DrawIcon, ReadComputer};
pub use settings::{FileSettingsLoad, SettingsService, load_file_settings, save_file_settings};
pub use updates::{AfterQuit, NewVersion, UpdateSource, is_version};
