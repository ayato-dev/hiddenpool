//! See [`crate::pipe`].

use std::ffi::OsString;
use std::fs::{self, DirBuilder, Permissions};
use std::io;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::net::{UnixListener, UnixStream};

use super::user;
use crate::PlatformError;
use crate::instance::short_hash;

/// The end of the one who listens and of the one who comes.
pub type ServerEnd = UnixStream;
pub type ClientEnd = UnixStream;

/// The address of a socket has room for so many bytes, the last one a zero.
const ADDRESS: usize = 104;

#[must_use]
pub fn pipe_name(inst: &str, suffix: &str) -> String {
    let file = short_hash(&format!("{inst}-{suffix}")) + ".sock";
    let home = std::env::home_dir().map(|home| home.join("Library/Application Support"));
    home.map(|folder| folder.join("HiddenPool").join("run").join(&file))
        .filter(|path| path.as_os_str().len() < ADDRESS)
        .unwrap_or_else(|| private_folder().join("hiddenpool").join(&file))
        .to_string_lossy()
        .into_owned()
}

/// A folder the system makes for every person, with a short name. Unlike the variable `TMPDIR`
/// it is the same for all programs.
fn private_folder() -> PathBuf {
    let mut buffer = vec![0_u8; 1024];
    // SAFETY: the buffer is writable and its length goes along.
    let length = unsafe {
        libc::confstr(
            libc::_CS_DARWIN_USER_TEMP_DIR,
            buffer.as_mut_ptr().cast(),
            buffer.len(),
        )
    };
    if length == 0 || length > buffer.len() {
        return std::env::temp_dir();
    }
    buffer.truncate(length - 1);
    OsString::from_vec(buffer).into()
}

/// Accepts connections on one name.
#[derive(Debug)]
pub struct PipeServer {
    path: PathBuf,
    listener: UnixListener,
}

impl PipeServer {
    /// Fails if anyone already listens under the name.
    pub fn bind(name: &str) -> Result<Self, PlatformError> {
        let path = PathBuf::from(name);
        make_private(path.parent().unwrap_or(Path::new("/")))?;
        match std::os::unix::net::UnixStream::connect(&path) {
            Ok(_) => return Err(io::Error::from(io::ErrorKind::AddrInUse).into()),
            // Whoever listened here has fallen and left the file behind.
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => fs::remove_file(&path)?,
            Err(_) => {}
        }
        let listener = UnixListener::bind(&path)?;
        fs::set_permissions(&path, Permissions::from_mode(0o600))?;
        tracing::debug!(pipe = name, "a socket is listening");
        Ok(Self { path, listener })
    }

    /// Waits for a client and returns its connection.
    pub async fn accept(&mut self) -> Result<ServerEnd, PlatformError> {
        loop {
            let (stream, _) = self.listener.accept().await?;
            if is_ours(&stream) {
                return Ok(stream);
            }
            tracing::warn!("another user of this computer has knocked at our socket");
        }
    }
}

impl Drop for PipeServer {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Nobody else may even look into the folder, so nobody can put a socket of theirs there.
fn make_private(folder: &Path) -> io::Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)?;
    let found = fs::symlink_metadata(folder)?;
    if !found.is_dir() || found.uid() != user() {
        return Err(io::Error::from(io::ErrorKind::PermissionDenied));
    }
    if found.mode() & 0o077 != 0 {
        fs::set_permissions(folder, Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn is_ours(stream: &UnixStream) -> bool {
    stream.peer_cred().is_ok_and(|peer| peer.uid() == user())
}

#[derive(Debug, Clone, Copy)]
pub struct PipeClient;

impl PipeClient {
    /// `PlatformError::PipeNotFound` when nobody listens. A socket of another user of this
    /// computer is as good as none: nothing is said into it.
    pub async fn connect(name: &str, timeout: Duration) -> Result<ClientEnd, PlatformError> {
        if Path::new(name).as_os_str().as_bytes().len() >= ADDRESS {
            return Err(PlatformError::PipeNotFound);
        }
        let stream = tokio::time::timeout(timeout, UnixStream::connect(name))
            .await
            .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?;
        match stream {
            Ok(stream) if is_ours(&stream) => Ok(stream),
            Ok(_) => {
                tracing::warn!(pipe = name, "another user has taken the name of our socket");
                Err(PlatformError::PipeNotFound)
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                ) =>
            {
                Err(PlatformError::PipeNotFound)
            }
            Err(e) => Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_longest_name_has_room_in_an_address() {
        let suffix = format!("w-{}", "0".repeat(32));
        let name = pipe_name("0123456789abcdef", &suffix);
        assert!(name.len() < ADDRESS, "{name}");
        let private = private_folder()
            .join("hiddenpool")
            .join(Path::new(&name).file_name().unwrap());
        assert!(private.as_os_str().len() < ADDRESS, "{private:?}");
        assert_ne!(name, pipe_name("0123456789abcdef", "ctl"));
    }

    #[tokio::test]
    async fn a_socket_is_for_this_person_only() {
        let folder = tempfile::tempdir().unwrap();
        let place = folder.path().join("run");
        fs::create_dir(&place).unwrap();
        fs::set_permissions(&place, Permissions::from_mode(0o755)).unwrap();
        let path = place.join("ctl.sock");
        let server = PipeServer::bind(path.to_str().unwrap()).unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().mode() & 0o777;
        assert_eq!((mode(&place), mode(&path)), (0o700, 0o600));
        drop(server);
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn a_socket_nobody_listens_at_any_more_is_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("ctl.sock");
        let name = path.to_str().unwrap();
        drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
        assert!(path.exists());
        // A program another test is just starting may hold a copy of it for a moment.
        let mut missing = PipeClient::connect(name, Duration::from_secs(1)).await;
        for _ in 0..100 {
            if missing.is_err() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
            missing = PipeClient::connect(name, Duration::from_secs(1)).await;
        }
        assert!(
            matches!(missing, Err(PlatformError::PipeNotFound)),
            "{missing:?}"
        );
        let _server = PipeServer::bind(name).unwrap();
        PipeClient::connect(name, Duration::from_secs(1))
            .await
            .unwrap();
    }
}
