//! See [`crate::pipe`].

use std::io;
use std::os::windows::io::AsRawHandle as _;
use std::time::{Duration, Instant};

use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};

use super::{SecurityDescriptor, current_user_id};
use crate::PlatformError;

/// The end of the one who listens and of the one who comes.
pub type ServerEnd = NamedPipeServer;
pub type ClientEnd = NamedPipeClient;

/// `ERROR_PIPE_BUSY`: every instance is connected, a new one appears shortly.
const ERROR_PIPE_BUSY: i32 = 231;
const RETRY_PAUSE: Duration = Duration::from_millis(10);

#[must_use]
pub fn pipe_name(inst: &str, suffix: &str) -> String {
    format!(r"\\.\pipe\hiddenpool-{inst}-{suffix}")
}

/// Accepts connections on one pipe name; always keeps a waiting instance so clients never
/// see the name disappear.
#[derive(Debug)]
pub struct PipeServer {
    name: String,
    descriptor: SecurityDescriptor,
    next: NamedPipeServer,
}

impl PipeServer {
    /// Fails if anyone already owns the name, so a squatter is never talked to.
    pub fn bind(name: &str) -> Result<Self, PlatformError> {
        let sid = current_user_id()?;
        let descriptor = SecurityDescriptor::from_sddl(&format!("O:{sid}D:P(A;;GA;;;{sid})"))?;
        let next = create_instance(name, &descriptor, true)?;
        tracing::debug!(pipe = name, "pipe server bound");
        Ok(Self {
            name: name.to_owned(),
            descriptor,
            next,
        })
    }

    /// Waits for a client and returns its connection; a fresh instance is already waiting
    /// when this returns.
    pub async fn accept(&mut self) -> Result<ServerEnd, PlatformError> {
        self.next.connect().await?;
        let fresh = create_instance(&self.name, &self.descriptor, false)?;
        Ok(std::mem::replace(&mut self.next, fresh))
    }
}

fn create_instance(
    name: &str,
    descriptor: &SecurityDescriptor,
    first: bool,
) -> Result<NamedPipeServer, PlatformError> {
    let mut attributes = descriptor.attributes();
    let mut options = ServerOptions::new();
    options
        .first_pipe_instance(first)
        .reject_remote_clients(true);
    // SAFETY: `attributes` points to a valid descriptor that outlives the call, which copies
    // it into the new pipe instance.
    let server = unsafe {
        options
            .create_with_security_attributes_raw(name, std::ptr::from_mut(&mut attributes).cast())
    }?;
    Ok(server)
}

#[derive(Debug, Clone, Copy)]
pub struct PipeClient;

impl PipeClient {
    /// `PlatformError::PipeNotFound` when nobody listens; a busy pipe is retried until the
    /// timeout. A pipe that another user of this computer has made under our name is as good as
    /// none: nothing is said into it.
    pub async fn connect(name: &str, timeout: Duration) -> Result<ClientEnd, PlatformError> {
        let deadline = Instant::now() + timeout;
        loop {
            match ClientOptions::new().open(name) {
                Ok(client) => {
                    let owner = SecurityDescriptor::of_object(client.as_raw_handle())?.owner()?;
                    if owner != current_user_id()? {
                        tracing::warn!(pipe = name, "another user has taken the name of our pipe");
                        return Err(PlatformError::PipeNotFound);
                    }
                    return Ok(client);
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    return Err(PlatformError::PipeNotFound);
                }
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                    if Instant::now() >= deadline {
                        return Err(io::Error::from(io::ErrorKind::TimedOut).into());
                    }
                    tokio::time::sleep(RETRY_PAUSE).await;
                }
                Err(e) => return Err(e.into()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn pipe_is_protected_to_the_current_user_only() {
        let name = pipe_name("0123456789abcd00", "acl");
        let server = PipeServer::bind(&name).unwrap();
        let descriptor = SecurityDescriptor::of_object(server.next.as_raw_handle()).unwrap();
        assert_eq!(descriptor.owner().unwrap(), current_user_id().unwrap());
        // Protected DACL (P) with a single allow ACE for the owner and nothing for anyone else.
        let sddl = descriptor.to_sddl().unwrap();
        let (owner, dacl) = sddl[2..].split_once("D:").unwrap();
        assert!(dacl.starts_with("P(A;;"), "{sddl}");
        assert_eq!(dacl.matches('(').count(), 1, "{sddl}");
        assert!(dacl.ends_with(&format!(";{owner})")), "{sddl}");
    }
}
