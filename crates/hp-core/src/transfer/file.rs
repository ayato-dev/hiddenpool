//! The file with profiles (08 §4). All of it is blocking work.
//!
//! It is a TAR that begins with a description of all the rest, so that a look at gigabytes
//! takes a moment. With a password it lies inside the same archive as the data of a sealed
//! profile.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufRead as _, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use hp_crypto::CryptoError;
use hp_crypto::archive::{self, ArchiveProblem, Header, Reader, Writer};
use hp_crypto::envelope::{DataKey, Envelope};
use hp_crypto::folder::{self, FolderProblem, Packer, Part};
use hp_domain::ProfileId;
use hp_domain::command::transfer::FilePart;
use hp_domain::extension::Family;
use hp_domain::profile::EngineId;
use hp_engines::stays_behind;
use hp_extensions::by_hand;
use hp_platform::files::{flush, remove_folder};
use hp_platform::held::tells_of_holder;
use hp_store::{Luggage, PackedProfile};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

/// The number of this layout. A newer program may write another one.
const FORMAT: u32 = 1;
const ABOUT: &str = "about.json";
const LONGEST_ABOUT: u64 = 256 << 20;
const DATA: &str = "data";
const SEALED: &str = "sealed";
const EXTENSIONS: &str = "extensions";
/// While it is written the file has another name: what has it is whole.
const PARTIAL: &str = "partial";

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TransferProblem {
    #[error("this is no file with profiles")]
    NotOne,
    #[error("the file was written by a newer version of the program")]
    Newer,
    #[error("the file has a password")]
    Locked,
    #[error("the password is wrong")]
    WrongPassword,
    #[error("the file is cut or changed")]
    Damaged,
    #[error("the file cannot be read")]
    Unreadable,
    #[error("the file cannot be written there")]
    NoAccess,
    #[error("there is no room on the disk")]
    NoRoom,
    #[error("another program holds the data of a profile")]
    Busy,
    #[error("a file of a profile has a name that cannot be written down")]
    Name,
    #[error("the disk does not do what it should")]
    Disk,
    #[error("there is nothing to do")]
    Nothing,
    #[error("the person has changed their mind")]
    Stopped,
}

impl From<io::Error> for TransferProblem {
    fn from(error: io::Error) -> Self {
        match archive::problem_in(&error) {
            Some(ArchiveProblem::Newer) => return Self::Newer,
            Some(ArchiveProblem::NotOne) => return Self::NotOne,
            Some(_) => return Self::Damaged,
            None => {}
        }
        match error.kind() {
            io::ErrorKind::StorageFull => Self::NoRoom,
            io::ErrorKind::PermissionDenied | io::ErrorKind::ResourceBusy => Self::Busy,
            _ if tells_of_holder(&error) => Self::Busy,
            _ => {
                tracing::error!(%error, "profiles neither leave nor come");
                Self::Disk
            }
        }
    }
}

impl From<FolderProblem> for TransferProblem {
    fn from(problem: FolderProblem) -> Self {
        match problem {
            FolderProblem::Io(error) => error.into(),
            FolderProblem::Name => Self::Name,
            FolderProblem::Busy => Self::Busy,
            FolderProblem::Outside | FolderProblem::Unknown => Self::Damaged,
            FolderProblem::Stopped => Self::Stopped,
        }
    }
}

/// What stands at the beginning of the file.
#[derive(Debug, Serialize, Deserialize)]
pub struct About {
    pub format: u32,
    /// The version of the program that has written it.
    pub program: String,
    pub made_at: i64,
    pub luggage: Luggage,
    /// The profiles whose data go along.
    pub data: Vec<Data>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Data {
    pub profile_id: ProfileId,
    pub bytes: u64,
    /// What of them the browser has downloaded. `None`: nobody can tell, for the profile has a
    /// password or the file is of a version up to 0.2.2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downloads: Option<u64>,
    /// The key of the cookies, where the browser binds it to its computer.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "in_text")]
    pub cookie_key: Option<Zeroizing<Vec<u8>>>,
}

mod in_text {
    use base64::Engine as _;
    use base64::prelude::BASE64_STANDARD;
    use serde::de::Error as _;
    use serde::{Deserialize as _, Deserializer, Serialize as _, Serializer};
    use zeroize::Zeroizing;

    type Bytes = Option<Zeroizing<Vec<u8>>>;

    pub fn serialize<S: Serializer>(bytes: &Bytes, into: S) -> Result<S::Ok, S::Error> {
        let text = bytes.as_ref().map(|bytes| BASE64_STANDARD.encode(bytes));
        text.serialize(into)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Bytes, D::Error> {
        let text = Option::<String>::deserialize(from)?.map(Zeroizing::new);
        let bytes = text.map(|text| BASE64_STANDARD.decode(&*text).map(Zeroizing::new));
        bytes.transpose().map_err(D::Error::custom)
    }
}

impl About {
    pub fn new(program: &str, made_at: i64, luggage: Luggage) -> Self {
        Self {
            format: FORMAT,
            program: program.to_owned(),
            made_at,
            luggage,
            data: Vec::new(),
        }
    }

    pub fn data_of(&self, id: ProfileId) -> Option<&Data> {
        self.data.iter().find(|data| data.profile_id == id)
    }

    fn read(part: &mut Part<'_>) -> Result<Self, TransferProblem> {
        #[derive(Deserialize)]
        struct Format {
            format: u32,
        }
        if part.name != ABOUT {
            return Err(TransferProblem::NotOne);
        }
        let text = part.read(LONGEST_ABOUT)?;
        let format: Format = serde_json::from_slice(&text).map_err(|_| TransferProblem::Damaged)?;
        if format.format > FORMAT {
            return Err(TransferProblem::Newer);
        }
        serde_json::from_slice(&text).map_err(|error| {
            tracing::warn!(%error, "a file with profiles does not say what is in it");
            TransferProblem::Damaged
        })
    }
}

/// What goes into the file besides its beginning.
pub enum Source {
    /// The open data of a profile, `without` some parts and what its browser makes again.
    Data {
        id: ProfileId,
        engine: EngineId,
        folder: PathBuf,
        without: BTreeSet<FilePart>,
    },
    /// The archive of a sealed one.
    Sealed { id: ProfileId, archive: PathBuf },
    Extension {
        id: Uuid,
        name: String,
        folder: PathBuf,
    },
}

impl Source {
    pub fn weigh(&self) -> Result<u64, TransferProblem> {
        Ok(match self {
            Self::Data {
                engine,
                folder,
                without,
                ..
            } => folder::weigh(folder, &|name| stays_behind(engine, name, without))?,
            Self::Sealed { archive, .. } => archive.metadata()?.len(),
            Self::Extension { folder, .. } => folder::weigh(folder, &|_| false)?,
        })
    }

    /// What of that the browser has downloaded, if anybody can tell.
    pub fn weigh_downloads(&self) -> Result<Option<u64>, TransferProblem> {
        Ok(match self {
            Self::Data { without, .. } if without.contains(&FilePart::Downloads) => Some(0),
            Self::Data { folder, .. } => {
                Some(folder::weigh(&folder.join("downloads"), &|_| false)?)
            }
            Self::Sealed { .. } | Self::Extension { .. } => None,
        })
    }

    /// The names of extensions that do not get to work on another computer.
    pub fn lost_extensions(&self) -> Vec<String> {
        match self {
            Self::Data {
                engine,
                folder,
                without,
                ..
            } if Family::of(engine) == Family::Chromium
                && !without.contains(&FilePart::Extensions) =>
            {
                let names = by_hand(folder, Family::Chromium).unwrap_or_default();
                names.into_values().collect()
            }
            Self::Extension { name, folder, .. } if !folder.exists() => vec![name.clone()],
            _ => Vec::new(),
        }
    }

    fn put<W: Write>(
        &self,
        into: &mut Packer<W>,
        hears: &mut dyn FnMut(u64) -> bool,
    ) -> Result<(), FolderProblem> {
        match self {
            Self::Data {
                id,
                engine,
                folder,
                without,
            } => {
                let is_left_out = |name: &str| stays_behind(engine, name, without);
                into.put_folder(&format!("{DATA}/{id}"), folder, &is_left_out, hears)
            }
            Self::Sealed { id, archive } => {
                into.put_file(&format!("{SEALED}/{id}"), archive, hears)
            }
            Self::Extension { id, folder, .. } => {
                into.put_folder(&format!("{EXTENSIONS}/{id}"), folder, &|_| false, hears)
            }
        }
    }
}

/// Hears how many bytes are done of how many, and answers whether to go on.
pub type Hears<'a> = &'a dyn Fn(u64, u64) -> bool;

/// Writes the file and tells its size. On failure nothing stays of it, and what had its name
/// before is still there.
pub fn write(
    path: &Path,
    lock: Option<(Envelope, &DataKey)>,
    about: &About,
    sources: &[Source],
    hears: Hears<'_>,
) -> Result<u64, TransferProblem> {
    let mut whole = 0;
    for source in sources {
        whole += source.weigh()?;
    }
    let folder = path.parent().ok_or(TransferProblem::NoAccess)?;
    crate::seal::files::make_sure_of_room(folder, whole).map_err(|_| TransferProblem::NoRoom)?;
    let mut partial = path.as_os_str().to_owned();
    partial.push(".");
    partial.push(PARTIAL);
    let partial = PathBuf::from(partial);
    let file = File::create(&partial).map_err(|error| {
        tracing::info!(%error, "a file with profiles cannot be written there");
        TransferProblem::NoAccess
    })?;
    let written = (|| {
        let into = BufWriter::new(file);
        let file = match lock {
            Some((envelope, key)) => {
                let header = Header {
                    envelope,
                    generation: 0,
                    sealed_at: about.made_at,
                };
                let writer = Writer::new(into, &header, key)?;
                fill(writer, about, sources, whole, hears)?.finish()?
            }
            None => fill(into, about, sources, whole, hears)?,
        };
        let file = file.into_inner().map_err(io::IntoInnerError::into_error)?;
        file.sync_all()?;
        let size = file.metadata()?.len();
        drop(file);
        std::fs::rename(&partial, path).map_err(|error| {
            tracing::info!(%error, "a file with profiles does not get its name");
            TransferProblem::NoAccess
        })?;
        Ok(size)
    })();
    if written.is_err() {
        // What is half written only takes the room.
        let _ = std::fs::remove_file(&partial);
    }
    written
}

fn fill<W: Write>(
    into: W,
    about: &About,
    sources: &[Source],
    whole: u64,
    hears: Hears<'_>,
) -> Result<W, TransferProblem> {
    let mut packer = Packer::new(into);
    let text = Zeroizing::new(serde_json::to_vec(about).map_err(io::Error::from)?);
    packer.put(ABOUT, &text)?;
    let mut before = 0;
    for source in sources {
        let mut done = 0;
        source.put(&mut packer, &mut |of_source| {
            done = of_source;
            hears(before + of_source, whole)
        })?;
        before += done;
    }
    Ok(packer.finish()?)
}

enum Stream {
    Open(BufReader<File>),
    Sealed(Box<Reader<BufReader<File>>>),
}

impl Read for Stream {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Open(file) => file.read(into),
            Self::Sealed(reader) => reader.read(into),
        }
    }
}

/// Opens the file; with a password that takes a second or two.
fn open(path: &Path, password: &str) -> Result<Stream, TransferProblem> {
    let file = || {
        let file = File::open(path).map(BufReader::new);
        file.map_err(|error| {
            tracing::info!(%error, "a file with profiles cannot be opened");
            TransferProblem::Unreadable
        })
    };
    let mut start = file()?;
    if !archive::is_one(start.fill_buf()?) {
        return Ok(Stream::Open(start));
    }
    let (Header { envelope, .. }, _) = Header::read(&mut start)?;
    if password.is_empty() {
        return Err(TransferProblem::Locked);
    }
    // The file says itself how hard its password is worked on, and it may come from anybody.
    if !envelope.effort.is_bearable() {
        return Err(TransferProblem::Damaged);
    }
    let failed = |error| match error {
        CryptoError::DoesNotOpen => TransferProblem::WrongPassword,
        CryptoError::Failed => TransferProblem::Disk,
    };
    let key = envelope.effort.key(password).map_err(failed)?;
    let key = envelope.open(&key).map_err(failed)?;
    let (_, reader) = Reader::new(file()?, &key)?;
    Ok(Stream::Sealed(Box::new(reader)))
}

/// What the file says of itself.
pub fn look(path: &Path, password: &str) -> Result<About, TransferProblem> {
    let mut about = Err(TransferProblem::NotOne);
    let read = folder::read_parts(open(path, password)?, &mut |part| {
        about = About::read(part);
        Ok(false)
    });
    match (read, about) {
        (Ok(()), about) => about,
        // A file of another kind is no TAR either.
        (Err(FolderProblem::Io(error)), _) if archive::problem_in(&error).is_none() => {
            Err(TransferProblem::NotOne)
        }
        (Err(problem), _) => Err(problem.into()),
    }
}

/// Where the parts of a file lie after [`bring_out`].
pub struct Brought(pub PathBuf);

impl Brought {
    pub fn data(&self, id: ProfileId) -> PathBuf {
        self.0.join(DATA).join(id.to_string())
    }

    pub fn sealed(&self, id: ProfileId) -> PathBuf {
        self.0.join(SEALED).join(id.to_string())
    }

    pub fn extension(&self, id: Uuid) -> PathBuf {
        self.0.join(EXTENSIONS).join(id.to_string())
    }
}

impl Drop for Brought {
    /// What nobody has taken away from there is not needed.
    fn drop(&mut self) {
        let folder = std::mem::take(&mut self.0);
        if let Err(error) = remove_folder(&folder) {
            tracing::warn!(%error, "what a file has brought stays until the next start");
        }
    }
}

/// What is taken out of a file.
pub struct Wanted {
    /// Whose data, and of which browsers they are.
    pub profiles: HashMap<ProfileId, EngineId>,
    pub extensions: HashSet<Uuid>,
    pub without: BTreeSet<FilePart>,
    /// So much room it takes, as the file tells.
    pub bytes: u64,
}

impl Wanted {
    /// `data`: of the profiles that bring some. `extensions`: the folders of those that are not here
    /// yet.
    pub fn new(
        luggage: &Luggage,
        data: &[Data],
        extensions: HashSet<Uuid>,
        without: BTreeSet<FilePart>,
    ) -> Self {
        let has_downloads = !without.contains(&FilePart::Downloads);
        let of_profile = |data: &Data| match data.downloads {
            Some(downloads) if !has_downloads => data.bytes.saturating_sub(downloads),
            _ => data.bytes,
        };
        let of_extensions = luggage.extensions.iter();
        let of_extensions = of_extensions
            .filter(|it| extensions.contains(&it.folder))
            .map(|it| it.card.size);
        let bytes = data.iter().map(of_profile).chain(of_extensions);
        let cards = luggage.profiles.iter().map(PackedProfile::card);
        let has_data = |id| data.iter().any(|data| data.profile_id == id);
        Self {
            bytes: bytes.fold(0, u64::saturating_add),
            profiles: cards
                .filter(|card| has_data(card.id))
                .map(|card| (card.id, card.engine.clone()))
                .collect(),
            extensions,
            without,
        }
    }
}

/// Unpacks what is wanted into the new folder `into`, and reads the file to its end: only then is
/// it certain that nobody has changed it.
pub fn bring_out(
    path: &Path,
    password: &str,
    wanted: &Wanted,
    into: PathBuf,
    hears: Hears<'_>,
) -> Result<Brought, TransferProblem> {
    let whole = path.metadata().map_or(0, |file| file.len());
    let into = Brought(into);
    std::fs::create_dir_all(&into.0)?;
    crate::seal::files::make_sure_of_room(&into.0, wanted.bytes)
        .map_err(|_| TransferProblem::NoRoom)?;
    let is_wanted = |name: &str| {
        let (kind, rest) = name.split_once('/')?;
        let (id, inside) = rest.split_once('/').unwrap_or((rest, ""));
        if kind == EXTENSIONS {
            return Some(wanted.extensions.contains(&id.parse().ok()?));
        }
        let engine = wanted.profiles.get(&id.parse().ok()?)?;
        Some(match kind {
            DATA => !stays_behind(engine, inside, &wanted.without),
            kind => kind == SEALED,
        })
    };
    let mut is_first = true;
    let mut done = 0;
    folder::read_parts(open(path, password)?, &mut |part| {
        let (size, is_about) = (part.size, std::mem::take(&mut is_first));
        if !is_about && is_wanted(&part.name) == Some(true) {
            part.put_below(&into.0, &mut |of_part| hears(done + of_part, whole))?;
        }
        done += size;
        if !hears(done, whole) {
            return Err(FolderProblem::Stopped);
        }
        Ok(true)
    })?;
    // The person may delete the file as soon as the profiles are here.
    flush(&into.0)?;
    Ok(into)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_is_wanted_only_for_what_comes() {
        let data = |bytes, downloads| Data {
            profile_id: ProfileId::new(),
            bytes,
            downloads,
            cookie_key: None,
        };
        let room = |data: &[Data], without: &[FilePart]| {
            let without = without.iter().copied().collect();
            Wanted::new(&Luggage::default(), data, HashSet::new(), without).bytes
        };
        let both = [data(100, Some(40)), data(10, None)];
        assert_eq!(room(&both, &[]), 110);
        assert_eq!(room(&both, &[FilePart::Downloads]), 70);
        assert_eq!(room(&both[1..], &[]), 10);
        // The file may come from anybody.
        assert_eq!(room(&[data(u64::MAX, None), data(1, None)], &[]), u64::MAX);
        assert_eq!(room(&[data(1, Some(2))], &[FilePart::Downloads]), 0);
    }
}
