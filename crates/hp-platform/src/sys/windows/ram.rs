//! See [`crate::memory`]. Windows has no disks in memory of its own. A process of ours keeps the
//! files, and the driver WinFsp shows them as a folder.

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, Read as _};
use std::os::windows::ffi::OsStringExt as _;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::AsRawHandle as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ::windows::Win32::Foundation::HANDLE;
use ::windows::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
    GETFINALPATHNAMEBYHANDLE_FLAGS, GetFinalPathNameByHandleW, GetVolumeInformationByHandleW,
};
use ::windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use ::windows::Win32::System::SystemServices::FILE_SUPPORTS_REPARSE_POINTS;
use hp_domain::memory::InMemory;
use sha2::{Digest as _, Sha256};

use super::desktop::run_shown;
pub use super::locked::Locked;
use super::{os_error, winfsp};
use crate::PlatformError;
use crate::digits;
use crate::files::patiently;
use crate::memory::NotCovered;
use crate::os::memory;
use crate::paths::strip_verbatim;
use crate::process::{Process, SpawnSpec, hear, spawn};

/// What the disk of such a process is called, as another one is called NTFS. Its serial number is
/// that of the process.
pub const KIND: &str = "HiddenPool";
/// Older drivers let any program of the computer do more than it may.
const OLDEST_DRIVER: (u16, u16) = (2, 2);
/// So much every folder may have, however little memory there is for others.
pub const ASSURED: usize = 128 * 1024 * 1024;
const APPEARS_IN: Duration = Duration::from_secs(20);
/// Whoever keeps a folder and does not answer for so long never will.
const ANSWERS_IN: Duration = Duration::from_secs(10);
const ENDS_IN: Duration = Duration::from_secs(5);
const LOOK_EVERY: Duration = Duration::from_millis(10);

/// The process that keeps the files of a folder. They stay for as long as anybody has something of
/// them open, and whoever has this value has the folder itself.
#[derive(Debug)]
pub struct Keeper {
    process: Process,
    _folder: File,
}

impl Keeper {
    /// `None`: the files of the folder are on a disk.
    pub async fn over(folder: &Path) -> Option<Self> {
        let place = folder.to_path_buf();
        // The question goes to the process itself.
        let found = tokio::task::spawn_blocking(move || Self::look(&place));
        let found = tokio::time::timeout(ANSWERS_IN, found).await;
        let found = found.inspect_err(|_| tracing::error!("a folder in memory does not answer"));
        found.ok()?.ok()?
    }

    /// The same, for whoever may wait.
    fn look(folder: &Path) -> Option<Self> {
        let folder = open(folder).ok()?;
        let disk = disk_of(&folder).ok()?;
        if disk.kind != KIND {
            return None;
        }
        Some(Self {
            // The disk goes with its process, so this is not another one with the same number.
            process: Process::open(disk.serial)?,
            _folder: folder,
        })
    }

    /// Waits until the files are gone.
    pub async fn gone(&self) {
        if let Err(error) = self.process.exited().await {
            tracing::error!(%error, "nobody knows whether the files are still there");
            std::future::pending::<()>().await;
        }
    }

    /// Whether the files are gone.
    #[must_use]
    pub fn is_gone(&self) -> bool {
        self.process.exit_code().is_some()
    }

    /// Ends the process, and the files are gone.
    pub fn end(&self) -> Result<(), PlatformError> {
        self.process.terminate()
    }
}

/// Of the disk a folder is on.
struct Disk {
    serial: u32,
    flags: u32,
    kind: String,
}

/// Nobody is kept from anything by this.
fn open(folder: &Path) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES.0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(folder)
}

fn disk_of(folder: &File) -> Result<Disk, PlatformError> {
    let (mut serial, mut flags, mut kind) = (0, 0, [0; 32]);
    // SAFETY: the handle is open, and everything is writable.
    unsafe {
        GetVolumeInformationByHandleW(
            HANDLE(folder.as_raw_handle()),
            None,
            Some(&raw mut serial),
            None,
            Some(&raw mut flags),
            Some(&mut kind),
        )
    }
    .map_err(|e| os_error("GetVolumeInformationByHandleW", &e))?;
    let end = kind.iter().position(|unit| *unit == 0);
    let kind = String::from_utf16_lossy(&kind[..end.unwrap_or(kind.len())]);
    Ok(Disk {
        serial,
        flags,
        kind,
    })
}

/// Whether the files of folders in this one can be kept in memory.
#[must_use]
pub fn offer(parent: &Path) -> InMemory {
    let Some(parent) = parent.ancestors().find(|folder| folder.is_dir()) else {
        return InMemory::No;
    };
    let disk = open(parent)
        .map_err(PlatformError::from)
        .and_then(|folder| disk_of(&folder));
    // A memory card, for example, has no folders that lead to another disk.
    if !disk.is_ok_and(|disk| disk.flags & FILE_SUPPORTS_REPARSE_POINTS != 0) {
        return InMemory::No;
    }
    match winfsp::installed() {
        Some(version) if version >= OLDEST_DRIVER => InMemory::Yes,
        Some(_) => InMemory::OldDriver,
        None => InMemory::NeedsDriver,
    }
}

/// Whether a folder that has [`ASSURED`] already should get nothing more: a part of the memory is for
/// everybody else, however many folders there are.
#[must_use]
pub fn is_scarce() -> bool {
    const SPARED: u64 = 16;
    // Nobody is kept from anything because Windows does not tell.
    memory().is_ok_and(|memory| memory.free < memory.whole / SPARED)
}

/// Lays memory over the empty `folder`. The process is `keeper`, and it goes on without us. `None`:
/// this computer has no such folders, see [`offer`].
pub async fn cover(folder: &Path, keeper: SpawnSpec) -> Result<Option<Keeper>, NotCovered> {
    let place = folder.to_path_buf();
    if !blocking(move || make_place(&place)).await?? {
        tracing::info!("a folder stays on the disk");
        return Ok(None);
    }
    let child = spawn(keeper, true).await?;
    // It prints only when something is wrong.
    tokio::spawn(hear(child.output, |line| {
        tracing::warn!(line, "a folder in memory says");
    }));
    let process = Arc::new(child.process);
    let (place, awaited) = (folder.to_path_buf(), Arc::clone(&process));
    let laid = blocking(move || appears(&place, &awaited));
    if let Ok(laid) = tokio::time::timeout(APPEARS_IN, laid).await {
        return Ok(Some(laid??));
    }
    // Whoever still waits for its answer gets one with that.
    process.terminate()?;
    Err(not_laid("it does nothing".to_owned()).into())
}

/// Does what may wait for a disk or for another process.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, PlatformError> {
    let done = tokio::task::spawn_blocking(work).await;
    done.map_err(|error| not_laid(error.to_string()))
}

fn not_laid(message: String) -> PlatformError {
    let call = "the process with the files of a folder";
    PlatformError::Os { call, message }
}

/// Whether there can be memory over the empty `folder`. The driver makes a folder itself, so this one
/// goes then.
fn make_place(folder: &Path) -> Result<bool, NotCovered> {
    if folder.parent().map(offer) != Some(InMemory::Yes) {
        return Ok(false);
    }
    if memory().is_ok_and(|memory| memory.free < ASSURED as u64) {
        return Err(NotCovered::Scarce);
    }
    std::fs::remove_dir(folder).map_err(PlatformError::from)?;
    Ok(true)
}

/// Waits until the `process` has laid its memory over the `folder`, or has ended without that.
fn appears(folder: &Path, process: &Process) -> Result<Keeper, PlatformError> {
    loop {
        // Whatever is there in the meantime is not its own.
        let laid = Keeper::look(folder);
        if let Some(laid) = laid.filter(|laid| laid.process.identity() == process.identity()) {
            return Ok(laid);
        }
        if let Some(code) = process.exit_code() {
            return Err(not_laid(format!("it ended with {code}")));
        }
        std::thread::sleep(LOOK_EVERY);
    }
}

/// Takes the memory away from the `folder` with everything in it, even while programs use it, and
/// the folder too. One that has none is left alone.
pub fn uncover(folder: &Path) -> Result<(), PlatformError> {
    if let Some(keeper) = Keeper::look(folder) {
        keeper.end()?;
        let since = Instant::now();
        while !keeper.is_gone() && since.elapsed() < ENDS_IN {
            std::thread::sleep(LOOK_EVERY);
        }
    }
    // The folder goes with the process. After a power cut it is there and leads nowhere.
    let leads = || std::fs::symlink_metadata(folder).is_ok_and(|it| it.file_type().is_symlink());
    patiently(|| {
        if leads() {
            std::fs::remove_dir(folder)?;
        }
        Ok(())
    })
}

/// Runs the installer of the driver to its end, if its SHA-256 is `sum`. It shows how far it is, and
/// Windows asks the person for the rights of an administrator. Tells whether the computer has to be
/// started again before it works. Somebody who says no there is no error: see [`offer`].
pub fn install_driver(installer: &Path, sum: &str) -> Result<bool, PlatformError> {
    /// `ERROR_INSTALL_USEREXIT`.
    const SAID_NO: u32 = 1602;
    /// `ERROR_SUCCESS_REBOOT_REQUIRED`: files of an older one are in use.
    const AFTER_RESTART: u32 = 3010;
    let refused = |message: String| PlatformError::Os {
        call: "msiexec",
        message,
    };
    // It is about to get all the rights there are: nobody changes it from here on, and only then it
    // is looked at.
    let mut held = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(installer)?;
    let mut whole = Vec::new();
    held.read_to_end(&mut whole)?;
    if digits::hex(&Sha256::digest(&whole)) != sum {
        return Err(refused("this is another file".to_owned()));
    }
    // Another file could take its place on a way that leads through a link. On this way there are
    // none, and none of its folders can go while the file is open.
    let installer = place_of(&held)?;
    let arguments = [
        "/i".into(),
        installer.into(),
        "/passive".into(),
        "/norestart".into(),
    ];
    match run_shown(&system_folder()?.join("msiexec.exe"), &arguments)? {
        0 | SAID_NO => Ok(false),
        AFTER_RESTART => Ok(true),
        code => Err(refused(format!("it ended with {code}"))),
    }
}

/// Where an open file really is.
fn place_of(file: &File) -> Result<PathBuf, PlatformError> {
    let handle = HANDLE(file.as_raw_handle());
    // `VOLUME_NAME_DOS`, which is zero.
    let how = GETFINALPATHNAMEBYHANDLE_FLAGS(FILE_NAME_NORMALIZED.0);
    // SAFETY: the handle is open, and the buffer tells its own length.
    let place = path_from("GetFinalPathNameByHandleW", |buffer| unsafe {
        GetFinalPathNameByHandleW(handle, buffer, how)
    })?;
    Ok(strip_verbatim(&place))
}

/// Where Windows has its own programs. A variable of the environment could say anything.
fn system_folder() -> Result<PathBuf, PlatformError> {
    // SAFETY: the buffer tells its own length.
    path_from("GetSystemDirectoryW", |buffer| unsafe {
        GetSystemDirectoryW(Some(buffer))
    })
}

/// A path a call writes into a buffer, telling how long it is.
fn path_from(
    call: &'static str,
    write: impl Fn(&mut [u16]) -> u32,
) -> Result<PathBuf, PlatformError> {
    /// The longest path there is.
    const LONGEST: usize = 32_768;
    let mut buffer = vec![0; LONGEST];
    match write(&mut buffer) as usize {
        0 => Err(os_error(call, &::windows::core::Error::from_thread())),
        length => Ok(OsString::from_wide(buffer.get(..length).unwrap_or_default()).into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_installer_nobody_knows_is_not_started() {
        let folder = tempfile::tempdir().unwrap();
        let installer = folder.path().join("driver.msi");
        std::fs::write(&installer, "another one").unwrap();
        let refused = install_driver(&installer, &"0".repeat(64)).unwrap_err();
        assert!(refused.to_string().contains("another file"), "{refused}");
        assert!(install_driver(&folder.path().join("none"), "").is_err());
    }

    #[cfg(feature = "test-support")]
    #[test]
    fn an_installer_behind_a_link_is_started_from_where_it_is() {
        use crate::paths::canonical_root;
        use crate::test_support::lead;

        let folder = tempfile::tempdir().unwrap();
        let folder = canonical_root(folder.path(), false).unwrap();
        let [real, link] = ["Программы", "link"].map(|name| folder.join(name));
        std::fs::create_dir(&real).unwrap();
        std::fs::write(real.join("driver.msi"), "x").unwrap();
        lead(&link, &real).unwrap();
        let held = File::open(link.join("driver.msi")).unwrap();
        assert_eq!(place_of(&held).unwrap(), real.join("driver.msi"));
        // The place itself does not change as long as somebody has the file open.
        assert!(std::fs::rename(&real, folder.join("other")).is_err());
        assert!(system_folder().unwrap().join("msiexec.exe").is_file());
    }
}
