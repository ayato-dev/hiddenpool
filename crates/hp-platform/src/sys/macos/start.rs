//! Starting programs (01 §3.2). A child gets exactly the files it is given, whatever else the
//! libraries of this process keep open, and it is born inside its group.

use std::ffi::{CString, OsStr, OsString};
use std::io::{self, PipeWriter, Write as _};
use std::os::fd::{AsFd as _, AsRawFd as _, BorrowedFd, OwnedFd};
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;
use std::ptr;
use std::sync::Arc;

use hp_domain::Secret;
use libc::{c_char, c_int, pid_t};
use tokio::net::UnixStream;

use super::process::{Job, Own, Process};
use crate::PlatformError;
use crate::process::{Channel, Child, SpawnError, SpawnSpec};

impl SpawnError {
    fn from_os(error: &io::Error) -> Self {
        match error.raw_os_error() {
            Some(libc::ENOENT | libc::ENOTDIR) => Self::NotFound,
            Some(libc::EACCES | libc::EPERM) => Self::Blocked,
            _ => Self::Other(PlatformError::os("posix_spawn", error)),
        }
    }
}

pub async fn start(
    spec: SpawnSpec,
    outlives_us: bool,
    input: Secret<Vec<u8>>,
) -> Result<Child, SpawnError> {
    start_with_files(spec, outlives_us, input, Vec::new()).await
}

pub async fn start_with_channel(spec: SpawnSpec) -> Result<(Child, Channel), SpawnError> {
    let ((to, read), (from, written)) = (pair()?, pair()?);
    let files = vec![read, written];
    let child = start_with_files(spec, false, Secret::new(Vec::new()), files).await?;
    Ok((child, Channel { to, from }))
}

/// Two ends of one connection: ours, and the one of a child.
fn pair() -> Result<(UnixStream, OwnedFd), PlatformError> {
    let (ours, theirs) = std::os::unix::net::UnixStream::pair()?;
    ours.set_nonblocking(true)?;
    Ok((UnixStream::from_std(ours)?, theirs.into()))
}

/// `files`: those that follow the three every program has.
async fn start_with_files(
    spec: SpawnSpec,
    outlives_us: bool,
    input: Secret<Vec<u8>>,
    files: Vec<OwnedFd>,
) -> Result<Child, SpawnError> {
    let (output, written) = pair()?;
    let starting = tokio::task::spawn_blocking(move || {
        let (reader, mut writer) = io::pipe().map_err(PlatformError::from)?;
        let mut all = vec![reader.as_fd(), written.as_fd(), written.as_fd()];
        all.extend(files.iter().map(OwnedFd::as_fd));
        let (process, job) = spawn_in_job(&spec, outlives_us, &all)?;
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
    Ok(Child {
        process,
        job,
        output,
    })
}

fn spawn_in_job(
    spec: &SpawnSpec,
    outlives_us: bool,
    files: &[BorrowedFd<'_>],
) -> Result<(Process, Job), SpawnError> {
    // A program that goes on without us must not end when it speaks to nobody.
    let deaf_to = outlives_us.then_some(libc::SIGPIPE);
    let start = |group| {
        let pid = spawn(spec, files, group, deaf_to).map_err(|e| SpawnError::from_os(&e))?;
        Ok::<_, SpawnError>(Own::new(pid))
    };
    let (own, job) = if outlives_us {
        let own = start(None)?;
        (Arc::clone(&own), Job::free(own))
    } else {
        let (first, writer) = guard()?;
        let job = Job::guarded(first, writer);
        (start(Some(job.group()))?, job)
    };
    Ok((Process::own(own, &spec.program)?, job))
}

/// A process that ends its whole group, itself included, when the other end of its input
/// closes. The system closes it even when this program is killed.
fn guard() -> Result<(Arc<Own>, PipeWriter), PlatformError> {
    let spec = SpawnSpec {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), "read -r _; kill -KILL 0".into()],
        env: Vec::new(),
    };
    let (reader, writer) = io::pipe()?;
    let nowhere = std::fs::File::options().write(true).open("/dev/null")?;
    let files = [reader.as_fd(), nowhere.as_fd(), nowhere.as_fd()];
    let pid = spawn(&spec, &files, None, None);
    let pid = pid.map_err(|e| PlatformError::os("posix_spawn", &e))?;
    Ok((Own::new(pid), writer))
}

/// Starts the program in its own folder. `files` become its files 0, 1, 2 and so on. `group`:
/// the one it joins; without any it starts its own.
fn spawn(
    spec: &SpawnSpec,
    files: &[BorrowedFd<'_>],
    group: Option<pid_t>,
    deaf_to: Option<c_int>,
) -> io::Result<pid_t> {
    let program = std::path::absolute(&spec.program)?;
    let folder = c_string(program.parent().unwrap_or(Path::new("/")).as_os_str())?;
    let program = c_string(program.as_os_str())?;
    let args = spec.args.iter().map(|arg| c_string(arg));
    let args: Vec<CString> = std::iter::once(Ok(program.clone()))
        .chain(args)
        .collect::<io::Result<_>>()?;
    let env = spec.env.iter().map(|(name, value)| {
        let mut entry = OsString::from(name);
        entry.push("=");
        entry.push(value);
        c_string(&entry)
    });
    let env: Vec<CString> = env.collect::<io::Result<_>>()?;

    // Out of the way of the numbers the files are about to get.
    let files: Vec<OwnedFd> = files
        .iter()
        .copied()
        .map(moved_up)
        .collect::<io::Result<_>>()?;
    let mut actions = Actions::new()?;
    actions.enter(&folder)?;
    for (number, file) in (0..).zip(&files) {
        actions.give(file, number)?;
    }
    let attributes = Attributes::new(group, deaf_to)?;

    let mut pid = 0;
    // SAFETY: every string ends with a zero and outlives the call, both lists end with a null,
    // and the actions and the attributes were initialised.
    done(unsafe {
        libc::posix_spawn(
            &raw mut pid,
            program.as_ptr(),
            &raw const actions.0,
            &raw const attributes.0,
            list_of(&args).as_ptr(),
            list_of(&env).as_ptr(),
        )
    })?;
    Ok(pid)
}

fn c_string(text: &OsStr) -> io::Result<CString> {
    Ok(CString::new(text.as_bytes())?)
}

fn list_of(strings: &[CString]) -> Vec<*mut c_char> {
    let pointers = strings.iter().map(|one| one.as_ptr().cast_mut());
    pointers.chain([ptr::null_mut()]).collect()
}

/// These calls answer with the error itself.
fn done(answer: c_int) -> io::Result<()> {
    match answer {
        0 => Ok(()),
        error => Err(io::Error::from_raw_os_error(error)),
    }
}

/// Another number for an open file, above all a child is given.
fn moved_up(file: BorrowedFd<'_>) -> io::Result<OwnedFd> {
    use std::os::fd::FromRawFd as _;
    const ABOVE: c_int = 10;
    // SAFETY: the file is open.
    let moved = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_DUPFD_CLOEXEC, ABOVE) };
    if moved < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the number was just made and has no other owner.
    Ok(unsafe { OwnedFd::from_raw_fd(moved) })
}

/// What a child does before the program begins.
struct Actions(libc::posix_spawn_file_actions_t);

impl Actions {
    fn new() -> io::Result<Self> {
        let mut actions = ptr::null_mut();
        // SAFETY: the place is writable.
        done(unsafe { libc::posix_spawn_file_actions_init(&raw mut actions) })?;
        Ok(Self(actions))
    }

    fn enter(&mut self, folder: &CString) -> io::Result<()> {
        // SAFETY: the list is initialised and copies the path, which ends with a zero.
        done(unsafe {
            libc::posix_spawn_file_actions_addchdir_np(&raw mut self.0, folder.as_ptr())
        })
    }

    fn give(&mut self, file: &OwnedFd, number: c_int) -> io::Result<()> {
        // SAFETY: the list is initialised; the numbers are plain values.
        done(unsafe {
            libc::posix_spawn_file_actions_adddup2(&raw mut self.0, file.as_raw_fd(), number)
        })
    }
}

impl Drop for Actions {
    fn drop(&mut self) {
        // SAFETY: the list was initialised by `new` and is destroyed once.
        unsafe { libc::posix_spawn_file_actions_destroy(&raw mut self.0) };
    }
}

struct Attributes(libc::posix_spawnattr_t);

impl Attributes {
    /// The child hears every signal but `deaf_to`, whatever this process does about them, and
    /// inherits no file but those it is given.
    fn new(group: Option<pid_t>, deaf_to: Option<c_int>) -> io::Result<Self> {
        let flags = libc::POSIX_SPAWN_CLOEXEC_DEFAULT
            | libc::POSIX_SPAWN_SETPGROUP
            | libc::POSIX_SPAWN_SETSIGDEF
            | libc::POSIX_SPAWN_SETSIGMASK;
        let flags = libc::c_short::try_from(flags).map_err(io::Error::other)?;
        let mut attributes = ptr::null_mut();
        // SAFETY: the place is writable.
        done(unsafe { libc::posix_spawnattr_init(&raw mut attributes) })?;
        let mut attributes = Self(attributes);
        let place = &raw mut attributes.0;
        let (mut heard, mut held) = (0, 0);
        // SAFETY: the sets are writable, the attributes are initialised and copy them.
        unsafe {
            libc::sigfillset(&raw mut heard);
            if let Some(signal) = deaf_to {
                libc::sigdelset(&raw mut heard, signal);
            }
            libc::sigemptyset(&raw mut held);
            done(libc::posix_spawnattr_setflags(place, flags))?;
            done(libc::posix_spawnattr_setpgroup(place, group.unwrap_or(0)))?;
            done(libc::posix_spawnattr_setsigdefault(place, &raw const heard))?;
            done(libc::posix_spawnattr_setsigmask(place, &raw const held))?;
        }
        Ok(attributes)
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: the attributes were initialised by `new` and are destroyed once.
        unsafe { libc::posix_spawnattr_destroy(&raw mut self.0) };
    }
}
