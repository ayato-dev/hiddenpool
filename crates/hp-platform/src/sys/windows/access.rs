//! See [`crate::private`].

use std::collections::BTreeSet;
use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::AsRawHandle as _;
use std::path::Path;

use ::windows::Win32::Foundation::HANDLE;
use ::windows::Win32::Storage::FileSystem::{
    BusType1394, BusTypeUsb, GetDriveTypeW, GetVolumeInformationW,
    GetVolumeNameForVolumeMountPointW, GetVolumePathNameW,
};
use ::windows::Win32::System::IO::DeviceIoControl;
use ::windows::Win32::System::Ioctl::{
    IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_QUERY,
};
use ::windows::core::PCWSTR;

use super::{SecurityDescriptor, current_user_id, os_error, wide_os};
use crate::PlatformError;

/// `DRIVE_FIXED` from `fileapi.h`.
const DRIVE_FIXED: u32 = 3;
/// From `winnt.h`.
const FILE_PERSISTENT_ACLS: u32 = 8;

pub fn is_private(folder: &Path) -> Result<bool, PlatformError> {
    Ok(named_in(&SecurityDescriptor::of_folder(folder)?)? == named_in(&for_this_person()?)?)
}

pub fn make_private(folder: &Path) -> Result<(), PlatformError> {
    let volume = volume_of(folder)?;
    // Whatever does not tell how it is built in stays here.
    if !keeps_rights(&volume)? || travels(&volume).unwrap_or(false) {
        return Ok(());
    }
    for_this_person()?.give_to(folder)
}

/// The rights every folder in the home of the person has. The browsers run with these.
fn for_this_person() -> Result<SecurityDescriptor, PlatformError> {
    let sid = current_user_id()?;
    SecurityDescriptor::from_sddl(&format!(
        "O:{sid}D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{sid})"
    ))
}

/// The owner and everybody with rights of their own. An owner can give rights at any time.
fn named_in(descriptor: &SecurityDescriptor) -> Result<BTreeSet<String>, PlatformError> {
    let sddl = descriptor.to_sddl()?;
    let (owner, rights) = sddl.split_once("D:").unwrap_or((&sddl, ""));
    let owner = owner.trim_start_matches("O:");
    // `P(A;OICI;FA;;;SY)`: whom an entry is about stands at its end.
    let entries = rights.split(['(', ')']).filter(|part| part.contains(';'));
    let named = entries.filter_map(|entry| entry.rsplit(';').next());
    Ok(named.chain([owner]).map(str::to_owned).collect())
}

/// The root of the volume the path is on, with a zero at its end.
fn volume_of(path: &Path) -> Result<Vec<u16>, PlatformError> {
    // As long as the longest path there is.
    let mut volume = vec![0; 32768];
    let path = wide_os(path.as_os_str());
    // SAFETY: the path is NUL-terminated, and the buffer comes with its length.
    unsafe { GetVolumePathNameW(PCWSTR(path.as_ptr()), &mut volume) }
        .map_err(|e| os_error("GetVolumePathNameW", &e))?;
    Ok(volume)
}

/// Sticks and cards as a rule do not.
fn keeps_rights(volume: &[u16]) -> Result<bool, PlatformError> {
    let mut flags = 0;
    // SAFETY: the path is NUL-terminated, and `flags` is writable.
    unsafe {
        GetVolumeInformationW(
            PCWSTR(volume.as_ptr()),
            None,
            None,
            None,
            Some(&raw mut flags),
            None,
        )
    }
    .map_err(|e| os_error("GetVolumeInformationW", &e))?;
    Ok(flags & FILE_PERSISTENT_ACLS != 0)
}

/// Whether the volume is on a drive that people take along: a stick, a card or a disk on a cable.
fn travels(volume: &[u16]) -> Result<bool, PlatformError> {
    // SAFETY: the path is NUL-terminated.
    if unsafe { GetDriveTypeW(PCWSTR(volume.as_ptr())) } != DRIVE_FIXED {
        return Ok(true);
    }
    // `\\?\Volume{GUID}\` and the zero after it.
    let mut name = [0; 50];
    // SAFETY: the path is NUL-terminated, and the buffer comes with its length.
    unsafe { GetVolumeNameForVolumeMountPointW(PCWSTR(volume.as_ptr()), &mut name) }
        .map_err(|e| os_error("GetVolumeNameForVolumeMountPointW", &e))?;
    let name = String::from_utf16_lossy(&name);
    // With the last backslash it would be the folder at the root of the volume. Without any rights the
    // device only tells of itself.
    let device = OpenOptions::new()
        .access_mode(0)
        .open(name.trim_end_matches(['\0', '\\']))?;
    // The usual question about the device itself.
    let question = STORAGE_PROPERTY_QUERY::default();
    let mut answer = STORAGE_DEVICE_DESCRIPTOR::default();
    let mut length = 0;
    let sizes = [size_of_val(&question), size_of_val(&answer)];
    let [asked, told] = sizes.map(|size| u32::try_from(size).unwrap_or(0));
    // SAFETY: both structures outlive the call and come with their sizes. What does not fit into the
    // answer is left out.
    unsafe {
        DeviceIoControl(
            HANDLE(device.as_raw_handle()),
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&raw const question).cast()),
            asked,
            Some((&raw mut answer).cast()),
            told,
            Some(&raw mut length),
            None,
        )
    }
    .map_err(|e| os_error("DeviceIoControl", &e))?;
    Ok([BusTypeUsb, BusType1394].contains(&answer.BusType))
}

/// For tests: as in the root of a second disk.
#[cfg(feature = "test-support")]
pub fn open_to_everybody(folder: &Path) -> Result<(), PlatformError> {
    let sid = current_user_id()?;
    SecurityDescriptor::from_sddl(&format!("O:{sid}D:P(A;OICI;FA;;;WD)"))?.give_to(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folders_of_the_person_need_nothing() {
        let folder = tempfile::tempdir().unwrap();
        assert!(is_private(folder.path()).unwrap());
        let volume = volume_of(folder.path()).unwrap();
        assert!(keeps_rights(&volume).unwrap() && !travels(&volume).unwrap());
    }

    #[test]
    fn whoever_has_rights_or_could_give_them_is_named() {
        let named = |sddl| named_in(&SecurityDescriptor::from_sddl(sddl).unwrap()).unwrap();
        let of = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        let everybody: BTreeSet<String> = of(&["AU", "BA", "SY"]);
        let inherited = "O:SYD:AI(A;OICIID;FA;;;BA)(A;OICIIOID;SDGXGWGR;;;AU)";
        assert_eq!(named(inherited), everybody);
        assert_eq!(named("O:BAD:NO_ACCESS_CONTROL"), of(&["BA"]));
    }
}
