//! Programs that start when the person signs in: values of the user's `Run` key.

use std::ffi::OsStr;

use super::desktop::quoted;
use super::registry::{self, Hive};
use crate::PlatformError;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// What the person has switched off in the Task Manager or in the settings of Windows. The value of
/// the `Run` key stays as it is.
const REFUSALS_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

pub fn is_on(name: &str, command: &[String]) -> Result<bool, PlatformError> {
    let stored = registry::read_string(Hive::CurrentUser, RUN_KEY, name)?;
    Ok(stored.is_some_and(|stored| stored == line(command)) && !is_refused(name)?)
}

/// Such a value begins with 2 or 6 while the program may start, and with 3 or 7 when it may not.
fn is_refused(name: &str) -> Result<bool, PlatformError> {
    let refusal = registry::read_bytes(Hive::CurrentUser, REFUSALS_KEY, name)?;
    let first = refusal.and_then(|bytes| bytes.first().copied());
    Ok(first.is_some_and(|first| first % 2 == 1))
}

pub fn turn_on(name: &str, command: &[String]) -> Result<(), PlatformError> {
    registry::write_string(Hive::CurrentUser, RUN_KEY, name, &line(command))?;
    registry::delete_value(Hive::CurrentUser, REFUSALS_KEY, name)
}

pub fn turn_off(name: &str) -> Result<(), PlatformError> {
    registry::delete_value(Hive::CurrentUser, RUN_KEY, name)?;
    registry::delete_value(Hive::CurrentUser, REFUSALS_KEY, name)
}

/// The program always stands in quotes, as Windows advises for this key.
fn line(command: &[String]) -> String {
    let parts = command.iter().enumerate().map(|(place, part)| {
        if place == 0 {
            format!("\"{part}\"")
        } else {
            quoted(OsStr::new(part))
        }
    });
    parts.collect::<Vec<_>>().join(" ")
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
        // As the Task Manager does it.
        for (first, may_start) in [(3, false), (2, true)] {
            let told = [first, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8];
            registry::write_bytes(Hive::CurrentUser, REFUSALS_KEY, &entry.0, &told).unwrap();
            assert_eq!(is_on(&entry.0, &command).unwrap(), may_start);
        }
        let refused = [3; 12];
        registry::write_bytes(Hive::CurrentUser, REFUSALS_KEY, &entry.0, &refused).unwrap();
        turn_on(&entry.0, &command).unwrap();
        assert!(is_on(&entry.0, &command).unwrap());
        turn_off(&entry.0).unwrap();
        assert!(!is_on(&entry.0, &command).unwrap());
        // Removing what is not there is no error.
        turn_off(&entry.0).unwrap();
    }
}
