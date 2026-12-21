//! Programs that start when the person signs in: values of the user's `Run` key.

use super::registry::{self, Hive};
use crate::PlatformError;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// The command line stored under `name`, if any.
pub fn read(name: &str) -> Result<Option<String>, PlatformError> {
    registry::read_string(Hive::CurrentUser, RUN_KEY, name)
}

/// Stores `command` under `name`; `None` removes the value.
pub fn write(name: &str, command: Option<&str>) -> Result<(), PlatformError> {
    match command {
        Some(command) => registry::write_string(Hive::CurrentUser, RUN_KEY, name, command),
        None => registry::delete_value(Hive::CurrentUser, RUN_KEY, name),
    }
}
