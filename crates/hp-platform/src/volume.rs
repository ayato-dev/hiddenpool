//! A disk of our own: Windows asks about its files, and a program answers. WinFsp carries the
//! questions, see [`mount`](crate::volume::mount).

use std::sync::Arc;
use std::time::SystemTime;

#[cfg(windows)]
pub use crate::sys::windows::winfsp::{Mounted, capital, mount};

/// Between the names of a path.
pub const SLASH: u16 = b'\\' as u16;

/// The capital of a letter: Windows looks for files without regard to that, with a table of its own.
#[cfg(not(windows))]
#[must_use]
pub fn capital(unit: u16) -> u16 {
    let letter = char::from_u32(unit.into());
    let mut capital = letter.into_iter().flat_map(char::to_uppercase);
    match (capital.next(), capital.next()) {
        (Some(capital), None) => u16::try_from(u32::from(capital)).unwrap_or(unit),
        _ => unit,
    }
}

/// Attributes of files as Windows numbers them.
pub mod attributes {
    pub const READ_ONLY: u32 = 0x1;
    pub const FOLDER: u32 = 0x10;
    /// The file has changed since it was copied somewhere else for the last time.
    pub const ARCHIVE: u32 = 0x20;
    /// There are no others.
    pub const NORMAL: u32 = 0x80;
    /// The search of Windows does not look inside.
    pub const NOT_INDEXED: u32 = 0x2000;
}

/// Moments in steps of 100 ns since 1601.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Times {
    pub created: u64,
    pub read: u64,
    pub written: u64,
    /// Anything about it, its name included.
    pub changed: u64,
}

impl Times {
    #[must_use]
    pub fn all(moment: u64) -> Self {
        Self {
            created: moment,
            read: moment,
            written: moment,
            changed: moment,
        }
    }
}

/// This moment as [`Times`] count.
#[must_use]
pub fn now() -> u64 {
    /// From 1601 to 1970.
    const UNIX: u64 = 116_444_736_000_000_000;
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let steps = since.map_or(0, |since| since.as_nanos() / 100);
    UNIX + u64::try_from(steps).unwrap_or_default()
}

/// What is told of a file or a folder.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Info {
    pub attributes: u32,
    pub size: u64,
    /// What it takes of the disk.
    pub room: u64,
    pub times: Times,
    /// Another one for every file, and never given again.
    pub number: u64,
}

/// The size of the disk, in bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Space {
    pub whole: u64,
    pub free: u64,
}

/// Who a file belongs to and who may use it, in the bytes of Windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Security(Arc<[u8]>);

impl Security {
    #[must_use]
    pub fn of_bytes(bytes: &[u8]) -> Self {
        Self(bytes.into())
    }

    /// This person may do everything, with that and all that is made in it. So may the system: the
    /// antivirus is a part of it.
    #[cfg(windows)]
    pub fn of_this_person() -> Result<Self, crate::PlatformError> {
        crate::sys::windows::winfsp::security_of_this_person()
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

/// Why something is not done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    NotFound,
    /// Something in the middle of the path is not there or is no folder.
    NoPath,
    Exists,
    NotEmpty,
    NotAFolder,
    IsAFolder,
    /// No room is left.
    Full,
    EndOfFile,
    Denied,
    /// As Windows itself calls it.
    Other(i32),
}

pub type Answer<T> = Result<T, Refusal>;

/// A file that has just been opened.
#[derive(Debug)]
pub struct Opened<T> {
    pub opening: T,
    pub info: Info,
    /// Its path in the letters it was made with.
    pub path: Vec<u16>,
}

/// Where to write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum At {
    Offset(u64),
    /// The same, but the file does not become longer.
    Within(u64),
    End,
}

/// What has been done with a file by the time somebody lets it go.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "Windows tells them so")]
pub struct Done {
    pub delete: bool,
    /// Give back the room behind its end.
    pub trim: bool,
    pub archive: bool,
    pub read: bool,
    pub written: bool,
    pub changed: bool,
}

/// Answers for the files of a disk, from several threads at once. A path is `\folder\file`.
///
/// Files have no second streams, as on a memory card. The driver closes the file of such a stream
/// from within one of our answers and asks us about that. When all threads wait for that at the same
/// moment, nobody answers any more, and whoever uses the disk does not even end.
pub trait Files: Send + Sync + 'static {
    /// One opening of a file, until it is closed.
    type Opening: Send + Sync + 'static;

    fn space(&self) -> Space;

    /// The attributes of a file nobody has opened yet, and who may.
    fn about(&self, path: &[u16]) -> Answer<(u32, Security)>;

    fn create(
        &self,
        path: &[u16],
        attributes: u32,
        security: Security,
        room: u64,
    ) -> Answer<Opened<Self::Opening>>;

    fn open(&self, path: &[u16]) -> Answer<Opened<Self::Opening>>;

    /// Empties the file. `replace`: its attributes go too, and are not only joined by the new ones.
    fn overwrite(
        &self,
        opening: &Self::Opening,
        attributes: u32,
        replace: bool,
        room: u64,
    ) -> Answer<Info>;

    /// Nobody holds this opening any more. Windows itself may still read and write through it.
    fn let_go(&self, opening: &Self::Opening, done: Done);

    fn close(&self, opening: Self::Opening);

    /// Tells how much has been read.
    fn read(&self, opening: &Self::Opening, offset: u64, into: &mut [u8]) -> Answer<usize>;

    /// Tells how much has been written.
    fn write(&self, opening: &Self::Opening, at: At, data: &[u8]) -> Answer<(usize, Info)>;

    fn info(&self, opening: &Self::Opening) -> Answer<Info>;

    /// `None` leaves the attributes as they are, and a zero a moment.
    fn describe(
        &self,
        opening: &Self::Opening,
        attributes: Option<u32>,
        times: Times,
    ) -> Answer<Info>;

    fn set_size(&self, opening: &Self::Opening, size: u64) -> Answer<Info>;

    /// A file that is longer than this is cut.
    fn set_room(&self, opening: &Self::Opening, room: u64) -> Answer<Info>;

    fn may_delete(&self, opening: &Self::Opening) -> Answer<()>;

    fn rename(&self, opening: &Self::Opening, to: &[u16], replace: bool) -> Answer<()>;

    fn security(&self, opening: &Self::Opening) -> Answer<Security>;

    fn set_security(
        &self,
        opening: &Self::Opening,
        change: &dyn Fn(&Security) -> Answer<Security>,
    ) -> Answer<()>;

    /// Tells the names in a folder that come after `last`, until somebody has heard enough.
    fn list(
        &self,
        opening: &Self::Opening,
        last: Option<&[u16]>,
        tell: &mut dyn FnMut(&[u16], &Info) -> bool,
    ) -> Answer<()>;

    /// One name of a folder, in the letters it was made with.
    fn look_up(&self, opening: &Self::Opening, name: &[u16]) -> Answer<(Vec<u16>, Info)>;

    /// The driver is being removed, and asks nothing any more.
    fn abandoned(&self);
}
