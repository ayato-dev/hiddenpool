//! Programs HiddenPool starts: they get only what they are given, and they can be asked to
//! close, watched and ended with everything they have started (01 §3.2, §3.3).

use std::collections::HashSet;
use std::ffi::OsString;
use std::io::Write as _;
use std::os::windows::io::OwnedHandle;
use std::path::PathBuf;

use hp_domain::Secret;
use serde::{Deserialize, Serialize};
use tokio::net::windows::named_pipe::NamedPipeServer;

use crate::PlatformError;
use crate::pipe::PipeServer;
use crate::sys::windows::process as sys;

pub use sys::{Job, Process, has_window};

/// Names a process for good: an id alone is given to another process later.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub pid: u32,
    /// Steps of 100 ns since 1601.
    pub created: u64,
    pub program: PathBuf,
}

impl Identity {
    /// The process, if it still runs.
    #[must_use]
    pub fn find(&self) -> Option<Process> {
        Process::open(self.pid).filter(|process| process.identity() == self)
    }
}

#[derive(Debug, Clone, Default)]
pub struct SpawnSpec {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// The whole environment; nothing of ours is added.
    pub env: Vec<(OsString, OsString)>,
}

#[derive(Debug, thiserror::Error)]
pub enum SpawnError {
    #[error("the program is not there")]
    NotFound,
    /// Smart App Control, a policy or an antivirus.
    #[error("Windows does not let the program start")]
    Blocked,
    #[error(transparent)]
    Other(#[from] PlatformError),
}

/// A program that has been started, with everything it has started itself.
#[derive(Debug)]
pub struct Child {
    pub process: Process,
    pub job: Job,
    /// What the program prints, both of its outputs together.
    pub output: NamedPipeServer,
}

/// What a browser is spoken to with: it reads commands from its file 3 and writes answers to
/// its file 4, as the libraries of C count them.
#[derive(Debug)]
pub struct Channel {
    pub to: NamedPipeServer,
    pub from: NamedPipeServer,
}

/// Starts a program that is spoken to through a [`Channel`]. It ends together with this one.
pub async fn spawn_with_channel(spec: SpawnSpec) -> Result<(Child, Channel), SpawnError> {
    let name = |end: &str| {
        let id = uuid::Uuid::new_v4().simple();
        format!(r"\\.\pipe\hiddenpool-{end}-{id}")
    };
    let names = [name("to"), name("from")];
    let mut to = PipeServer::bind(&names[0])?;
    let mut from = PipeServer::bind(&names[1])?;
    let child = start(spec, false, Secret::new(Vec::new()), Some(names)).await?;
    // The child has opened its ends already, so this does not wait.
    let channel = Channel {
        to: to.accept().await?,
        from: from.accept().await?,
    };
    Ok((child, channel))
}

/// `outlives_us`: the program goes on when this one ends or crashes. Needs a tokio runtime.
pub async fn spawn(spec: SpawnSpec, outlives_us: bool) -> Result<Child, SpawnError> {
    spawn_with_input(spec, outlives_us, Secret::new(Vec::new())).await
}

/// Like [`spawn`]; the program finds `input` in its standard input. Nobody else can read it,
/// unlike the arguments and the environment.
pub async fn spawn_with_input(
    spec: SpawnSpec,
    outlives_us: bool,
    input: Secret<Vec<u8>>,
) -> Result<Child, SpawnError> {
    start(spec, outlives_us, input, None).await
}

async fn start(
    spec: SpawnSpec,
    outlives_us: bool,
    input: Secret<Vec<u8>>,
    channel: Option<[String; 2]>,
) -> Result<Child, SpawnError> {
    let name = format!(
        r"\\.\pipe\hiddenpool-output-{}",
        uuid::Uuid::new_v4().simple()
    );
    let mut server = PipeServer::bind(&name)?;
    let job = Job::new(!outlives_us)?;
    let starting = tokio::task::spawn_blocking(move || {
        let (reader, mut writer) = std::io::pipe().map_err(PlatformError::from)?;
        let reader = OwnedHandle::from(reader);
        let process = sys::spawn(&spec, &job, &reader, &name, channel.as_ref())?;
        // From now on a write ends when the program does.
        drop(reader);
        // A program that does not want its input is not a failure.
        if let Err(e) = writer.write_all(input.expose()) {
            tracing::debug!(error = %e, "a program did not read its input");
        }
        Ok::<_, SpawnError>((process, job))
    });
    let (process, job) = starting.await.map_err(|e| PlatformError::Os {
        call: "spawn",
        message: e.to_string(),
    })??;
    // The child has opened its end already, so this does not wait.
    let output = server.accept().await?;
    Ok(Child {
        process,
        job,
        output,
    })
}

/// The process and everything it has started, for one that was found again after a crash of
/// HiddenPool and has no job any more.
#[must_use]
pub fn tree(root: &Identity) -> Vec<Process> {
    let Some(root) = root.find() else {
        return Vec::new();
    };
    let parents = sys::parents();
    let mut seen = HashSet::from([root.identity().pid]);
    let mut tree = vec![root];
    let mut next = 0;
    while let Some(parent) = tree.get(next).map(|process| process.identity().clone()) {
        next += 1;
        for (pid, parent_pid) in &parents {
            if *parent_pid != parent.pid || !seen.insert(*pid) {
                continue;
            }
            // A child is younger than its parent; an older one belonged to a process that had
            // the same id before.
            tree.extend(
                Process::open(*pid).filter(|child| child.identity().created >= parent.created),
            );
        }
    }
    tree
}

/// Asks the windows of these processes to close.
pub fn close_windows(pids: &[u32]) {
    sys::close_windows(pids);
}

/// Moves the windows of these processes beside every screen: nobody works in them.
pub fn put_windows_aside(pids: &[u32]) {
    sys::put_windows_aside(pids);
}

/// The environment of this process without the variables `unwanted` tells about.
#[must_use]
pub fn environment_without(unwanted: impl Fn(&str) -> bool) -> Vec<(OsString, OsString)> {
    std::env::vars_os()
        .filter(|(name, _)| !unwanted(&name.to_string_lossy().to_uppercase()))
        .collect()
}
