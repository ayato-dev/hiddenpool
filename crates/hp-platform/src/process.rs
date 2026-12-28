//! Programs HiddenPool starts: they get only what they are given, and they can be asked to
//! close, watched and ended with everything they have started (01 §3.2, §3.3).

use std::collections::HashSet;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hp_domain::Secret;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt as _, AsyncRead, AsyncReadExt as _, BufReader};

use crate::PlatformError;
use crate::paths::{canonical_root, starts_with_ignore_case};
use crate::pipe::ServerEnd;
use crate::sys::system::{browsers, process as sys, start};

pub use browsers::{close_windows, owners_of_windows, put_windows_aside};
pub use sys::{Job, Process};

/// How often a process is looked at whose end the system does not tell by itself.
pub(crate) const NOW_AND_THEN: Duration = Duration::from_millis(500);

/// Names a process for good: an id alone is given to another process later.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub pid: u32,
    /// When it was created, as the system counts: on Windows in steps of 100 ns since 1601, on a
    /// Mac in microseconds since 1970.
    pub created: u64,
    pub program: PathBuf,
}

impl Identity {
    /// The process, if it still runs.
    #[must_use]
    pub fn find(&self) -> Option<Process> {
        // The program may be another one by now: a process can go on as one. Its beginning stays.
        Process::open(self.pid).filter(|process| process.identity().created == self.created)
    }

    /// Whether the process is a part of the program that has started it, as the helpers of a browser
    /// are: they lie in one folder. Windows counts whatever a person opens from a browser among its
    /// processes too. A Mac starts that by itself, and keeps the helpers in folders of their own.
    #[must_use]
    pub fn is_part_of(&self, main: &Self) -> bool {
        let folder = main.program.parent();
        cfg!(target_os = "macos")
            || folder.is_some_and(|folder| starts_with_ignore_case(&self.program, folder))
    }
}

#[derive(Debug, Clone, Default)]
pub struct SpawnSpec {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// The whole environment; nothing of ours is added.
    pub env: Vec<(OsString, OsString)>,
}

impl SpawnSpec {
    /// The system reads a text up to its first zero. What stands behind it would be lost without
    /// a word, and that may be what keeps a browser on its proxy.
    fn check(&self) -> Result<(), SpawnError> {
        let env = self.env.iter().flat_map(|(name, value)| [name, value]);
        let is_whole = |text: &OsString| !text.as_encoded_bytes().contains(&0);
        if self.args.iter().chain(env).all(is_whole) {
            return Ok(());
        }
        let problem = io::Error::new(io::ErrorKind::InvalidInput, "a text with a zero in it");
        Err(PlatformError::from(problem).into())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SpawnError {
    #[error("the program is not there")]
    NotFound,
    /// Smart App Control, a policy, an antivirus or a file that is not a program.
    #[error("the system does not let the program start")]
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
    pub output: ServerEnd,
}

/// Hears what a program prints to its end, line by line. A program whose words nobody reads stops at
/// the first one that does not fit.
pub async fn hear(output: impl AsyncRead + Unpin, mut each: impl FnMut(&str)) {
    /// A line may be of any length; a longer one comes in pieces.
    const LINE: u64 = 4096;
    let mut output = BufReader::new(output);
    let mut line = Vec::new();
    // On Windows a pipe whose writers are gone ends with an error.
    while let Ok(1..) = (&mut output).take(LINE).read_until(b'\n', &mut line).await {
        each(String::from_utf8_lossy(&line).trim_end());
        line.clear();
    }
}

/// What a browser is spoken to with: it reads commands from its file 3 and writes answers to
/// its file 4, as the libraries of C count them.
#[derive(Debug)]
pub struct Channel {
    pub to: ServerEnd,
    pub from: ServerEnd,
}

/// Starts a program that is spoken to through a [`Channel`] and ends when nobody is there to speak
/// any more.
pub async fn spawn_with_channel(spec: SpawnSpec) -> Result<(Child, Channel), SpawnError> {
    spec.check()?;
    start::start_with_channel(spec).await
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
    spec.check()?;
    start::start(spec, outlives_us, input).await
}

/// The process and the parts of its program it has started, for one that was found again after a
/// crash of HiddenPool and has no job any more. When it has ended itself, those that have outlived it.
#[must_use]
pub fn tree(root: &Identity) -> Vec<Process> {
    let mut tree = match root.find() {
        Some(root) => vec![root],
        None => sys::orphans(root),
    };
    let is_part = |one: &Process| one.identity().is_part_of(root);
    tree.retain(is_part);
    let parents = sys::parents();
    let mut seen: HashSet<u32> = tree.iter().map(|process| process.identity().pid).collect();
    let mut next = 0;
    while let Some(parent) = tree.get(next).map(|process| process.identity().clone()) {
        next += 1;
        for (pid, parent_pid) in &parents {
            if *parent_pid != parent.pid || !seen.insert(*pid) {
                continue;
            }
            // A child is younger than its parent; an older one belonged to a process that had
            // the same id before.
            let child = Process::open(*pid).filter(is_part);
            tree.extend(child.filter(|child| child.identity().created >= parent.created));
        }
    }
    tree
}

/// Whether a program from this folder runs. Windows does not let such a folder be moved, and a
/// Mac does.
#[must_use]
pub fn is_run_from(folder: &Path) -> bool {
    running_from(folder).next().is_some()
}

/// The programs from this folder that run.
pub fn running_from(folder: &Path) -> impl Iterator<Item = Identity> + use<> {
    // As the system spells the programs of its processes.
    let folder = canonical_root(folder, false).ok();
    let running = folder.map(|folder| {
        let running = sys::parents().into_iter();
        let running = running.filter_map(|(pid, _)| Some(Process::open(pid)?.identity().clone()));
        running.filter(move |one| starts_with_ignore_case(&one.program, &folder))
    });
    running.into_iter().flatten()
}

/// When the computer is shut down, Windows ends this process after those that need it.
#[cfg(windows)]
pub fn end_after_others() {
    sys::end_after_others();
}

/// The environment of this process without the variables `unwanted` tells about.
#[must_use]
pub fn environment_without(unwanted: impl Fn(&str) -> bool) -> Vec<(OsString, OsString)> {
    std::env::vars_os()
        .filter(|(name, _)| !unwanted(&name.to_string_lossy().to_uppercase()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn every_word_of_a_program_is_heard() {
        let long = "a".repeat(5000);
        let mut heard = Vec::new();
        let output = format!("one\r\n\n{long}\nlast");
        hear(output.as_bytes(), |line| heard.push(line.to_owned())).await;
        assert_eq!(heard, ["one", "", &long[..4096], &long[4096..], "last"]);
    }

    #[test]
    fn nothing_is_cut_off_on_the_way_to_a_program() {
        let args = |args: &[&str]| SpawnSpec {
            args: args.iter().map(OsString::from).collect(),
            ..SpawnSpec::default()
        };
        assert!(args(&["--a=b", "", "--proxy-server=x"]).check().is_ok());
        assert!(args(&["--a=b\0", "--proxy-server=x"]).check().is_err());
        let env = SpawnSpec {
            env: vec![("A".into(), "b\0C=d".into())],
            ..SpawnSpec::default()
        };
        assert!(env.check().is_err());
    }
}
