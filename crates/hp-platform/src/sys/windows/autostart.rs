//! Programs that start when the person signs in: values of the user's `Run` key.

use std::ffi::OsStr;

use super::desktop::quoted;
use super::registry::{self, Hive};
use crate::PlatformError;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub fn is_on(name: &str, command: &[String]) -> Result<bool, PlatformError> {
    let stored = registry::read_string(Hive::CurrentUser, RUN_KEY, name)?;
    Ok(stored.is_some_and(|stored| stored == line(command)))
}

pub fn turn_on(name: &str, command: &[String]) -> Result<(), PlatformError> {
    registry::write_string(Hive::CurrentUser, RUN_KEY, name, &line(command))
}

pub fn turn_off(name: &str) -> Result<(), PlatformError> {
    registry::delete_value(Hive::CurrentUser, RUN_KEY, name)
}

/// The program always stands in quotes, as Windows advises for this key.
fn line(command: &[String]) -> String {
    let mut line = String::new();
    for (place, part) in command.iter().enumerate() {
        if place == 0 {
            line.push_str(&format!("\"{part}\""));
        } else {
            line.push(' ');
            line.push_str(&quoted(OsStr::new(part)));
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Takes the value away even when the test fails.
    struct Entry(String);

    impl Drop for Entry {
        fn drop(&mut self) {
            let _ = turn_off(&self.0);
        }
    }

    #[test]
    fn a_value_is_written_read_and_removed() {
        // A name of its own: the entry of an installed program stays untouched. The command
        // does nothing, should the computer restart in the middle of the test.
        let entry = Entry(format!("HiddenPool test {}", std::process::id()));
        let command = [r"C:\тест\none.exe", "--background"].map(str::to_owned);
        assert_eq!(line(&command), "\"C:\\тест\\none.exe\" --background");
        assert!(!is_on(&entry.0, &command).unwrap());
        turn_on(&entry.0, &command).unwrap();
        assert!(is_on(&entry.0, &command).unwrap());
        assert!(!is_on(&entry.0, &command[..1]).unwrap());
        turn_off(&entry.0).unwrap();
        assert!(!is_on(&entry.0, &command).unwrap());
        // Removing what is not there is no error.
        turn_off(&entry.0).unwrap();
    }
}
