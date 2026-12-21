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

#[cfg(test)]
mod tests {
    use super::*;

    /// Takes the value away even when the test fails.
    struct Entry(String);

    impl Drop for Entry {
        fn drop(&mut self) {
            let _ = write(&self.0, None);
        }
    }

    #[test]
    fn a_value_is_written_read_and_removed() {
        // A name of its own: the entry of an installed program stays untouched. The command
        // does nothing, should the computer restart in the middle of the test.
        let entry = Entry(format!("HiddenPool test {}", std::process::id()));
        let command = "\"C:\\тест\\none.exe\" --background";
        assert_eq!(read(&entry.0).unwrap(), None);
        write(&entry.0, Some(command)).unwrap();
        assert_eq!(read(&entry.0).unwrap().as_deref(), Some(command));
        write(&entry.0, None).unwrap();
        assert_eq!(read(&entry.0).unwrap(), None);
        // Removing what is not there is no error.
        write(&entry.0, None).unwrap();
    }
}
