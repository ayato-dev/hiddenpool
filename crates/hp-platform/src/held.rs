//! Files a program keeps for itself for as long as it runs.
#![cfg_attr(
    target_os = "macos",
    allow(
        unsafe_code,
        reason = "the standard library does not ask about such locks"
    )
)]

use std::fs::File;
use std::io;
use std::path::Path;

/// Whether the error tells that another program holds the file: the standard library has no kind
/// for what Windows says then.
#[must_use]
pub fn tells_of_holder(error: &io::Error) -> bool {
    /// `ERROR_SHARING_VIOLATION` and `ERROR_LOCK_VIOLATION`.
    const HELD: [i32; 2] = [32, 33];
    cfg!(windows)
        && error
            .raw_os_error()
            .is_some_and(|code| HELD.contains(&code))
}

/// Whether another program holds the file.
#[cfg(windows)]
#[must_use]
pub fn is_held(path: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt as _;
    let opened = File::options().read(true).share_mode(0).open(path);
    opened.is_err_and(|error| tells_of_holder(&error))
}

/// Whether another program holds the file.
#[cfg(target_os = "macos")]
#[must_use]
pub fn is_held(path: &Path) -> bool {
    holder(path).is_some()
}

/// Whether a program has something in the folder open. Windows does not let the folder go then, and
/// refuses even the name it has. A Mac takes it away all the same.
#[must_use]
pub fn is_in_use(folder: &Path) -> bool {
    cfg!(windows)
        && std::fs::rename(folder, folder)
            .is_err_and(|error| error.kind() == io::ErrorKind::PermissionDenied)
}

/// The process that holds the file. Windows does not tell it.
#[cfg(windows)]
#[must_use]
pub fn holder(_path: &Path) -> Option<u32> {
    None
}

/// The process that holds the file.
#[cfg(target_os = "macos")]
#[must_use]
pub fn holder(path: &Path) -> Option<u32> {
    use std::os::fd::AsRawFd as _;
    let file = File::open(path).ok()?;
    let mut lock = libc::flock {
        l_start: 0,
        l_len: 0,
        l_pid: 0,
        l_type: libc::F_WRLCK,
        // Of the whole file.
        l_whence: 0,
    };
    // SAFETY: the file is open, and the structure is writable and belongs to this question.
    let asked = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &raw mut lock) };
    let is_held = asked == 0 && lock.l_type != libc::F_UNLCK;
    u32::try_from(lock.l_pid).ok().filter(|_| is_held)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_nobody_holds_is_free() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("lock");
        assert!(!is_held(&path));
        let ours = File::create(&path).unwrap();
        // A lock of our own is not that of another program; Windows does not make the
        // difference.
        assert_eq!(is_held(&path), cfg!(windows));
        drop(ours);
        assert!(!is_held(&path));
    }

    #[test]
    fn only_windows_tells_of_a_holder_by_these_numbers() {
        for code in [32, 33] {
            let error = io::Error::from_raw_os_error(code);
            assert_eq!(tells_of_holder(&error), cfg!(windows));
        }
        let no_access = io::Error::from(io::ErrorKind::PermissionDenied);
        assert!(!tells_of_holder(&no_access));
    }

    #[test]
    fn a_folder_is_in_use_while_a_file_in_it_is_open() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("downloads");
        assert!(!is_in_use(&folder));
        std::fs::create_dir(&folder).unwrap();
        let letter = folder.join("letter.txt");
        let open = File::create(&letter).unwrap();
        assert_eq!(is_in_use(&folder), cfg!(windows));
        drop(open);
        assert!(!is_in_use(&folder));
        assert!(letter.exists());
    }

    /// Perl is a part of every Mac and can hold a file as Firefox does.
    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn a_file_of_another_program_is_held() {
        use crate::process::{SpawnSpec, spawn};
        use tokio::io::AsyncReadExt as _;

        const HOLDS: &str = "use Fcntl; open(my $f, '+<', $ARGV[0]) or die; \
             my $lock = pack('q q l s s', 0, 0, 0, F_WRLCK, 0); \
             fcntl($f, F_SETLK, $lock) or die; \
             syswrite(STDOUT, 'held'); sleep 30;";
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("lock");
        File::create(&path).unwrap();
        let spec = SpawnSpec {
            program: "/usr/bin/perl".into(),
            args: vec!["-e".into(), HOLDS.into(), path.clone().into()],
            env: Vec::new(),
        };
        let mut other = spawn(spec, false).await.unwrap();
        let mut word = [0; 4];
        other.output.read_exact(&mut word).await.unwrap();
        assert_eq!(&word, b"held");
        assert_eq!(holder(&path), Some(other.process.identity().pid));
        other.job.terminate().unwrap();
        other.process.exited().await.unwrap();
        assert!(!is_held(&path));
    }
}
