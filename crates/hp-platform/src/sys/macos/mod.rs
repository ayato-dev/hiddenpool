//! Thin wrappers over the libraries of macOS. All `unsafe` of the workspace lives here and in
//! the same folder for Windows.
#![allow(unsafe_code, reason = "FFI to the OS")]

pub mod access;
pub mod autostart;
pub mod browsers;
pub mod clock;
pub mod computer;
pub mod desktop;
pub mod event_loop;
#[cfg(feature = "test-support")]
pub mod fake_window;
pub mod keychain;
pub mod pipe;
pub mod process;
pub mod ram;
pub mod start;

use std::ffi::CString;
use std::fs::File;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::AsRawFd as _;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;

use system_configuration::core_foundation::number::CFNumber;
use system_configuration::core_foundation::string::CFString;
use system_configuration::dynamic_store::SCDynamicStoreBuilder;

use crate::PlatformError;

/// `folder` must exist.
pub fn free_space(folder: &Path) -> Result<u64, PlatformError> {
    let path = CString::new(folder.as_os_str().as_bytes()).map_err(io::Error::from)?;
    let mut found = MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: the path ends with a zero and outlives the call; `found` is writable.
    if unsafe { libc::statvfs(path.as_ptr(), found.as_mut_ptr()) } != 0 {
        return Err(process::last_error("statvfs"));
    }
    // SAFETY: the system has filled the structure.
    let found = unsafe { found.assume_init() };
    Ok(u64::from(found.f_bavail) * found.f_frsize)
}

/// Gives the disk what the system still has of the file. The disk may keep it in its own memory.
pub fn write_out(file: &File) -> io::Result<()> {
    // SAFETY: the descriptor is open for as long as `file` lives.
    if unsafe { libc::fsync(file.as_raw_fd()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Whether the path is on a drive of another computer. It need not exist yet.
#[must_use]
pub fn drive_is_remote(path: &Path) -> bool {
    drive_flags(path).is_some_and(|flags| flags & libc::MNT_LOCAL.unsigned_abs() == 0)
}

/// See [`crate::paths::StartupProblem::NotMoved`]. `folder` has the program in it.
#[must_use]
pub fn is_not_moved(folder: &Path) -> bool {
    let is_bundle = folder.ends_with("Contents/MacOS");
    let is_read_only =
        || drive_flags(folder).is_some_and(|flags| flags & libc::MNT_RDONLY.unsigned_abs() != 0);
    is_bundle && (folder.iter().any(|part| part == "AppTranslocation") || is_read_only())
}

fn drive_flags(path: &Path) -> Option<u32> {
    let existing = path.ancestors().find(|path| path.exists())?;
    let existing = CString::new(existing.as_os_str().as_bytes()).ok()?;
    let mut found = MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: the path ends with a zero and outlives the call; `found` is writable.
    if unsafe { libc::statfs(existing.as_ptr(), found.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: the system has filled the structure.
    Some(unsafe { found.assume_init() }.f_flags)
}

/// The number of the person this program works for.
pub fn current_user_id() -> Result<String, PlatformError> {
    Ok(user().to_string())
}

pub(crate) fn user() -> libc::uid_t {
    // SAFETY: the call takes nothing and always succeeds.
    unsafe { libc::geteuid() }
}

/// See [`crate::os::system_proxy`].
pub fn system_proxy() -> Result<Option<String>, PlatformError> {
    let proxies = SCDynamicStoreBuilder::new("HiddenPool")
        .build()
        .and_then(|store| store.get_proxies())
        .ok_or_else(|| PlatformError::Os {
            call: "SCDynamicStoreCopyProxies",
            message: "no answer".to_owned(),
        })?;
    let number = |key: &str| {
        let value = proxies.find(CFString::new(key))?;
        value.downcast::<CFNumber>()?.to_i32()
    };
    let entry = |kind: &str, name: &str| {
        let is_on = number(&format!("{kind}Enable")) == Some(1);
        let host = proxies.find(CFString::new(&format!("{kind}Proxy")));
        let host = host.filter(|_| is_on)?.downcast::<CFString>()?.to_string();
        let port = number(&format!("{kind}Port"))?;
        (!host.is_empty()).then(|| format!("{name}={host}:{port}"))
    };
    let entries: Vec<String> = [("HTTPS", "https"), ("HTTP", "http"), ("SOCKS", "socks")]
        .into_iter()
        .filter_map(|(kind, name)| entry(kind, name))
        .collect();
    Ok((!entries.is_empty()).then(|| entries.join(";")))
}

/// See [`crate::files::open_as_many_as_allowed`]. A program from the Dock begins with 256, and
/// every connection of a network process takes two.
pub fn open_as_many_as_allowed() -> io::Result<()> {
    /// `OPEN_MAX`: more is refused, whatever the system names as the limit.
    const MOST: libc::rlim_t = 10_240;
    let limit = open_files()?;
    let allowed = limit.rlim_max.min(MOST);
    if limit.rlim_cur >= allowed {
        return Ok(());
    }
    limit_open_files(libc::rlimit {
        rlim_cur: allowed,
        ..limit
    })
}

/// How many files may be open at once: now, and if somebody asks for it.
fn open_files() -> io::Result<libc::rlimit> {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: the structure is writable and outlives the call.
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(limit)
}

fn limit_open_files(limit: libc::rlimit) -> io::Result<()> {
    // SAFETY: the structure outlives the call; affects this process and its children.
    if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &raw const limit) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// See [`crate::os::for_old_programs`]: on a Mac even the oldest ones read UTF-8.
#[allow(clippy::unnecessary_wraps, reason = "Windows may lack a letter")]
pub fn for_old_programs(text: &str) -> Option<Vec<u8>> {
    Some(text.as_bytes().to_vec())
}

pub mod dumps {
    //! What a crash leaves on the disk (01 §11.3).

    use crate::PlatformError;

    /// Keeps the memory of this process, with keys and secrets, out of core dumps. The crash
    /// reports of the system never have it.
    pub fn no_heap_in_reports() -> Result<(), PlatformError> {
        let none = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: the structure outlives the call; affects this process and its children.
        if unsafe { libc::setrlimit(libc::RLIMIT_CORE, &raw const none) } != 0 {
            return Err(super::process::last_error("setrlimit"));
        }
        Ok(())
    }
}

pub mod msgbox {
    //! A message of the system for errors and questions before any window exists. It needs
    //! neither a window nor an event loop of this program.

    use objc2_core_foundation::{
        CFOptionFlags, CFString, CFUserNotification, kCFUserNotificationCautionAlertLevel,
        kCFUserNotificationDefaultResponse, kCFUserNotificationStopAlertLevel,
    };

    /// Which of the buttons was pressed: the rest of the answer tells about check boxes.
    const BUTTONS: CFOptionFlags = 0b11;

    /// Waits for the person, so no test can run it.
    pub fn error(title: &str, text: &str) {
        show(title, text, None, kCFUserNotificationStopAlertLevel);
    }

    /// Whether the person says yes. `words`: for the buttons, yes and no.
    pub fn ask(title: &str, text: &str, words: [&str; 2]) -> bool {
        show(
            title,
            text,
            Some(words),
            kCFUserNotificationCautionAlertLevel,
        )
    }

    fn show(title: &str, text: &str, words: Option<[&str; 2]>, level: CFOptionFlags) -> bool {
        let [yes, no] = match words {
            Some(words) => words.map(|word| Some(CFString::from_str(word))),
            // The system writes its own "OK".
            None => [None, None],
        };
        let mut answer = 0;
        // SAFETY: every string outlives the call and `answer` is writable.
        let failed = unsafe {
            CFUserNotification::display_alert(
                0.0,
                level,
                None,
                None,
                None,
                Some(&CFString::from_str(title)),
                Some(&CFString::from_str(text)),
                yes.as_deref(),
                no.as_deref(),
                None,
                &raw mut answer,
            )
        };
        failed == 0 && answer & BUTTONS == kCFUserNotificationDefaultResponse
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_files_can_be_open_at_once() {
        // Whoever has started the tests may have been given more already.
        let few = libc::rlimit {
            rlim_cur: 256,
            ..open_files().unwrap()
        };
        limit_open_files(few).unwrap();
        open_as_many_as_allowed().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let open = |number: u32| File::create(dir.path().join(number.to_string()));
        let files: Vec<_> = (0..1000).map(open).collect();
        assert!(files.iter().all(Result::is_ok));
    }

    #[test]
    fn the_drive_of_this_computer_is_near_and_has_room() {
        let folder = std::env::temp_dir();
        assert!(!drive_is_remote(&folder));
        assert!(!drive_is_remote(&folder.join("not").join("there")));
        assert!(free_space(&folder).unwrap() > 0);
        assert!(free_space(&folder.join("not-there")).is_err());
    }

    #[test]
    fn a_program_is_moved_out_of_its_image_first() {
        // The drive of the system itself cannot be written to.
        assert!(is_not_moved(Path::new("/System/Some.app/Contents/MacOS")));
        let hidden = "/private/var/folders/x/AppTranslocation/1/d/HiddenPool.app/Contents/MacOS";
        assert!(is_not_moved(Path::new(hidden)));
        assert!(!is_not_moved(Path::new(
            "/Applications/HiddenPool.app/Contents/MacOS"
        )));
        // A program built from its sources.
        assert!(!is_not_moved(Path::new("/System")));
    }

    #[test]
    fn a_person_has_a_number() {
        assert!(current_user_id().unwrap().parse::<u32>().is_ok());
    }

    #[test]
    fn the_settings_of_the_network_can_be_read() {
        // Whether there is a proxy is up to this computer.
        if let Some(proxy) = system_proxy().unwrap() {
            assert!(proxy.contains('=') && proxy.contains(':'), "{proxy}");
        }
    }
}
