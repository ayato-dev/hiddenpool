//! Starting programs and following them to their end (01 §3.2, §3.3).
//!
//! `std::process::Command` lets a child inherit every inheritable handle of this process, so
//! two browsers started at once would hold each other's pipes. Here a child gets exactly the
//! handles it is given, and it is born inside its job.

use std::collections::HashSet;
use std::ffi::{OsString, c_void};
use std::fs::OpenOptions;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use ::windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_DIRECTORY, ERROR_FILE_NOT_FOUND, ERROR_INVALID_IMAGE_HASH,
    ERROR_PATH_NOT_FOUND, ERROR_VIRUS_DELETED, ERROR_VIRUS_INFECTED, FILETIME, HANDLE,
    HANDLE_FLAG_INHERIT, HWND, LPARAM, WIN32_ERROR, WPARAM,
};
use ::windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use ::windows::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_PROCESS_ID_LIST,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicProcessIdList,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject,
};
use ::windows::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, GetProcessTimes, INFINITE,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcess,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, RegisterWaitForSingleObject, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    TerminateProcess, UnregisterWaitEx, UpdateProcThreadAttribute, WT_EXECUTEONLYONCE,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, SWP_ASYNCWINDOWPOS,
    SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, WM_CLOSE,
};
use ::windows::core::{BOOL, PCWSTR, PWSTR};
use tokio::sync::oneshot;

use super::desktop::quoted;
use super::{os_error, wide, wide_os};
use crate::PlatformError;
use crate::process::{Identity, SpawnError, SpawnSpec};

const PATH_LENGTH: usize = 32_768;
/// More processes than one browser has with hundreds of tabs.
const MAX_PROCESSES: usize = 4096;

impl SpawnError {
    fn from_os(error: &::windows::core::Error) -> Self {
        let is = |code: WIN32_ERROR| error.code() == code.to_hresult();
        if is(ERROR_FILE_NOT_FOUND) || is(ERROR_PATH_NOT_FOUND) || is(ERROR_DIRECTORY) {
            Self::NotFound
        } else if is(ERROR_INVALID_IMAGE_HASH)
            || is(ERROR_VIRUS_INFECTED)
            || is(ERROR_VIRUS_DELETED)
            || is(ERROR_ACCESS_DENIED)
        {
            Self::Blocked
        } else {
            Self::Other(os_error("CreateProcessW", error))
        }
    }
}

/// A group of processes that end together.
#[derive(Debug)]
pub struct Job(OwnedHandle);

impl Job {
    /// `kill_on_close`: the processes do not outlive this program.
    pub fn new(kill_on_close: bool) -> Result<Self, PlatformError> {
        // SAFETY: an unnamed job with default security takes no pointers.
        let handle = unsafe { CreateJobObjectW(None, PCWSTR::null()) }
            .map_err(|e| os_error("CreateJobObjectW", &e))?;
        // SAFETY: the handle was just created and has no other owner.
        let job = Self(unsafe { OwnedHandle::from_raw_handle(handle.0) });
        if kill_on_close {
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: the structure belongs to this information class and its size goes along.
            unsafe {
                SetInformationJobObject(
                    job.handle(),
                    JobObjectExtendedLimitInformation,
                    (&raw const limits).cast(),
                    size_of_u32::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>(),
                )
            }
            .map_err(|e| os_error("SetInformationJobObject", &e))?;
        }
        Ok(job)
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }

    /// The processes that run in the job now.
    #[must_use]
    pub fn processes(&self) -> Vec<u32> {
        // The list has its length in front; usize elements keep it aligned.
        let header = size_of::<JOBOBJECT_BASIC_PROCESS_ID_LIST>() / size_of::<usize>();
        let mut buffer = vec![0usize; header + MAX_PROCESSES];
        let size = u32::try_from(size_of_val(buffer.as_slice())).unwrap_or(u32::MAX);
        // SAFETY: the buffer is writable, aligned for the structure and its size goes along.
        let read = unsafe {
            QueryInformationJobObject(
                Some(self.handle()),
                JobObjectBasicProcessIdList,
                buffer.as_mut_ptr().cast(),
                size,
                None,
            )
        };
        if let Err(e) = read {
            tracing::warn!(error = %e, "cannot list the processes of a job");
            return Vec::new();
        }
        let list = buffer.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>();
        // SAFETY: the call has filled the structure; the ids follow its header inside the buffer
        // and there are not more of them than fit.
        let ids = unsafe {
            let count = ((*list).NumberOfProcessIdsInList as usize).min(MAX_PROCESSES);
            std::slice::from_raw_parts((&raw const (*list).ProcessIdList).cast::<usize>(), count)
        };
        ids.iter()
            .filter_map(|id| u32::try_from(*id).ok())
            .collect()
    }

    /// Ends every process of the job at once.
    pub fn terminate(&self) -> Result<(), PlatformError> {
        // SAFETY: the handle is a job owned by this value.
        unsafe { TerminateJobObject(self.handle(), 1) }
            .map_err(|e| os_error("TerminateJobObject", &e))
    }
}

/// A list of attributes for a new process. The values are borrowed by address, so they must
/// outlive it.
struct Attributes {
    /// usize elements keep the opaque list aligned.
    buffer: Vec<usize>,
}

impl Attributes {
    fn new(count: u32) -> Result<Self, PlatformError> {
        let mut size = 0;
        // SAFETY: without a buffer the call only tells the size; it fails by design.
        let _ = unsafe { InitializeProcThreadAttributeList(None, count, None, &raw mut size) };
        let mut attributes = Self {
            buffer: vec![0; size.div_ceil(size_of::<usize>())],
        };
        // SAFETY: the buffer has the size the call has just asked for.
        unsafe {
            InitializeProcThreadAttributeList(Some(attributes.list()), count, None, &raw mut size)
        }
        .map_err(|e| os_error("InitializeProcThreadAttributeList", &e))?;
        Ok(attributes)
    }

    fn list(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.buffer.as_mut_ptr().cast())
    }

    fn set(&mut self, attribute: u32, handles: &[HANDLE]) -> Result<(), PlatformError> {
        // SAFETY: the list is initialised; `handles` outlives it, as the type asks for.
        unsafe {
            UpdateProcThreadAttribute(
                self.list(),
                0,
                attribute as usize,
                Some(handles.as_ptr().cast()),
                size_of_val(handles),
                None,
                None,
            )
        }
        .map_err(|e| os_error("UpdateProcThreadAttribute", &e))
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: the list was initialised by `new`.
        unsafe { DeleteProcThreadAttributeList(self.list()) };
    }
}

/// Starts the program inside `job`. It reads `input`; both of its outputs go to the pipe with
/// the name `output`, whose reading end is ours. `channel`: the names of the pipes that become
/// its files 3, to read, and 4, to write.
pub fn spawn(
    spec: &SpawnSpec,
    job: &Job,
    input: &OwnedHandle,
    output: &str,
    channel: Option<&[String; 2]>,
) -> Result<Process, SpawnError> {
    let output = OpenOptions::new().write(true).open(output);
    let output = output.map_err(PlatformError::from)?;
    let channel = match channel {
        Some([to, from]) => {
            let to = OpenOptions::new().read(true).open(to);
            let from = OpenOptions::new().write(true).open(from);
            let to = to.map_err(PlatformError::from)?;
            Some((to, from.map_err(PlatformError::from)?))
        }
        None => None,
    };
    let mut handles = vec![
        HANDLE(input.as_raw_handle()),
        HANDLE(output.as_raw_handle()),
    ];
    if let Some((to, from)) = &channel {
        handles.extend([HANDLE(to.as_raw_handle()), HANDLE(from.as_raw_handle())]);
    }
    for handle in handles.iter().copied() {
        // SAFETY: the handle belongs to a file that is open until the end of this function.
        // Another child started meanwhile does not inherit it: it gets a list of its own.
        unsafe { set_inheritable(handle) }?;
    }
    let jobs = [job.handle()];
    let mut attributes = Attributes::new(2)?;
    attributes.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handles)?;
    attributes.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;

    let mut startup = STARTUPINFOEXW {
        lpAttributeList: attributes.list(),
        ..STARTUPINFOEXW::default()
    };
    startup.StartupInfo.cb = size_of_u32::<STARTUPINFOEXW>();
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = handles[0];
    startup.StartupInfo.hStdOutput = handles[1];
    startup.StartupInfo.hStdError = handles[1];
    let mut files = match handles[..] {
        [input, output, to, from] => files_of_c(&[input, output, output, to, from]),
        _ => Vec::new(),
    };
    if !files.is_empty() {
        startup.StartupInfo.cbReserved2 = u16::try_from(files.len()).unwrap_or(0);
        startup.StartupInfo.lpReserved2 = files.as_mut_ptr();
    }

    let program = wide_os(spec.program.as_os_str());
    let folder = spec.program.parent().unwrap_or(Path::new("."));
    let folder = wide_os(folder.as_os_str());
    let mut line = wide(&command_line(&spec.program, &spec.args));
    let environment = environment(&spec.env);
    let mut started = PROCESS_INFORMATION::default();
    // SAFETY: every string is NUL-terminated and outlives the call, the command line is
    // writable, the environment ends with two NULs as the flag asks for, and the attributes
    // with the handles in them are alive.
    unsafe {
        CreateProcessW(
            PCWSTR(program.as_ptr()),
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            true,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            Some(environment.as_ptr().cast()),
            PCWSTR(folder.as_ptr()),
            (&raw const startup).cast(),
            &raw mut started,
        )
    }
    .map_err(|e| SpawnError::from_os(&e))?;
    // SAFETY: both handles were just created and have no other owner.
    let (process, _thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(started.hProcess.0),
            OwnedHandle::from_raw_handle(started.hThread.0),
        )
    };
    Ok(Process::own(process, started.dwProcessId)?)
}

/// The open files of a program as the libraries of C hand them to a child: how many there are,
/// a byte about each, and the handles.
fn files_of_c(handles: &[HANDLE; 5]) -> Vec<u8> {
    const OPEN_PIPE: u8 = 0x01 | 0x08;
    let mut block = 5_u32.to_le_bytes().to_vec();
    block.extend([OPEN_PIPE; 5]);
    for handle in handles {
        block.extend((handle.0 as usize).to_le_bytes());
    }
    block
}

/// The files 3 and 4 of this process, for a made-up browser. Call once.
#[cfg(feature = "test-support")]
pub fn own_channel() -> Option<(std::fs::File, std::fs::File)> {
    use std::os::windows::io::FromRawHandle as _;
    unsafe extern "C" {
        fn _get_osfhandle(file: i32) -> isize;
    }
    let open = |file| {
        // SAFETY: a number that is no file gives -1 or -2; an open one belongs to nobody else.
        unsafe {
            let handle = _get_osfhandle(file);
            (handle > 0).then(|| std::fs::File::from_raw_handle(handle as *mut _))
        }
    };
    Some((open(3)?, open(4)?))
}

/// # Safety
/// `handle` must be open.
unsafe fn set_inheritable(handle: HANDLE) -> Result<(), PlatformError> {
    use ::windows::Win32::Foundation::SetHandleInformation;
    // SAFETY: the caller vouches for the handle.
    unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT) }
        .map_err(|e| os_error("SetHandleInformation", &e))
}

fn command_line(program: &Path, args: &[OsString]) -> String {
    let mut line = quoted(program.as_os_str());
    for arg in args {
        line.push(' ');
        line.push_str(&quoted(arg));
    }
    line
}

/// `NAME=value` one after another in the order Windows keeps them in.
fn environment(variables: &[(OsString, OsString)]) -> Vec<u16> {
    let mut sorted: Vec<&(OsString, OsString)> = variables.iter().collect();
    sorted.sort_by_cached_key(|(name, _)| name.to_string_lossy().to_uppercase());
    let mut block = Vec::new();
    for (name, value) in sorted {
        let mut entry = OsString::from(name);
        entry.push("=");
        entry.push(value);
        block.extend(wide_os(&entry));
    }
    // An empty block needs both of its ends as well.
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    block
}

/// A process somebody else may have started.
#[derive(Debug)]
pub struct Process {
    handle: OwnedHandle,
    identity: Identity,
}

impl Process {
    fn own(handle: OwnedHandle, pid: u32) -> Result<Self, PlatformError> {
        let raw = HANDLE(handle.as_raw_handle());
        let identity = Identity {
            pid,
            created: created(raw)?,
            program: image(raw)?,
        };
        Ok(Self { handle, identity })
    }

    /// `None` when there is no such process or it is not ours to look at.
    #[must_use]
    pub fn open(pid: u32) -> Option<Self> {
        let rights = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_TERMINATE;
        // SAFETY: the call takes plain values.
        let handle = unsafe { OpenProcess(rights, false, pid) }.ok()?;
        // SAFETY: the handle was just opened and has no other owner.
        let process = Self::own(unsafe { OwnedHandle::from_raw_handle(handle.0) }, pid).ok()?;
        // A process that has ended stays while somebody holds a handle to it.
        process.exit_code().is_none().then_some(process)
    }

    #[must_use]
    pub fn identity(&self) -> &Identity {
        &self.identity
    }

    fn raw(&self) -> HANDLE {
        HANDLE(self.handle.as_raw_handle())
    }

    /// `None` while it runs.
    #[must_use]
    pub fn exit_code(&self) -> Option<u32> {
        /// `STILL_ACTIVE`.
        const RUNS: u32 = 259;
        let mut code = 0;
        // SAFETY: the handle has the right to be asked, and `code` is writable.
        unsafe { GetExitCodeProcess(self.raw(), &raw mut code) }.ok()?;
        (code != RUNS).then_some(code)
    }

    pub fn terminate(&self) -> Result<(), PlatformError> {
        // SAFETY: the handle has the right to terminate.
        unsafe { TerminateProcess(self.raw(), 1) }.map_err(|e| os_error("TerminateProcess", &e))
    }

    /// Waits for the end without a thread of its own.
    pub async fn exited(&self) -> Result<u32, PlatformError> {
        let (registration, told) = self.watch()?;
        let _ = told.await;
        drop(registration);
        Ok(self.exit_code().unwrap_or_default())
    }

    fn watch(&self) -> Result<(Registration, oneshot::Receiver<()>), PlatformError> {
        let (tell, told) = oneshot::channel::<()>();
        // The callback may run while the registration is being dropped: whoever comes first
        // takes the sender out.
        let context: Box<ExitContext> = Box::new(Mutex::new(Some(tell)));
        let mut wait = HANDLE::default();
        // SAFETY: the context lives in `Registration` until the wait is over for certain.
        unsafe {
            RegisterWaitForSingleObject(
                &raw mut wait,
                self.raw(),
                Some(on_exit),
                Some((&raw const *context).cast()),
                INFINITE,
                WT_EXECUTEONLYONCE,
            )
        }
        .map_err(|e| os_error("RegisterWaitForSingleObject", &e))?;
        let registration = Registration {
            wait: WaitHandle(wait),
            _context: context,
        };
        Ok((registration, told))
    }
}

type ExitContext = Mutex<Option<oneshot::Sender<()>>>;

struct WaitHandle(HANDLE);

// SAFETY: a wait handle is a number for the thread pool of Windows, valid on every thread.
unsafe impl Send for WaitHandle {}
// SAFETY: as above; it is only used by `drop`.
unsafe impl Sync for WaitHandle {}

struct Registration {
    wait: WaitHandle,
    /// Freed after `drop` has waited for the callback.
    _context: Box<ExitContext>,
}

impl Drop for Registration {
    fn drop(&mut self) {
        use ::windows::Win32::Foundation::INVALID_HANDLE_VALUE;
        // SAFETY: the wait was registered once and is unregistered once. With this value the
        // call returns only after a running callback has returned.
        let _ = unsafe { UnregisterWaitEx(self.wait.0, Some(INVALID_HANDLE_VALUE)) };
    }
}

unsafe extern "system" fn on_exit(context: *mut c_void, _: u8) {
    // SAFETY: `Registration` keeps the context alive until this function has returned.
    let context = unsafe { &*context.cast::<ExitContext>() };
    if let Ok(mut tell) = context.lock()
        && let Some(tell) = tell.take()
    {
        let _ = tell.send(());
    }
}

/// The moment a process was created: together with its id it names the process for good.
fn created(process: HANDLE) -> Result<u64, PlatformError> {
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    // SAFETY: all four pointers are writable.
    unsafe {
        GetProcessTimes(
            process,
            &raw mut *created,
            &raw mut *exited,
            &raw mut *kernel,
            &raw mut *user,
        )
    }
    .map_err(|e| os_error("GetProcessTimes", &e))?;
    let created = times[0];
    Ok((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

fn image(process: HANDLE) -> Result<PathBuf, PlatformError> {
    use std::os::windows::ffi::OsStringExt as _;
    let mut buffer = vec![0u16; PATH_LENGTH];
    let mut length = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
    // SAFETY: the buffer is writable and its length goes along.
    unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &raw mut length,
        )
    }
    .map_err(|e| os_error("QueryFullProcessImageNameW", &e))?;
    Ok(OsString::from_wide(&buffer[..length as usize]).into())
}

/// Every process by its id with the id of its parent.
pub fn parents() -> Vec<(u32, u32)> {
    // SAFETY: the call takes plain values.
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return Vec::new();
    };
    // SAFETY: the handle was just created and has no other owner.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot.0) };
    let snapshot = HANDLE(snapshot.as_raw_handle());
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of_u32::<PROCESSENTRY32W>(),
        ..PROCESSENTRY32W::default()
    };
    let mut all = Vec::new();
    // SAFETY: `entry` is writable and holds its own size.
    let mut next = unsafe { Process32FirstW(snapshot, &raw mut entry) };
    while next.is_ok() {
        all.push((entry.th32ProcessID, entry.th32ParentProcessID));
        // SAFETY: as above.
        next = unsafe { Process32NextW(snapshot, &raw mut entry) };
    }
    all
}

/// The visible top-level windows of these processes.
fn windows_of(pids: &HashSet<u32>) -> Vec<HWND> {
    struct Search<'a> {
        pids: &'a HashSet<u32>,
        found: Vec<HWND>,
    }
    unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
        // SAFETY: `EnumWindows` hands back the pointer to the search below, which outlives it.
        let search = unsafe { &mut *(search.0 as *mut Search<'_>) };
        let mut pid = 0;
        // SAFETY: a window that has just gone makes both calls answer with nothing.
        let visible = unsafe {
            GetWindowThreadProcessId(window, Some(&raw mut pid));
            IsWindowVisible(window).as_bool()
        };
        if visible && search.pids.contains(&pid) {
            search.found.push(window);
        }
        true.into()
    }
    let mut search = Search {
        pids,
        found: Vec::new(),
    };
    // SAFETY: the callback gets the pointer only while this call runs.
    let _ = unsafe { EnumWindows(Some(look), LPARAM((&raw mut search) as isize)) };
    search.found
}

pub fn has_window(pids: &[u32]) -> bool {
    !windows_of(&pids.iter().copied().collect()).is_empty()
}

/// Asks the windows of these processes to close, as the cross in their corner does.
pub fn close_windows(pids: &[u32]) {
    for window in windows_of(&pids.iter().copied().collect()) {
        // SAFETY: a window that has gone meanwhile only makes the call fail.
        let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

/// Moves the windows of these processes beside every screen.
pub fn put_windows_aside(pids: &[u32]) {
    const ASIDE: i32 = -32_000;
    let how = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    for window in windows_of(&pids.iter().copied().collect()) {
        // SAFETY: a window that has gone meanwhile only makes the call fail.
        let _ = unsafe { SetWindowPos(window, None, ASIDE, ASIDE, 0, 0, how) };
    }
}

fn size_of_u32<T>() -> u32 {
    u32::try_from(size_of::<T>()).unwrap_or(u32::MAX)
}
