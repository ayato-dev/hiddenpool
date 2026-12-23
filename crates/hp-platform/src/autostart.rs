//! Starting programs when the person signs in.

use crate::PlatformError;
use crate::sys::system::autostart as sys;

/// Whether exactly this command, a program with its arguments, is stored under `name`.
pub fn is_on(name: &str, command: &[String]) -> Result<bool, PlatformError> {
    sys::is_on(name, command)
}

pub fn turn_on(name: &str, command: &[String]) -> Result<(), PlatformError> {
    sys::turn_on(name, command)
}

/// Turning off what is not there is fine.
pub fn turn_off(name: &str) -> Result<(), PlatformError> {
    sys::turn_off(name)
}
