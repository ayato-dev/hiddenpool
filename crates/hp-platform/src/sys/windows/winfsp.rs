//! See [`crate::volume`]. The questions come through WinFsp - Windows File System Proxy, Copyright
//! (C) Bill Zissimopoulos, <https://github.com/winfsp/winfsp>. Its library is loaded from where its
//! installer has put it, and only by a program that has a disk of its own, so the program starts
//! without it. The shapes here are those `winfsp/winfsp.h` and `winfsp/fsctl.h` tell, version 2.2.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::{Arc, OnceLock};

use ::windows::Wdk::System::SystemServices::RtlUpcaseUnicodeChar;
use ::windows::Win32::Foundation::{
    NTSTATUS, STATUS_ACCESS_DENIED, STATUS_BUFFER_OVERFLOW, STATUS_DIRECTORY_NOT_EMPTY,
    STATUS_DISK_FULL, STATUS_END_OF_FILE, STATUS_FILE_IS_A_DIRECTORY, STATUS_NOT_A_DIRECTORY,
    STATUS_OBJECT_NAME_COLLISION, STATUS_OBJECT_NAME_NOT_FOUND, STATUS_OBJECT_PATH_NOT_FOUND,
    STATUS_SUCCESS,
};
use ::windows::Win32::Security::{GetSecurityDescriptorLength, PSECURITY_DESCRIPTOR};
use ::windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
};
use ::windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_FLAGS, LoadLibraryExW};
use ::windows::core::{PCSTR, PCWSTR, s, w};

use super::registry::{Hive, read_string};
use super::{SecurityDescriptor, current_user_id, os_error, wide_os};
use crate::PlatformError;
use crate::volume::{
    Answer, At, Done, Files, Info, Opened, Refusal, Security, Space, Times, attributes, now,
};

const LIBRARY: &str = r"bin\winfsp-x64.dll";
/// The longest name of a file.
const NAME: usize = 255;
/// How long Windows believes what it has been told of a file and of the disk, in milliseconds. For
/// ever would be true as well, but then it keeps the data in a cache of its own: a second time in
/// memory, and not locked.
const BELIEVED_FOR: u32 = 1000;

#[repr(C)]
#[derive(Clone, Copy)]
struct FileInfo {
    attributes: u32,
    reparse_tag: u32,
    room: u64,
    size: u64,
    created: u64,
    read: u64,
    written: u64,
    changed: u64,
    number: u64,
    hard_links: u32,
    ea_size: u32,
}

impl From<Info> for FileInfo {
    fn from(info: Info) -> Self {
        Self {
            attributes: info.attributes,
            reparse_tag: 0,
            room: info.room,
            size: info.size,
            created: info.times.created,
            read: info.times.read,
            written: info.times.written,
            changed: info.times.changed,
            number: info.number,
            hard_links: 0,
            ea_size: 0,
        }
    }
}

/// What is told of a file that has just been opened.
#[repr(C)]
struct OpenInfo {
    info: FileInfo,
    /// A place for its path in the right letters, and how many bytes it holds.
    path: *mut u16,
    path_size: u16,
}

#[repr(C)]
struct VolumeInfo {
    whole: u64,
    free: u64,
    label_size: u16,
    label: [u16; 32],
}

/// An entry of a folder. Only the first `size` bytes of it count.
#[repr(C)]
struct FolderEntry {
    size: u16,
    info: FileInfo,
    reserved: [u8; 24],
    name: [u16; NAME],
}

impl FolderEntry {
    const HEAD: usize = std::mem::offset_of!(Self, name);

    /// `None`: the name is longer than names are.
    fn new(name: &[u16], info: &Info) -> Option<Self> {
        let mut entry = Self {
            size: u16::try_from(Self::HEAD + size_of_val(name)).ok()?,
            info: (*info).into(),
            reserved: [0; 24],
            name: [0; NAME],
        };
        entry.name.get_mut(..name.len())?.copy_from_slice(name);
        Some(entry)
    }
}

#[repr(C)]
struct VolumeParams {
    version: u16,
    sector_size: u16,
    sectors_in_unit: u16,
    longest_name: u16,
    created: u64,
    serial: u32,
    transact_timeout: u32,
    irp_timeout: u32,
    irp_capacity: u32,
    info_timeout: u32,
    flags: u32,
    prefix: [u16; 192],
    file_system: [u16; 16],
    /// Times for some of what is told alone, how to speak to the driver directly, and nothing yet.
    others: [u32; 12],
}

/// Of [`VolumeParams::flags`].
mod flags {
    pub const KEEPS_CASE: u32 = 1 << 1;
    pub const UNICODE: u32 = 1 << 2;
    pub const HAS_ACLS: u32 = 1 << 3;
    /// One name of a folder is asked for alone.
    pub const LOOKS_UP: u32 = 1 << 13;
    /// Windows does not keep a file in its own cache after everybody has let it go. It would close
    /// it only when it needs the memory, and a deleted one has to give back its own at once.
    pub const FORGETS_FILES: u32 = 1 << 14;
    /// Every opening has a value of its own.
    pub const KNOWS_OPENINGS: u32 = 1 << 16;
    /// Whatever other parts of Windows look at on the way of a file, they look at without asking.
    pub const KERNEL_LOOKS: u32 = 1 << 24;
    /// A file that is deleted while it is open leaves its name at once.
    pub const FREES_NAMES: u32 = 1 << 29;
}

/// Of a file that is let go.
mod done {
    pub const DELETE: u32 = 0x01;
    pub const TRIM: u32 = 0x02;
    pub const ARCHIVE: u32 = 0x10;
    pub const READ: u32 = 0x20;
    pub const WRITTEN: u32 = 0x40;
    pub const CHANGED: u32 = 0x80;
}

/// A disk as the library knows it. The rest of it is its own business.
#[repr(C)]
struct System {
    version: u16,
    files: *const c_void,
}

const _: () = {
    assert!(size_of::<FileInfo>() == 72);
    assert!(size_of::<VolumeInfo>() == 88);
    assert!(FolderEntry::HEAD == 104);
    assert!(size_of::<VolumeParams>() == 504);
    assert!(size_of::<Interface>() == 64 * size_of::<usize>());
};

type Raw = *mut System;
type Opening = *mut c_void;
type Text = *mut u16;
/// A question this disk has no answer to.
type Unasked = Option<unsafe extern "C" fn()>;

/// The questions in the order of the library.
#[repr(C)]
struct Interface {
    space: unsafe extern "C" fn(Raw, *mut VolumeInfo) -> NTSTATUS,
    set_label: Unasked,
    about: unsafe extern "C" fn(Raw, Text, *mut u32, PSECURITY_DESCRIPTOR, *mut usize) -> NTSTATUS,
    create: unsafe extern "C" fn(
        Raw,
        Text,
        u32,
        u32,
        u32,
        PSECURITY_DESCRIPTOR,
        u64,
        *mut Opening,
        *mut OpenInfo,
    ) -> NTSTATUS,
    open: unsafe extern "C" fn(Raw, Text, u32, u32, *mut Opening, *mut OpenInfo) -> NTSTATUS,
    overwrite: unsafe extern "C" fn(Raw, Opening, u32, u8, u64, *mut FileInfo) -> NTSTATUS,
    let_go: unsafe extern "C" fn(Raw, Opening, Text, u32),
    close: unsafe extern "C" fn(Raw, Opening),
    read: unsafe extern "C" fn(Raw, Opening, *mut u8, u64, u32, *mut u32) -> NTSTATUS,
    write: unsafe extern "C" fn(
        Raw,
        Opening,
        *const u8,
        u64,
        u32,
        u8,
        u8,
        *mut u32,
        *mut FileInfo,
    ) -> NTSTATUS,
    flush: unsafe extern "C" fn(Raw, Opening, *mut FileInfo) -> NTSTATUS,
    info: unsafe extern "C" fn(Raw, Opening, *mut FileInfo) -> NTSTATUS,
    describe:
        unsafe extern "C" fn(Raw, Opening, u32, u64, u64, u64, u64, *mut FileInfo) -> NTSTATUS,
    set_size: unsafe extern "C" fn(Raw, Opening, u64, u8, *mut FileInfo) -> NTSTATUS,
    may_delete: unsafe extern "C" fn(Raw, Opening, Text) -> NTSTATUS,
    rename: unsafe extern "C" fn(Raw, Opening, Text, Text, u8) -> NTSTATUS,
    security: unsafe extern "C" fn(Raw, Opening, PSECURITY_DESCRIPTOR, *mut usize) -> NTSTATUS,
    set_security: unsafe extern "C" fn(Raw, Opening, u32, PSECURITY_DESCRIPTOR) -> NTSTATUS,
    list: unsafe extern "C" fn(Raw, Opening, Text, Text, *mut c_void, u32, *mut u32) -> NTSTATUS,
    links: [Unasked; 4],
    streams: Unasked,
    look_up: unsafe extern "C" fn(Raw, Opening, Text, *mut FolderEntry) -> NTSTATUS,
    others: [Unasked; 7],
    stopped: unsafe extern "C" fn(Raw, u8),
    reserved: [Unasked; 31],
}

/// The functions of the library.
struct Library {
    create:
        unsafe extern "C" fn(PCWSTR, *const VolumeParams, *const Interface, *mut Raw) -> NTSTATUS,
    delete: unsafe extern "C" fn(Raw),
    set_mount_point: unsafe extern "C" fn(Raw, PCWSTR) -> NTSTATUS,
    remove_mount_point: unsafe extern "C" fn(Raw),
    start: unsafe extern "C" fn(Raw, u32) -> NTSTATUS,
    stop: unsafe extern "C" fn(Raw),
    add_folder_entry: unsafe extern "C" fn(*const FolderEntry, *mut c_void, u32, *mut u32) -> u8,
    set_security: SetSecurity,
    delete_security: unsafe extern "C" fn(PSECURITY_DESCRIPTOR, SetSecurity),
}

type SetSecurity = unsafe extern "C" fn(
    PSECURITY_DESCRIPTOR,
    u32,
    PSECURITY_DESCRIPTOR,
    *mut PSECURITY_DESCRIPTOR,
) -> NTSTATUS;

static LOADED: OnceLock<Library> = OnceLock::new();

/// The capital of a letter: Windows looks for files without regard to that, with a table of its own.
#[must_use]
pub fn capital(unit: u16) -> u16 {
    // SAFETY: the call takes a plain value.
    unsafe { RtlUpcaseUnicodeChar(unit) }
}

/// Where the library is. `None`: nobody has installed the driver.
fn library() -> Result<Option<PathBuf>, PlatformError> {
    // Its installer writes where programs of 32 bits look.
    const KEY: &str = r"SOFTWARE\WOW6432Node\WinFsp";
    let folder = read_string(Hive::LocalMachine, KEY, "InstallDir")?;
    Ok(folder.map(|folder| Path::new(&folder).join(LIBRARY)))
}

/// The version of the driver, such as `(2, 2)`. `None`: it is not installed.
pub fn installed() -> Option<(u16, u16)> {
    let library = library().inspect_err(|error| tracing::warn!(%error, "is WinFsp there?"));
    version(&library.ok()??)
}

fn version(file: &Path) -> Option<(u16, u16)> {
    let file = wide_os(file.as_os_str());
    let file = PCWSTR(file.as_ptr());
    // SAFETY: the path is NUL-terminated and outlives the call.
    let size = unsafe { GetFileVersionInfoSizeW(file, None) };
    // The structure inside begins at a multiple of four.
    let mut buffer = vec![0_u32; (size as usize).div_ceil(4)];
    let (mut fixed, mut length) = (null_mut(), 0);
    // SAFETY: the buffer has the size the system has asked for; `fixed` points into it afterwards,
    // and `length` tells whether the structure is there.
    let fixed = unsafe {
        let read = GetFileVersionInfoW(file, None, size, buffer.as_mut_ptr().cast());
        read.ok()?;
        let is_there = VerQueryValueW(
            buffer.as_ptr().cast(),
            w!(r"\"),
            &raw mut fixed,
            &raw mut length,
        );
        if !is_there.as_bool() || (length as usize) < size_of::<VS_FIXEDFILEINFO>() {
            return None;
        }
        fixed.cast::<VS_FIXEDFILEINFO>().read()
    };
    let [major, minor] = [16, 0].map(|shift: u32| fixed.dwProductVersionMS >> shift & 0xffff);
    Some((major.try_into().ok()?, minor.try_into().ok()?))
}

impl Library {
    fn loaded() -> Result<&'static Self, PlatformError> {
        if let Some(library) = LOADED.get() {
            return Ok(library);
        }
        let library = Self::load()?;
        Ok(LOADED.get_or_init(|| library))
    }

    #[allow(
        clippy::missing_transmute_annotations,
        reason = "the field a function goes to tells its shape"
    )]
    fn load() -> Result<Self, PlatformError> {
        let path = library()?.ok_or(std::io::ErrorKind::NotFound);
        let path = wide_os(path.map_err(std::io::Error::from)?.as_os_str());
        // SAFETY: the path is NUL-terminated and outlives the call. Only an administrator can put
        // something there.
        let module =
            unsafe { LoadLibraryExW(PCWSTR(path.as_ptr()), None, LOAD_LIBRARY_FLAGS::default()) };
        let module = module.map_err(|e| os_error("LoadLibraryExW", &e))?;
        let find = |name: PCSTR| {
            // SAFETY: the module stays loaded until the process ends, and the name is
            // NUL-terminated.
            let found = unsafe { GetProcAddress(module, name) };
            found.ok_or_else(|| os_error("GetProcAddress", &::windows::core::Error::from_thread()))
        };
        /// A function with the shape its field has.
        macro_rules! function {
            ($name:literal) => {
                // SAFETY: the field has the shape the header of the library tells.
                unsafe { std::mem::transmute(find(s!($name))?) }
            };
        }
        Ok(Self {
            create: function!("FspFileSystemCreate"),
            delete: function!("FspFileSystemDelete"),
            set_mount_point: function!("FspFileSystemSetMountPoint"),
            remove_mount_point: function!("FspFileSystemRemoveMountPoint"),
            start: function!("FspFileSystemStartDispatcher"),
            stop: function!("FspFileSystemStopDispatcher"),
            add_folder_entry: function!("FspFileSystemAddDirInfo"),
            set_security: function!("FspSetSecurityDescriptor"),
            delete_security: function!("FspDeleteSecurityDescriptor"),
        })
    }
}

/// A disk that is there until this value is dropped.
pub struct Mounted<F> {
    library: &'static Library,
    system: Raw,
    /// The system has a pointer to them.
    _files: Arc<F>,
    _interface: Box<Interface>,
}

impl<F> std::fmt::Debug for Mounted<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mounted").finish_non_exhaustive()
    }
}

/// Puts a disk with these `files` at the place of `folder`, which must not exist: the driver makes
/// it, and it goes with the disk. No rights of an administrator are needed. `name`: of its kind, as
/// NTFS is one. `serial`: whoever opens the folder can ask for both.
pub fn mount<F: Files>(
    folder: &Path,
    name: &str,
    serial: u32,
    files: Arc<F>,
) -> Result<Mounted<F>, PlatformError> {
    let library = Library::loaded()?;
    let mut file_system = [0; 16];
    for (unit, letter) in file_system.iter_mut().zip(name.encode_utf16()) {
        *unit = letter;
    }
    let params = VolumeParams {
        version: u16::try_from(size_of::<VolumeParams>()).unwrap_or_default(),
        // As of most disks.
        sector_size: 512,
        sectors_in_unit: 8,
        longest_name: u16::try_from(NAME).unwrap_or_default(),
        created: now(),
        serial,
        transact_timeout: 0,
        irp_timeout: 0,
        irp_capacity: 0,
        info_timeout: BELIEVED_FOR,
        flags: flags::KEEPS_CASE
            | flags::UNICODE
            | flags::HAS_ACLS
            | flags::LOOKS_UP
            | flags::FORGETS_FILES
            | flags::KNOWS_OPENINGS
            | flags::KERNEL_LOOKS
            | flags::FREES_NAMES,
        prefix: [0; 192],
        file_system,
        others: [0; 12],
    };
    let interface = Box::new(Interface::of::<F>());
    let mut system = null_mut();
    // SAFETY: the name is NUL-terminated, and the parameters outlive the call. The interface lives
    // as long as the disk.
    let created = unsafe {
        (library.create)(
            w!("WinFsp.Disk"),
            &raw const params,
            &raw const *interface,
            &raw mut system,
        )
    };
    said("FspFileSystemCreate", created)?;
    // SAFETY: the library has just made the disk. Nobody asks for its files before it is started,
    // and they live as long as it does.
    unsafe { (*system).files = Arc::as_ptr(&files).cast() };
    let mounted = Mounted {
        library,
        system,
        _files: files,
        _interface: interface,
    };
    let folder = wide_os(folder.as_os_str());
    // SAFETY: the disk is alive, and the path is NUL-terminated and outlives the call.
    let laid = unsafe { (library.set_mount_point)(system, PCWSTR(folder.as_ptr())) };
    said("FspFileSystemSetMountPoint", laid)?;
    // SAFETY: the disk is alive. The library chooses the number of threads itself.
    let started = unsafe { (library.start)(system, 0) };
    said("FspFileSystemStartDispatcher", started)?;
    Ok(mounted)
}

impl<F> Drop for Mounted<F> {
    fn drop(&mut self) {
        // SAFETY: the disk is alive until the last of these calls. After the first one no question
        // comes any more. What was open then is not closed: it goes with the process.
        unsafe {
            (self.library.stop)(self.system);
            (self.library.remove_mount_point)(self.system);
            (self.library.delete)(self.system);
        }
    }
}

fn said(call: &'static str, status: NTSTATUS) -> Result<(), PlatformError> {
    status.ok().map_err(|error| os_error(call, &error))
}

fn status(refusal: Refusal) -> NTSTATUS {
    match refusal {
        Refusal::NotFound => STATUS_OBJECT_NAME_NOT_FOUND,
        Refusal::NoPath => STATUS_OBJECT_PATH_NOT_FOUND,
        Refusal::Exists => STATUS_OBJECT_NAME_COLLISION,
        Refusal::NotEmpty => STATUS_DIRECTORY_NOT_EMPTY,
        Refusal::NotAFolder => STATUS_NOT_A_DIRECTORY,
        Refusal::IsAFolder => STATUS_FILE_IS_A_DIRECTORY,
        Refusal::Full => STATUS_DISK_FULL,
        Refusal::EndOfFile => STATUS_END_OF_FILE,
        Refusal::Denied => STATUS_ACCESS_DENIED,
        Refusal::Other(code) => NTSTATUS(code),
    }
}

fn told(answer: Answer<()>) -> NTSTATUS {
    answer.map_or_else(status, |()| STATUS_SUCCESS)
}

/// Writes the answer where the driver looks for it.
///
/// # Safety
/// `into` must be writable.
unsafe fn tell<T, U: From<T>>(answer: Answer<T>, into: *mut U) -> NTSTATUS {
    // SAFETY: the caller vouches for the pointer.
    told(answer.map(|answer| unsafe { into.write(answer.into()) }))
}

/// # Safety
/// `text` must be null or end with a zero, and live as long as the question.
unsafe fn text<'a>(text: Text) -> &'a [u16] {
    if text.is_null() {
        return &[];
    }
    // SAFETY: the caller vouches for the text.
    unsafe { std::slice::from_raw_parts(text, PCWSTR(text).len()) }
}

/// # Safety
/// `size` must be null or tell how many bytes can be written to `into`.
unsafe fn give(security: &Security, into: PSECURITY_DESCRIPTOR, size: *mut usize) -> NTSTATUS {
    if size.is_null() {
        return STATUS_SUCCESS;
    }
    let bytes = security.bytes();
    // SAFETY: the caller vouches for both pointers, and the bytes are copied only where they fit.
    unsafe {
        let room = size.replace(bytes.len());
        if bytes.len() > room {
            return STATUS_BUFFER_OVERFLOW;
        }
        if !into.is_invalid() {
            into.0
                .cast::<u8>()
                .copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
        }
    }
    STATUS_SUCCESS
}

/// # Safety
/// `descriptor` must be null or a whole descriptor in one piece.
unsafe fn security_at(descriptor: PSECURITY_DESCRIPTOR) -> Option<Security> {
    if descriptor.is_invalid() {
        return None;
    }
    // SAFETY: the caller vouches for the descriptor, which tells its own length.
    let bytes = unsafe {
        let length = GetSecurityDescriptorLength(descriptor);
        std::slice::from_raw_parts(descriptor.0.cast::<u8>(), length as usize)
    };
    Some(Security::of_bytes(bytes))
}

/// See [`Security::of_this_person`].
pub fn security_of_this_person() -> Result<Security, PlatformError> {
    let person = current_user_id()?;
    let may = |who: &str| format!("(A;OICI;FA;;;{who})");
    // The person, the system and the administrators, as in the folder of a person.
    let all = [&person, "SY", "BA"].map(may).concat();
    let own = SecurityDescriptor::from_sddl(&format!("O:{person}G:{person}D:P{all}"))?;
    let descriptor = PSECURITY_DESCRIPTOR(own.attributes().lpSecurityDescriptor);
    // SAFETY: Windows has made the descriptor, and it lives until the end of this function.
    unsafe { security_at(descriptor) }.ok_or_else(|| PlatformError::Os {
        call: "ConvertStringSecurityDescriptorToSecurityDescriptorW",
        message: "nothing came".to_owned(),
    })
}

/// Joins the `change` of Windows to what is there.
///
/// # Safety
/// `change` must be a descriptor.
unsafe fn joined(
    library: &Library,
    present: &Security,
    parts: u32,
    change: PSECURITY_DESCRIPTOR,
) -> Answer<Security> {
    // Windows reads numbers of four bytes there.
    let mut words = vec![0_u32; present.bytes().len().div_ceil(4)];
    let mut whole = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the words have room for the bytes; the library reads both descriptors and makes a new
    // one, which it takes back after it has been copied.
    unsafe {
        words
            .as_mut_ptr()
            .cast::<u8>()
            .copy_from_nonoverlapping(present.bytes().as_ptr(), present.bytes().len());
        let own = PSECURITY_DESCRIPTOR(words.as_mut_ptr().cast());
        let done = (library.set_security)(own, parts, change, &raw mut whole);
        if done.is_err() {
            return Err(Refusal::Other(done.0));
        }
        let security = security_at(whole);
        (library.delete_security)(whole, library.set_security);
        security.ok_or(Refusal::Denied)
    }
}

impl Interface {
    fn of<F: Files>() -> Self {
        Self {
            space: space::<F>,
            set_label: None,
            about: about::<F>,
            create: create::<F>,
            open: open::<F>,
            overwrite: overwrite::<F>,
            let_go: let_go::<F>,
            close: close::<F>,
            read: read::<F>,
            write: write::<F>,
            flush: flush::<F>,
            info: info::<F>,
            describe: describe::<F>,
            set_size: set_size::<F>,
            may_delete: may_delete::<F>,
            rename: rename::<F>,
            security: security::<F>,
            set_security: set_security::<F>,
            list: list::<F>,
            links: [None; 4],
            streams: None,
            look_up: look_up::<F>,
            others: [None; 7],
            stopped: stopped::<F>,
            reserved: [None; 31],
        }
    }
}

/// The files of the disk.
///
/// # Safety
/// `system` must be a disk [`mount`] has made for `F`.
unsafe fn files<'a, F: Files>(system: Raw) -> &'a F {
    // SAFETY: the caller vouches for the disk, and its files outlive it.
    unsafe { &*(*system).files.cast::<F>() }
}

/// # Safety
/// `opening` must come from [`opened`] and not be closed yet.
unsafe fn opening<'a, F: Files>(opening: Opening) -> &'a F::Opening {
    // SAFETY: the caller vouches for the value.
    unsafe { &*opening.cast::<F::Opening>() }
}

/// # Safety
/// Both pointers must be writable, and `into` as the library makes it.
unsafe fn opened<T>(
    answer: Answer<Opened<T>>,
    opening: *mut Opening,
    into: *mut OpenInfo,
) -> NTSTATUS {
    let opened = match answer {
        Ok(opened) => opened,
        Err(refusal) => return status(refusal),
    };
    let size = size_of_val(opened.path.as_slice());
    // SAFETY: the caller vouches for the pointers, and the path is copied only where it fits.
    unsafe {
        opening.write(Box::into_raw(Box::new(opened.opening)).cast());
        (*into).info = opened.info.into();
        if let Ok(size) = u16::try_from(size)
            && size <= (*into).path_size
            && !(*into).path.is_null()
        {
            (*into)
                .path
                .copy_from_nonoverlapping(opened.path.as_ptr(), opened.path.len());
            (*into).path_size = size;
        }
    }
    STATUS_SUCCESS
}

// The library calls these with a disk of `F`, with openings that are not closed yet and with
// pointers that are good until the answer: its header says so, and every `SAFETY` below means that.
// A panic in one of them ends the process, and the disk with it.

unsafe extern "C" fn space<F: Files>(system: Raw, into: *mut VolumeInfo) -> NTSTATUS {
    // SAFETY: see above.
    let Space { whole, free } = unsafe { files::<F>(system) }.space();
    let info = VolumeInfo {
        whole,
        free,
        label_size: 0,
        label: [0; 32],
    };
    // SAFETY: see above.
    unsafe { into.write(info) };
    STATUS_SUCCESS
}

unsafe extern "C" fn about<F: Files>(
    system: Raw,
    path: Text,
    attributes: *mut u32,
    security: PSECURITY_DESCRIPTOR,
    size: *mut usize,
) -> NTSTATUS {
    // SAFETY: see above; both answers may be unwanted.
    unsafe {
        match files::<F>(system).about(text(path)) {
            Ok((known, own)) => {
                if !attributes.is_null() {
                    attributes.write(known);
                }
                give(&own, security, size)
            }
            Err(refusal) => status(refusal),
        }
    }
}

unsafe extern "C" fn create<F: Files>(
    system: Raw,
    path: Text,
    options: u32,
    _access: u32,
    attributes: u32,
    security: PSECURITY_DESCRIPTOR,
    room: u64,
    opening: *mut Opening,
    into: *mut OpenInfo,
) -> NTSTATUS {
    /// `FILE_DIRECTORY_FILE`.
    const FOLDER: u32 = 1;
    let kind = if options & FOLDER == 0 {
        0
    } else {
        attributes::FOLDER
    };
    // SAFETY: see above.
    unsafe {
        let Some(security) = security_at(security) else {
            return STATUS_ACCESS_DENIED;
        };
        let made = files::<F>(system).create(text(path), attributes | kind, security, room);
        opened(made, opening, into)
    }
}

unsafe extern "C" fn open<F: Files>(
    system: Raw,
    path: Text,
    _options: u32,
    _access: u32,
    opening: *mut Opening,
    into: *mut OpenInfo,
) -> NTSTATUS {
    // SAFETY: see above.
    unsafe { opened(files::<F>(system).open(text(path)), opening, into) }
}

unsafe extern "C" fn overwrite<F: Files>(
    system: Raw,
    file: Opening,
    attributes: u32,
    replace: u8,
    room: u64,
    into: *mut FileInfo,
) -> NTSTATUS {
    // SAFETY: see above.
    unsafe {
        let file = opening::<F>(file);
        let answer = files::<F>(system).overwrite(file, attributes, replace != 0, room);
        tell(answer, into)
    }
}

unsafe extern "C" fn let_go<F: Files>(system: Raw, file: Opening, _path: Text, flags: u32) {
    let is = |flag| flags & flag != 0;
    let done = Done {
        delete: is(done::DELETE),
        trim: is(done::TRIM),
        archive: is(done::ARCHIVE),
        read: is(done::READ),
        written: is(done::WRITTEN),
        changed: is(done::CHANGED),
    };
    // SAFETY: see above.
    unsafe { files::<F>(system).let_go(opening::<F>(file), done) }
}

unsafe extern "C" fn close<F: Files>(system: Raw, opening: Opening) {
    // SAFETY: see above; this is the last word about the opening, which was a box.
    unsafe {
        let opening = Box::from_raw(opening.cast::<F::Opening>());
        files::<F>(system).close(*opening);
    }
}

unsafe extern "C" fn read<F: Files>(
    system: Raw,
    file: Opening,
    into: *mut u8,
    offset: u64,
    length: u32,
    done: *mut u32,
) -> NTSTATUS {
    // SAFETY: see above; the place has the length it is told with.
    unsafe {
        let into = std::slice::from_raw_parts_mut(into, length as usize);
        let read = files::<F>(system).read(opening::<F>(file), offset, into);
        told(read.map(|read| done.write(u32::try_from(read).unwrap_or(length))))
    }
}

unsafe extern "C" fn write<F: Files>(
    system: Raw,
    file: Opening,
    data: *const u8,
    offset: u64,
    length: u32,
    to_end: u8,
    within: u8,
    done: *mut u32,
    into: *mut FileInfo,
) -> NTSTATUS {
    let at = match (to_end, within) {
        (0, 0) => At::Offset(offset),
        (0, _) => At::Within(offset),
        _ => At::End,
    };
    // SAFETY: see above; the data have the length they are told with.
    unsafe {
        let data = std::slice::from_raw_parts(data, length as usize);
        let written = files::<F>(system).write(opening::<F>(file), at, data);
        told(written.map(|(written, info)| {
            done.write(u32::try_from(written).unwrap_or(length));
            into.write(info.into());
        }))
    }
}

/// Everything is where it is going to be. `file` is null when the whole disk is meant.
unsafe extern "C" fn flush<F: Files>(system: Raw, file: Opening, into: *mut FileInfo) -> NTSTATUS {
    if file.is_null() {
        return STATUS_SUCCESS;
    }
    // SAFETY: see above.
    unsafe { info::<F>(system, file, into) }
}

unsafe extern "C" fn info<F: Files>(system: Raw, file: Opening, into: *mut FileInfo) -> NTSTATUS {
    // SAFETY: see above.
    unsafe { tell(files::<F>(system).info(opening::<F>(file)), into) }
}

unsafe extern "C" fn describe<F: Files>(
    system: Raw,
    file: Opening,
    attributes: u32,
    created: u64,
    read: u64,
    written: u64,
    changed: u64,
    into: *mut FileInfo,
) -> NTSTATUS {
    /// `INVALID_FILE_ATTRIBUTES`.
    const AS_THEY_ARE: u32 = u32::MAX;
    let times = Times {
        created,
        read,
        written,
        changed,
    };
    let attributes = (attributes != AS_THEY_ARE).then_some(attributes);
    // SAFETY: see above.
    unsafe {
        let answer = files::<F>(system).describe(opening::<F>(file), attributes, times);
        tell(answer, into)
    }
}

unsafe extern "C" fn set_size<F: Files>(
    system: Raw,
    file: Opening,
    size: u64,
    is_room: u8,
    into: *mut FileInfo,
) -> NTSTATUS {
    // SAFETY: see above.
    unsafe {
        let (files, file) = (files::<F>(system), opening::<F>(file));
        let answer = if is_room == 0 {
            files.set_size(file, size)
        } else {
            files.set_room(file, size)
        };
        tell(answer, into)
    }
}

unsafe extern "C" fn may_delete<F: Files>(system: Raw, file: Opening, _path: Text) -> NTSTATUS {
    // SAFETY: see above.
    unsafe { told(files::<F>(system).may_delete(opening::<F>(file))) }
}

unsafe extern "C" fn rename<F: Files>(
    system: Raw,
    file: Opening,
    _from: Text,
    to: Text,
    replace: u8,
) -> NTSTATUS {
    // SAFETY: see above.
    unsafe {
        let file = opening::<F>(file);
        told(files::<F>(system).rename(file, text(to), replace != 0))
    }
}

unsafe extern "C" fn security<F: Files>(
    system: Raw,
    file: Opening,
    into: PSECURITY_DESCRIPTOR,
    size: *mut usize,
) -> NTSTATUS {
    // SAFETY: see above.
    unsafe {
        let own = files::<F>(system).security(opening::<F>(file));
        own.map_or_else(status, |own| give(&own, into, size))
    }
}

unsafe extern "C" fn set_security<F: Files>(
    system: Raw,
    file: Opening,
    parts: u32,
    change: PSECURITY_DESCRIPTOR,
) -> NTSTATUS {
    let Some(library) = LOADED.get() else {
        return STATUS_ACCESS_DENIED;
    };
    // SAFETY: see above.
    unsafe {
        let join = |present: &Security| joined(library, present, parts, change);
        told(files::<F>(system).set_security(opening::<F>(file), &join))
    }
}

unsafe extern "C" fn list<F: Files>(
    system: Raw,
    folder: Opening,
    _pattern: Text,
    last: Text,
    buffer: *mut c_void,
    length: u32,
    done: *mut u32,
) -> NTSTATUS {
    let Some(library) = LOADED.get() else {
        return STATUS_ACCESS_DENIED;
    };
    let mut is_full = false;
    let mut put = |name: &[u16], info: &Info| {
        let Some(entry) = FolderEntry::new(name, info) else {
            return true;
        };
        // SAFETY: see above; the library writes the entry where there is room for it.
        let put = unsafe { (library.add_folder_entry)(&raw const entry, buffer, length, done) };
        is_full = put == 0;
        !is_full
    };
    // SAFETY: see above; a null begins at the first name.
    unsafe {
        let last = (!last.is_null()).then(|| text(last));
        let answer = files::<F>(system).list(opening::<F>(folder), last, &mut put);
        if answer.is_ok() && !is_full {
            // Tells that there are no more.
            (library.add_folder_entry)(std::ptr::null(), buffer, length, done);
        }
        told(answer)
    }
}

unsafe extern "C" fn look_up<F: Files>(
    system: Raw,
    folder: Opening,
    name: Text,
    into: *mut FolderEntry,
) -> NTSTATUS {
    // SAFETY: see above; there is room for the longest name, and no more is written than the name
    // has.
    unsafe {
        let found = files::<F>(system).look_up(opening::<F>(folder), text(name));
        let entry =
            found.and_then(|(name, info)| FolderEntry::new(&name, &info).ok_or(Refusal::NotFound));
        told(entry.map(|entry| {
            let from = (&raw const entry).cast::<u8>();
            into.cast::<u8>()
                .copy_from_nonoverlapping(from, entry.size.into());
        }))
    }
}

unsafe extern "C" fn stopped<F: Files>(system: Raw, is_ours: u8) {
    if is_ours == 0 {
        // SAFETY: see above.
        unsafe { files::<F>(system) }.abandoned();
    }
}
