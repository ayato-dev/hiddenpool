//! Following programs to their end (01 §3.2, §3.3). See [`super::start`] for their beginning.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::io::{self, PipeWriter};
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use libc::{c_int, pid_t, proc_bsdinfo};
use tokio::io::Interest;
use tokio::io::unix::AsyncFd;

use crate::PlatformError;
use crate::process::{Identity, NOW_AND_THEN};
use crate::sync::lock;

/// Between being announced and being known the end of a process takes a moment.
const MOMENT: Duration = Duration::from_millis(2);
/// How shells count a program that was ended by a signal: from here up.
const BY_SIGNAL: u32 = 128;
const KILLED: u32 = BY_SIGNAL + libc::SIGKILL.unsigned_abs();

/// Children that nobody follows any more. They have to be buried once they have ended.
static LEFT: Mutex<Vec<pid_t>> = Mutex::new(Vec::new());

/// A child of this program. Its id goes to nobody else for as long as this lives.
#[derive(Debug)]
pub(super) struct Own(pid_t);

impl Own {
    /// `pid` must be a child that nobody else waits for.
    pub(super) fn new(pid: pid_t) -> Arc<Self> {
        Arc::new(Self(pid))
    }

    pub(super) fn pid(&self) -> pid_t {
        self.0
    }

    fn exit_code(&self) -> Option<u32> {
        let info = info(self.0, true).filter(|info| info.pbi_status == libc::SZOMB)?;
        let status = c_int::try_from(info.pbi_xstatus).ok()?;
        let code = if libc::WIFSIGNALED(status) {
            BY_SIGNAL + libc::WTERMSIG(status).unsigned_abs()
        } else {
            libc::WEXITSTATUS(status).unsigned_abs()
        };
        Some(code)
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        let mut left = lock(&LEFT);
        left.push(self.0);
        left.retain(|pid| !bury(*pid));
    }
}

/// Lets the system forget a child that has ended. Whether there is nothing to wait for any more.
fn bury(pid: pid_t) -> bool {
    // SAFETY: without a place for the status the call takes plain values only.
    unsafe { libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) != 0 }
}

/// A group of processes that end together.
#[derive(Debug)]
pub struct Job {
    /// The id of the group is that of its first process.
    first: Arc<Own>,
    /// The first process only waits for the other end of this to close, and then ends the
    /// group: so the group does not outlive this program, however it ends.
    guard: Option<PipeWriter>,
}

impl Job {
    /// The processes go on when this program ends.
    pub(super) fn free(first: Arc<Own>) -> Self {
        Self { first, guard: None }
    }

    /// See [`super::start::guard`].
    pub(super) fn guarded(first: Arc<Own>, guard: PipeWriter) -> Self {
        Self {
            first,
            guard: Some(guard),
        }
    }

    pub(super) fn group(&self) -> pid_t {
        self.first.pid()
    }

    /// The processes that run in the job now.
    #[must_use]
    pub fn processes(&self) -> Vec<u32> {
        let group = self.group();
        let guard = self.guard.as_ref().map(|_| group);
        members(group)
            .into_iter()
            .filter(|pid| Some(*pid) != guard && info(*pid, false).is_some())
            .filter_map(|pid| u32::try_from(pid).ok())
            .collect()
    }

    /// Ends every process of the job at once.
    pub fn terminate(&self) -> Result<(), PlatformError> {
        match signal(-self.group(), libc::SIGKILL) {
            // The system answers so as well when all of them have ended already.
            Err(_) if self.processes().is_empty() => Ok(()),
            ended => ended,
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if self.guard.is_some()
            && let Err(error) = self.terminate()
        {
            tracing::warn!(%error, "cannot end a group of processes");
        }
    }
}

/// A process somebody else may have started.
#[derive(Debug)]
pub struct Process {
    identity: Identity,
    /// `None` for a process that is not a child of this program.
    own: Option<Arc<Own>>,
    is_killed: AtomicBool,
}

impl Process {
    /// `program`: what it was started from, for one that has ended already.
    pub(super) fn own(own: Arc<Own>, program: &Path) -> Result<Self, PlatformError> {
        let info = info(own.pid(), true).ok_or_else(|| last_error("proc_pidinfo"))?;
        Ok(Self {
            identity: Identity {
                pid: info.pbi_pid,
                created: created(&info),
                program: image(own.pid()).unwrap_or_else(|| program.to_path_buf()),
            },
            own: Some(own),
            is_killed: AtomicBool::new(false),
        })
    }

    /// `None` when there is no such process or it is not ours to look at.
    #[must_use]
    pub fn open(pid: u32) -> Option<Self> {
        let id = pid_t::try_from(pid).ok().filter(|id| *id > 0)?;
        let info = info(id, false)?;
        Some(Self {
            identity: Identity {
                pid,
                created: created(&info),
                program: image(id)?,
            },
            own: None,
            is_killed: AtomicBool::new(false),
        })
    }

    #[must_use]
    pub fn identity(&self) -> &Identity {
        &self.identity
    }

    fn id(&self) -> pid_t {
        // It came from the system as such a number.
        pid_t::try_from(self.identity.pid).unwrap_or_default()
    }

    /// `None` while it runs. The system tells only the parent how a process has ended; a
    /// strange one that nobody has killed from here counts as well ended.
    #[must_use]
    pub fn exit_code(&self) -> Option<u32> {
        if let Some(own) = &self.own {
            return own.exit_code();
        }
        let runs = info(self.id(), false).is_some_and(|i| created(&i) == self.identity.created);
        (!runs).then(|| {
            if self.is_killed.load(Ordering::Relaxed) {
                KILLED
            } else {
                0
            }
        })
    }

    pub fn terminate(&self) -> Result<(), PlatformError> {
        if self.exit_code().is_some() {
            return Ok(());
        }
        self.is_killed.store(true, Ordering::Relaxed);
        match signal(self.id(), libc::SIGKILL) {
            Err(_) if self.exit_code().is_some() => Ok(()),
            ended => ended,
        }
    }

    /// Waits for the end without a thread of its own. Without a watch, as when no more files can
    /// be opened, it looks for itself: a process that runs is never taken for one that has ended.
    pub async fn exited(&self) -> Result<u32, PlatformError> {
        let pause = match watch(self.id()) {
            Ok(watch) => {
                // Asked after the watch has begun, so that an end in between is not missed.
                if self.exit_code().is_none()
                    && let Some(watch) = watch
                {
                    watch.readable().await?.clear_ready();
                }
                MOMENT
            }
            Err(error) => {
                tracing::warn!(%error, "the system does not tell the end of a process");
                NOW_AND_THEN
            }
        };
        loop {
            if let Some(code) = self.exit_code() {
                return Ok(code);
            }
            tokio::time::sleep(pause).await;
        }
    }
}

/// Becomes readable when the process ends. `None`: it has ended already.
fn watch(pid: pid_t) -> Result<Option<AsyncFd<OwnedFd>>, PlatformError> {
    // SAFETY: the call takes nothing.
    let queue = unsafe { libc::kqueue() };
    if queue < 0 {
        return Err(last_error("kqueue"));
    }
    // SAFETY: the queue was just made and has no other owner.
    let queue = unsafe { OwnedFd::from_raw_fd(queue) };
    let end = libc::kevent {
        ident: usize::try_from(pid).unwrap_or_default(),
        filter: libc::EVFILT_PROC,
        flags: libc::EV_ADD | libc::EV_ONESHOT,
        fflags: libc::NOTE_EXIT,
        data: 0,
        udata: std::ptr::null_mut(),
    };
    // SAFETY: one change is read from `end`; no place for events is given.
    let added = unsafe {
        libc::kevent(
            queue.as_raw_fd(),
            &raw const end,
            1,
            std::ptr::null_mut(),
            0,
            std::ptr::null(),
        )
    };
    if added < 0 {
        let error = io::Error::last_os_error();
        return match error.raw_os_error() {
            Some(libc::ESRCH) => Ok(None),
            _ => Err(PlatformError::os("kevent", &error)),
        };
    }
    // SAFETY: the queue is open, belongs to the result alone and is closed together with it.
    let queue = unsafe { AsyncFd::register_with_interest(queue, Interest::READABLE) };
    Ok(Some(queue.map_err(io::Error::from)?))
}

pub(super) fn signal(pid: pid_t, signal: c_int) -> Result<(), PlatformError> {
    // SAFETY: the call takes plain values.
    if unsafe { libc::kill(pid, signal) } == 0 {
        return Ok(());
    }
    Err(last_error("kill"))
}

pub(super) fn last_error(call: &'static str) -> PlatformError {
    PlatformError::os(call, &io::Error::last_os_error())
}

/// `None` when there is no such process, or it belongs to somebody else. `also_ended`: tells
/// about one that has ended and waits for its parent to ask how.
fn info(pid: pid_t, also_ended: bool) -> Option<proc_bsdinfo> {
    let mut info = MaybeUninit::<proc_bsdinfo>::uninit();
    let size = c_int::try_from(size_of::<proc_bsdinfo>()).ok()?;
    // SAFETY: the structure belongs to this question, is writable and its size goes along.
    let read = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            u64::from(also_ended),
            info.as_mut_ptr().cast(),
            size,
        )
    };
    // SAFETY: the system has filled the whole structure.
    (read == size).then(|| unsafe { info.assume_init() })
}

/// The moment a process was created: together with its id it names the process for good.
fn created(info: &proc_bsdinfo) -> u64 {
    info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec
}

fn image(pid: pid_t) -> Option<PathBuf> {
    const LENGTH: usize = 4 * libc::PATH_MAX.unsigned_abs() as usize;
    let mut buffer = vec![0_u8; LENGTH];
    let size = u32::try_from(LENGTH).ok()?;
    // SAFETY: the buffer is writable and its length goes along.
    let length = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), size) };
    let length = usize::try_from(length).ok().filter(|length| *length > 0)?;
    Some(OsStr::from_bytes(&buffer[..length]).into())
}

/// Process ids as the system lists them into a buffer, whose size it takes in bytes. It
/// answers with how many there are.
fn listed(list: impl Fn(*mut libc::c_void, c_int) -> c_int) -> Vec<pid_t> {
    let mut pids: Vec<pid_t> = vec![0; 1024];
    loop {
        let size = c_int::try_from(size_of_val(pids.as_slice())).unwrap_or(c_int::MAX);
        let count = usize::try_from(list(pids.as_mut_ptr().cast(), size)).unwrap_or(0);
        if count < pids.len() {
            pids.truncate(count);
            return pids;
        }
        // The buffer is full: there may be more of them.
        pids.resize(pids.len() * 2, 0);
    }
}

/// The processes of a group.
fn members(group: pid_t) -> Vec<pid_t> {
    // SAFETY: the buffer is writable and has the size that goes along.
    listed(|buffer, size| unsafe { libc::proc_listpgrppids(group, buffer, size) })
}

/// What a process that has ended has started and left behind. The system gives them to another
/// parent, but the group a program was started in keeps its id.
pub fn orphans(of: &Identity) -> Vec<Process> {
    let group = pid_t::try_from(of.pid).ok().filter(|group| *group > 0);
    let pids = group.map_or_default(members).into_iter();
    pids.filter_map(|pid| Process::open(u32::try_from(pid).ok()?))
        .collect()
}

/// Every process of this person by its id with the id of its parent.
pub fn parents() -> Vec<(u32, u32)> {
    // SAFETY: the buffer is writable and has the size that goes along.
    listed(|buffer, size| unsafe { libc::proc_listallpids(buffer, size) })
        .into_iter()
        .filter_map(|pid| info(pid, false))
        .map(|info| (info.pbi_pid, info.pbi_ppid))
        .collect()
}

/// The files 3 and 4 of this process, for a made-up browser. Call once.
#[cfg(feature = "test-support")]
pub fn own_channel() -> Option<(std::fs::File, std::fs::File)> {
    let open = |file: c_int| {
        // SAFETY: the call only asks whether the file is open; an open one belongs to nobody
        // else.
        unsafe { (libc::fcntl(file, libc::F_GETFD) >= 0).then(|| std::fs::File::from_raw_fd(file)) }
    };
    Some((open(3)?, open(4)?))
}

/// Who has started a process.
pub(super) fn parent(pid: pid_t) -> Option<pid_t> {
    pid_t::try_from(info(pid, false)?.pbi_ppid).ok()
}

/// The ids without repetitions, as the system counts them.
pub(super) fn ids(pids: &[u32]) -> HashSet<pid_t> {
    pids.iter()
        .filter_map(|pid| pid_t::try_from(*pid).ok())
        .collect()
}
