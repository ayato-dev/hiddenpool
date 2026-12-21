//! Starting programs when the person signs in. Other systems get it with stage 2.

use crate::PlatformError;

/// The command line stored under `name`, if any.
pub fn read(name: &str) -> Result<Option<String>, PlatformError> {
    #[cfg(windows)]
    {
        crate::sys::windows::autostart::read(name)
    }
    #[cfg(not(windows))]
    {
        let _ = name;
        Ok(None)
    }
}

/// Stores `command` under `name`; `None` removes the entry.
pub fn write(name: &str, command: Option<&str>) -> Result<(), PlatformError> {
    #[cfg(windows)]
    {
        crate::sys::windows::autostart::write(name, command)
    }
    #[cfg(not(windows))]
    {
        let _ = (name, command);
        Err(PlatformError::Unsupported)
    }
}
