//! Programs that start when the person signs in: a list of properties for `launchd` in
//! `~/Library/LaunchAgents`.

use std::io;
use std::path::{Path, PathBuf};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{
    NSArray, NSData, NSDictionary, NSPropertyListFormat, NSPropertyListMutabilityOptions,
    NSPropertyListSerialization, NSString, ns_string,
};

use crate::PlatformError;

pub fn is_on(name: &str, command: &[String]) -> Result<bool, PlatformError> {
    Ok(read_in(&folder()?, name)?.is_some_and(|stored| stored == command))
}

pub fn turn_on(name: &str, command: &[String]) -> Result<(), PlatformError> {
    write_in(&folder()?, name, Some(command))
}

pub fn turn_off(name: &str) -> Result<(), PlatformError> {
    write_in(&folder()?, name, None)
}

fn folder() -> Result<PathBuf, PlatformError> {
    let home = std::env::home_dir().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    Ok(home.join("Library").join("LaunchAgents"))
}

fn file(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}.plist"))
}

/// The command stored under `name`, if any.
fn read_in(folder: &Path, name: &str) -> Result<Option<Vec<String>>, PlatformError> {
    let bytes = match std::fs::read(file(folder, name)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    Ok(command_of(&bytes))
}

/// `None` for a file that nobody but us could have written so.
fn command_of(bytes: &[u8]) -> Option<Vec<String>> {
    // SAFETY: no place for the format is given.
    let list = unsafe {
        NSPropertyListSerialization::propertyListWithData_options_format_error(
            &NSData::with_bytes(bytes),
            NSPropertyListMutabilityOptions::empty(),
            std::ptr::null_mut(),
        )
    };
    let list = list.ok()?.downcast::<NSDictionary>().ok()?;
    let command = list.objectForKey(ns_string!("ProgramArguments"))?;
    let command = command.downcast::<NSArray>().ok()?;
    command
        .iter()
        .map(|part| Some(part.downcast::<NSString>().ok()?.to_string()))
        .collect()
}

/// `None` removes the entry.
fn write_in(folder: &Path, name: &str, command: Option<&[String]>) -> Result<(), PlatformError> {
    let file = file(folder, name);
    let Some(command) = command else {
        return match std::fs::remove_file(file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        };
    };
    let command: Vec<_> = command
        .iter()
        .map(|part| NSString::from_str(part))
        .collect();
    let command = NSArray::from_retained_slice(&command);
    let list = NSDictionary::<NSString, AnyObject>::from_retained_objects(
        &[
            ns_string!("Label"),
            ns_string!("ProgramArguments"),
            ns_string!("RunAtLoad"),
            // Otherwise it would be slowed down like a service nobody sees.
            ns_string!("ProcessType"),
            ns_string!("LimitLoadToSessionType"),
        ],
        &[
            any(NSString::from_str(name)),
            any(command),
            any(objc2_foundation::NSNumber::new_bool(true)),
            any(NSString::from_str("Interactive")),
            any(NSString::from_str("Aqua")),
        ],
    );
    // SAFETY: the list consists of the kinds of values such lists may have.
    let bytes = unsafe {
        NSPropertyListSerialization::dataWithPropertyList_format_options_error(
            &list,
            NSPropertyListFormat::XMLFormat_v1_0,
            0,
        )
    };
    let bytes = bytes.map_err(|error| PlatformError::Os {
        call: "NSPropertyListSerialization",
        message: error.localizedDescription().to_string(),
    })?;
    std::fs::create_dir_all(folder)?;
    std::fs::write(file, bytes.to_vec())?;
    Ok(())
}

fn any<T: objc2::Message + AsRef<AnyObject>>(value: Retained<T>) -> Retained<AnyObject> {
    // SAFETY: every object of this language is one of these.
    unsafe { Retained::cast_unchecked(value) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_written_read_and_removed() {
        // A folder of its own: the system tells the person about every file in the real one.
        let folder = tempfile::tempdir().unwrap();
        let agents = folder.path().join("LaunchAgents");
        let command = ["/тест & <b>/none", "--background"].map(str::to_owned);
        assert_eq!(read_in(&agents, "HiddenPool").unwrap(), None);
        write_in(&agents, "HiddenPool", Some(&command)).unwrap();
        let read = read_in(&agents, "HiddenPool").unwrap();
        assert_eq!(read.as_deref(), Some(&command[..]));
        write_in(&agents, "HiddenPool", None).unwrap();
        assert_eq!(read_in(&agents, "HiddenPool").unwrap(), None);
        // Removing what is not there is no error.
        write_in(&agents, "HiddenPool", None).unwrap();
        std::fs::write(file(&agents, "HiddenPool"), "not a list").unwrap();
        assert_eq!(read_in(&agents, "HiddenPool").unwrap(), None);
    }
}
