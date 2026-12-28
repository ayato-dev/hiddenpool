//! The files of a sealed profile on the disk (09 §7). All of it is blocking work.
//!
//! The data of the browser lie in the folder of the profile while it is open, and in one archive
//! beside it while it is not. An archive counts only when the database knows its number.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use hp_crypto::archive::{self, ArchiveProblem, HEADER_BYTES, Header, Reader, Writer};
use hp_crypto::envelope::{DataKey, Envelope, KeyId};
use hp_crypto::folder::{self, FolderProblem};
use hp_domain::ProfileId;
use hp_domain::session::SealProblem;
use hp_platform::files::{patiently, remove_folder};
use hp_platform::held::tells_of_holder;
use hp_store::Written;
use serde_json::Value;
use zeroize::Zeroizing;

use crate::profiles::ProfileFolders;

/// The disk must not be filled to the last byte: Windows and the browsers need some too.
const SPARE: u64 = 256 << 20;

/// Hears how much is done of how much, and answers whether to go on.
pub type Progress<'a> = &'a mut dyn FnMut(u64, u64) -> bool;

fn problem(error: &io::Error) -> SealProblem {
    match archive::problem_in(error) {
        Some(ArchiveProblem::Newer) => return SealProblem::Newer,
        Some(_) => return SealProblem::Damaged,
        None => {}
    }
    match error.kind() {
        io::ErrorKind::NotFound => SealProblem::Missing,
        io::ErrorKind::StorageFull => SealProblem::NoRoom,
        io::ErrorKind::PermissionDenied | io::ErrorKind::ResourceBusy => SealProblem::Busy,
        _ if tells_of_holder(error) => SealProblem::Busy,
        _ => {
            tracing::error!(%error, "the data of a profile are neither sealed nor opened");
            SealProblem::Disk
        }
    }
}

fn of_folder(error: FolderProblem) -> SealProblem {
    match error {
        FolderProblem::Io(error) => problem(&error),
        FolderProblem::Busy => SealProblem::Busy,
        FolderProblem::Stopped => SealProblem::Stopped,
        FolderProblem::Name => SealProblem::Name,
        FolderProblem::Outside | FolderProblem::Unknown => SealProblem::Damaged,
    }
}

pub fn make_sure_of_room(at: &Path, wanted: u64) -> Result<(), SealProblem> {
    let free = hp_platform::os::free_space(at);
    match free {
        Some(free) if free < wanted.saturating_add(SPARE) => Err(SealProblem::NoRoom),
        _ => Ok(()),
    }
}

/// What a new archive says of itself and what goes into it besides the files.
pub struct Contents<'a> {
    pub envelope: Envelope,
    pub generation: u64,
    pub now: i64,
    pub settings: &'a [u8],
    /// Caches and the like, which the browser makes again.
    pub is_left_out: &'a dyn Fn(&str) -> bool,
}

/// Chromium binds the key of its cookies to this computer. The archive has it in a way that
/// opens on another one as well.
const COOKIE_KEY: &str = "cookie_key";

fn with_cookie_key(settings: &[u8], folder: &Path) -> Zeroizing<Vec<u8>> {
    let with = || {
        let key = hp_engines::cookie_key(folder)?;
        let mut settings: Value = serde_json::from_slice(settings).ok()?;
        let text = BASE64_STANDARD.encode(&*key);
        settings
            .as_object_mut()?
            .insert(COOKIE_KEY.to_owned(), text.into());
        serde_json::to_vec(&settings).ok()
    };
    Zeroizing::new(with().unwrap_or_else(|| settings.to_vec()))
}

/// Nothing happens where the browser can read its own copy of the key.
fn bind_cookies(settings: &[u8], folder: &Path) -> io::Result<()> {
    let settings: Value = serde_json::from_slice(settings).unwrap_or_default();
    let key = settings[COOKIE_KEY].as_str();
    match key.and_then(|key| BASE64_STANDARD.decode(key).ok()) {
        Some(key) => hp_engines::bind_cookie_key(folder, &Zeroizing::new(key)),
        None => Ok(()),
    }
}

/// Seals the folder of the profile into a new archive. The folder stays, and so does the
/// archive before it: they go when the database knows of the new one.
pub fn pack(
    folders: &ProfileFolders,
    id: ProfileId,
    key: &DataKey,
    contents: &Contents<'_>,
    progress: Progress<'_>,
) -> Result<Written, SealProblem> {
    let folder = folders.path(id);
    let look = || folder::look(&folder, contents.is_left_out).map_err(of_folder);
    let before = look()?;
    let open_bytes = before.bytes;
    let settings = with_cookie_key(contents.settings, &folder);
    // Writing is a half of the work, reading it again the other.
    let whole = open_bytes * 2;
    let archive_bytes = write_new(folders, id, key, contents, open_bytes, |writer| {
        let mut half = |done| progress(done, whole);
        folder::pack(&settings, &folder, contents.is_left_out, writer, &mut half).map_err(of_folder)
    })?;
    let mut half = |done: u64| progress(open_bytes + done.min(open_bytes), whole);
    settle(folders, id, contents.generation, key, &mut half)?;
    if look()? != before {
        // A program with a document from the browser has saved it meanwhile.
        let _ = fs::remove_file(folders.archive(id, contents.generation, WHOLE));
        return Err(SealProblem::Busy);
    }
    Ok(Written {
        generation: contents.generation,
        archive_bytes,
        open_bytes,
    })
}

/// Writes the same data under another key, without a byte of them in the open on the disk.
pub fn change_key(
    folders: &ProfileFolders,
    id: ProfileId,
    old: (u64, &DataKey),
    new: &DataKey,
    contents: &Contents<'_>,
    progress: Progress<'_>,
) -> Result<Written, SealProblem> {
    let (generation, old_key) = old;
    let old = File::open(folders.archive(id, generation, WHOLE)).map_err(|e| problem(&e))?;
    let size = old.metadata().map_err(|e| problem(&e))?.len();
    let (_, mut old) = Reader::new(BufReader::new(old), old_key).map_err(|e| problem(&e))?;
    let whole = size * 2;
    let mut open_bytes = 0;
    let archive_bytes = write_new(folders, id, new, contents, size, |mut writer| {
        let mut piece = Zeroizing::new(vec![0; 256 * 1024]);
        loop {
            let length = old.read(&mut piece).map_err(|e| problem(&e))?;
            if length == 0 {
                return Ok(writer);
            }
            writer
                .write_all(&piece[..length])
                .map_err(|e| problem(&e))?;
            open_bytes += length as u64;
            if !progress(open_bytes, whole) {
                return Err(SealProblem::Stopped);
            }
        }
    })?;
    if is_foreign(folders, id, generation) {
        mark_foreign(folders, id, contents.generation).map_err(|e| problem(&e))?;
    }
    let mut half = |done: u64| progress(size + done.min(size), whole);
    settle(folders, id, contents.generation, new, &mut half)?;
    Ok(Written {
        generation: contents.generation,
        archive_bytes,
        open_bytes,
    })
}

/// The endings of an archive that is being written, of a whole one, and of one that is not looked at
/// any more.
const NEW: &str = "hpa.new";
pub const WHOLE: &str = "hpa";
const SPARED: &str = "hpa.old";
/// Beside an archive that has come in a file. Nobody can look into it without its password, so what
/// the browser may have of it is judged when it is opened.
const FOREIGN: &str = "hpa.foreign";

/// To be called before the archive gets its place.
pub fn mark_foreign(folders: &ProfileFolders, id: ProfileId, generation: u64) -> io::Result<()> {
    File::create(folders.archive(id, generation, FOREIGN))?.sync_all()
}

fn is_foreign(folders: &ProfileFolders, id: ProfileId, generation: u64) -> bool {
    folders.archive(id, generation, FOREIGN).exists()
}

type Sink = Writer<BufWriter<File>>;

/// Answers with the size of the new archive. It does not have its right name yet.
fn write_new(
    folders: &ProfileFolders,
    id: ProfileId,
    key: &DataKey,
    contents: &Contents<'_>,
    expected: u64,
    fill: impl FnOnce(Sink) -> Result<Sink, SealProblem>,
) -> Result<u64, SealProblem> {
    let archives = folders.archives(id);
    fs::create_dir_all(&archives).map_err(|e| problem(&e))?;
    make_sure_of_room(&archives, expected + expected / 64)?;
    let path = folders.archive(id, contents.generation, NEW);
    // Of another archive that had this number.
    remove_file(&folders.archive(id, contents.generation, FOREIGN)).map_err(|e| problem(&e))?;
    let written = (|| {
        let file = File::create(&path).map_err(|e| problem(&e))?;
        let header = Header {
            envelope: contents.envelope.clone(),
            generation: contents.generation,
            sealed_at: contents.now,
        };
        let writer = Writer::new(BufWriter::new(file), &header, key).map_err(|e| problem(&e))?;
        let file = fill(writer)?.finish().map_err(|e| problem(&e))?;
        let file = file.into_inner().map_err(|e| problem(e.error()))?;
        file.sync_all().map_err(|e| problem(&e))?;
        Ok(file.metadata().map_err(|e| problem(&e))?.len())
    })();
    if written.is_err() {
        // What is half written only takes the room.
        let _ = fs::remove_file(path);
    }
    written
}

/// Reads the archive to its end. Only then may anything older be thrown away.
fn check(
    path: &Path,
    key: &DataKey,
    progress: &mut dyn FnMut(u64) -> bool,
) -> Result<(), SealProblem> {
    let file = File::open(path).map_err(|e| problem(&e))?;
    let (_, mut reader) = Reader::new(BufReader::new(file), key).map_err(|e| problem(&e))?;
    let mut piece = Zeroizing::new(vec![0; 256 * 1024]);
    let mut done = 0;
    loop {
        let length = reader.read(&mut piece).map_err(|e| problem(&e))?;
        if length == 0 {
            return Ok(());
        }
        done += length as u64;
        if !progress(done) {
            return Err(SealProblem::Stopped);
        }
    }
}

/// Gives the new archive its name when all of it can be read. Otherwise nothing is left of it: the
/// database does not know its number yet.
fn settle(
    folders: &ProfileFolders,
    id: ProfileId,
    generation: u64,
    key: &DataKey,
    progress: &mut dyn FnMut(u64) -> bool,
) -> Result<(), SealProblem> {
    let [new, whole] = [NEW, WHOLE].map(|ending| folders.archive(id, generation, ending));
    let settled = check(&new, key, progress).and_then(|()| {
        patiently(|| fs::rename(&new, &whole))
            // The name has to reach the disk as well, before the database speaks of it.
            .and_then(|()| patiently(|| File::options().write(true).open(&whole)?.sync_all()))
            .map_err(|e| problem(&e))
    });
    if settled.is_err() {
        for archive in [new, whole] {
            let _ = fs::remove_file(archive);
        }
    }
    settled
}

/// Unpacks an archive into the folder of the profile, all of it or nothing.
pub fn unpack(
    folders: &ProfileFolders,
    id: ProfileId,
    generation: u64,
    key: &DataKey,
    open_bytes: u64,
    progress: Progress<'_>,
) -> Result<(), SealProblem> {
    let half = folders.opening(id);
    remove_folder(&half).map_err(|e| problem(&e))?;
    let unpacked = (|| {
        fs::create_dir_all(&half).map_err(|e| problem(&e))?;
        // A profile nobody has opened yet has no archive.
        if generation > 0 {
            make_sure_of_room(&half, open_bytes)?;
            let file = File::open(folders.archive(id, generation, WHOLE));
            let file = BufReader::new(file.map_err(|e| problem(&e))?);
            let (_, reader) = Reader::new(file, key).map_err(|e| problem(&e))?;
            let mut done = |done| progress(done, open_bytes);
            let settings = folder::unpack(reader, &half, &mut done).map_err(of_folder)?;
            if is_foreign(folders, id, generation) {
                hp_engines::keep_only_data(&half).map_err(|e| problem(&e))?;
            }
            bind_cookies(&settings, &half).map_err(|e| problem(&e))?;
            // From now on they count instead of the archive, even when the power fails.
            patiently(|| folder::flush(&half)).map_err(of_folder)?;
        }
        patiently(|| fs::rename(&half, folders.path(id))).map_err(|e| problem(&e))
    })();
    if unpacked.is_err()
        && let Err(error) = patiently(|| remove_folder(&half))
    {
        tracing::error!(profile = %id, %error, "open data stay beside a sealed profile");
    }
    unpacked
}

/// Waits until what lies in the open is on the disk, whatever it is that has written it.
pub fn flush_open(folders: &ProfileFolders, id: ProfileId) -> Result<(), SealProblem> {
    patiently(|| folder::flush(&folders.path(id))).map_err(of_folder)
}

/// What an archive says of itself, and its size.
fn header(folders: &ProfileFolders, id: ProfileId, generation: u64) -> io::Result<(Header, u64)> {
    let file = File::open(folders.archive(id, generation, WHOLE))?;
    let size = file.metadata()?.len();
    let (header, _) = Header::read(&mut BufReader::with_capacity(HEADER_BYTES, file))?;
    if header.generation != generation {
        return Err(ArchiveProblem::NotOne.into());
    }
    Ok((header, size))
}

/// The numbers of the archives that belong to this key, the newest first.
pub fn own(folders: &ProfileFolders, id: ProfileId, key: KeyId) -> Vec<u64> {
    let mut own = numbers(folders, id);
    own.retain(|generation| {
        let header = header(folders, id, *generation);
        header.is_ok_and(|(header, _)| header.envelope.key_id == key)
    });
    own
}

/// The number of the archive to open. The database may be older than the files, so it is the newest
/// that belongs to this key.
pub fn find(folders: &ProfileFolders, id: ProfileId, key: KeyId) -> Option<u64> {
    own(folders, id, key).first().copied()
}

/// The number of the archive to open; 0 when nobody has opened the profile yet. `known`: the one the
/// database knows of.
pub fn to_open(
    folders: &ProfileFolders,
    id: ProfileId,
    known: u64,
    key: KeyId,
) -> Result<u64, SealProblem> {
    match find(folders, id, key) {
        Some(newest) => Ok(newest),
        None if known == 0 && unknown(folders, id, None)?.is_none() => Ok(0),
        // An empty profile in the place of data would hide that they are gone.
        None => Err(SealProblem::Missing),
    }
}

/// What the newest archive says of itself, if it belongs to another key than the one that is `known`:
/// then the database is older than it is. Data in the open are newer than any archive, so with them
/// it does not matter.
pub fn unknown(
    folders: &ProfileFolders,
    id: ProfileId,
    known: Option<KeyId>,
) -> Result<Option<(Header, u64)>, SealProblem> {
    let numbers = numbers(folders, id);
    let Some(newest) = numbers.first().filter(|_| !folders.path(id).exists()) else {
        return Ok(None);
    };
    let (header, size) = header(folders, id, *newest).map_err(|e| problem(&e))?;
    Ok((Some(header.envelope.key_id) != known).then_some((header, size)))
}

/// What the archive carries of the profile besides its files.
pub fn settings(
    folders: &ProfileFolders,
    id: ProfileId,
    generation: u64,
    key: &DataKey,
) -> Result<Zeroizing<Vec<u8>>, SealProblem> {
    let file = File::open(folders.archive(id, generation, WHOLE)).map_err(|e| problem(&e))?;
    let (_, reader) = Reader::new(BufReader::new(file), key).map_err(|e| problem(&e))?;
    folder::settings(reader).map_err(of_folder)
}

/// Of all whole archives, the newest first.
fn numbers(folders: &ProfileFolders, id: ProfileId) -> Vec<u64> {
    let entries = fs::read_dir(folders.archives(id))
        .into_iter()
        .flatten()
        .flatten();
    let number = |name: &str| name.strip_suffix(WHOLE)?.strip_suffix('.')?.parse().ok();
    let numbers = entries.filter_map(|entry| number(entry.file_name().to_str()?));
    let mut numbers: Vec<u64> = numbers.collect();
    numbers.sort_unstable_by(|one, other| other.cmp(one));
    numbers
}

/// The number of the next archive. `known`: the last one the database knows.
pub fn next(folders: &ProfileFolders, id: ProfileId, known: u64) -> u64 {
    let newest = numbers(folders, id).first().copied();
    newest.unwrap_or(0).max(known) + 1
}

/// Archives beside a profile without a password are from a time its database does not remember, and
/// may have what is nowhere else. Out of the way of the next ones they stay as long as the profile.
pub fn spare(folders: &ProfileFolders, id: ProfileId, now: i64) -> Result<(), SealProblem> {
    for generation in numbers(folders, id) {
        let archive = folders.archive(id, generation, WHOLE);
        let spared = archive.with_file_name(format!("{generation}-{now}.{SPARED}"));
        fs::rename(archive, spared).map_err(|e| problem(&e))?;
        tracing::warn!(profile = %id, "an archive nobody knows of is put aside");
    }
    Ok(())
}

/// Every archive but those with these numbers and those that are [`spare`]d.
fn others(
    folders: &ProfileFolders,
    id: ProfileId,
    numbers: &[u64],
) -> impl Iterator<Item = PathBuf> + use<> {
    let kept = |number: &u64| [WHOLE, FOREIGN].map(|ending| folders.archive(id, *number, ending));
    let kept: Vec<_> = numbers.iter().flat_map(kept).collect();
    let entries = fs::read_dir(folders.archives(id)).into_iter().flatten();
    let is_spared = |path: &Path| path.to_string_lossy().ends_with(SPARED);
    let paths = entries.flatten().map(|entry| entry.path());
    paths.filter(move |path| !kept.contains(path) && !is_spared(path))
}

/// Takes the [`others`] away.
pub fn keep_only(folders: &ProfileFolders, id: ProfileId, numbers: &[u64]) {
    for path in others(folders, id, numbers) {
        if let Err(error) = fs::remove_file(path) {
            tracing::info!(profile = %id, %error, "an old archive stays until the next one is made");
        }
    }
}

/// Takes the open data away. What is held in one place does not keep what lies in the other.
pub fn drop_open(folders: &ProfileFolders, id: ProfileId) -> Result<(), SealProblem> {
    let dropped = folders.throw_away(&folders.path(id));
    let dropped = dropped.map_err(|e| problem(&e));
    drop_half(folders, id).and(dropped)
}

/// Takes away what was not unpacked to its end. All of it is in the archive.
pub fn drop_half(folders: &ProfileFolders, id: ProfileId) -> Result<(), SealProblem> {
    patiently(|| remove_folder(&folders.opening(id))).map_err(|e| problem(&e))
}

fn remove_file(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// All archives of a profile whose data lie in the open for good.
pub fn drop_archives(folders: &ProfileFolders, id: ProfileId) -> Result<(), SealProblem> {
    for archive in others(folders, id, &[]) {
        patiently(|| fs::remove_file(&archive)).map_err(|e| problem(&e))?;
    }
    // It stays while something is in it.
    let _ = fs::remove_dir(folders.archives(id));
    Ok(())
}

#[cfg(test)]
mod tests {
    use hp_crypto::Key;
    use hp_crypto::password::Effort;

    use super::*;

    struct Desk {
        _root: tempfile::TempDir,
        folders: ProfileFolders,
        id: ProfileId,
        key: DataKey,
        envelope: Envelope,
    }

    impl Desk {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let key = DataKey::random().unwrap();
            Self {
                folders: ProfileFolders::new(root.path().to_path_buf()),
                _root: root,
                id: ProfileId::new(),
                envelope: wrapped(&key),
                key,
            }
        }

        fn contents(&self, generation: u64) -> Contents<'static> {
            Contents {
                envelope: self.envelope.clone(),
                generation,
                now: 1,
                settings: b"{}",
                is_left_out: &|name| name == "browser/Cache",
            }
        }

        fn write(&self, name: &str, content: &[u8]) {
            let path = self.folders.path(self.id).join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }

        fn read(&self, name: &str) -> Option<Vec<u8>> {
            fs::read(self.folders.path(self.id).join(name)).ok()
        }

        fn pack(&self, generation: u64) -> Result<Written, SealProblem> {
            let contents = self.contents(generation);
            pack(&self.folders, self.id, &self.key, &contents, &mut |_, _| {
                true
            })
        }

        fn unpack(&self, generation: u64) -> Result<(), SealProblem> {
            unpack(
                &self.folders,
                self.id,
                generation,
                &self.key,
                0,
                &mut |_, _| true,
            )
        }
    }

    fn wrapped(key: &DataKey) -> Envelope {
        let effort = Effort {
            memory_kib: 64,
            passes: 1,
            lanes: 1,
            salt: [7; 16],
        };
        Envelope::new(effort, &Key::random().unwrap(), key).unwrap()
    }

    #[test]
    fn the_data_come_back_from_the_archive_without_the_caches() {
        let desk = Desk::new();
        desk.write("browser/Cookies", b"cookies");
        desk.write("browser/Cache/a", b"cache");
        let written = desk.pack(1).unwrap();
        assert_eq!((written.generation, written.open_bytes), (1, 7));
        drop_open(&desk.folders, desk.id).unwrap();
        assert_eq!(desk.read("browser/Cookies"), None);
        // Nothing of them can be read in the archive.
        let archive = fs::read(desk.folders.archive(desk.id, 1, WHOLE)).unwrap();
        assert!(!archive.windows(7).any(|part| part == b"cookies"));
        desk.unpack(1).unwrap();
        assert_eq!(desk.read("browser/Cookies").unwrap(), b"cookies");
        assert_eq!(desk.read("browser/Cache/a"), None);
    }

    /// The key of the cookies belongs to one computer; the archive can go to another.
    #[cfg(windows)]
    #[test]
    fn the_key_of_the_cookies_comes_back_on_another_computer() {
        let desk = Desk::new();
        let own = desk.folders.path(desk.id);
        fs::create_dir_all(own.join("browser")).unwrap();
        hp_engines::bind_cookie_key(&own, &[7; 32]).unwrap();
        desk.pack(1).unwrap();
        drop_open(&desk.folders, desk.id).unwrap();
        let archive = File::open(desk.folders.archive(desk.id, 1, WHOLE)).unwrap();
        let (_, reader) = Reader::new(archive, &desk.key).unwrap();
        let there = tempfile::tempdir().unwrap();
        let settings = folder::unpack(reader, there.path(), &mut |_| true).unwrap();
        // Somebody else is signed in to Windows there.
        let strange = br#"{"os_crypt":{"encrypted_key":"RFBBUEkBAAAA"}}"#;
        fs::write(there.path().join("browser/Local State"), strange).unwrap();
        assert!(hp_engines::cookie_key(there.path()).is_none());
        bind_cookies(&settings, there.path()).unwrap();
        assert_eq!(&**hp_engines::cookie_key(there.path()).unwrap(), [7; 32]);
    }

    #[test]
    fn a_profile_nobody_has_opened_is_an_empty_folder() {
        let desk = Desk::new();
        desk.unpack(0).unwrap();
        assert_eq!(fs::read_dir(desk.folders.path(desk.id)).unwrap().count(), 0);
        drop_open(&desk.folders, desk.id).unwrap();
        assert_eq!(desk.pack(1).unwrap().open_bytes, 0);
    }

    #[test]
    fn a_damaged_or_missing_archive_opens_nothing() {
        let desk = Desk::new();
        desk.write("browser/Cookies", b"cookies");
        desk.pack(1).unwrap();
        drop_open(&desk.folders, desk.id).unwrap();
        let path = desk.folders.archive(desk.id, 1, WHOLE);
        let mut archive = fs::read(&path).unwrap();
        let last = archive.len() - 1;
        archive[last] ^= 1;
        fs::write(&path, archive).unwrap();
        assert_eq!(desk.unpack(1), Err(SealProblem::Damaged));
        assert!(!desk.folders.path(desk.id).exists());
        assert!(!desk.folders.opening(desk.id).exists());
        assert_eq!(desk.unpack(2), Err(SealProblem::Missing));
    }

    #[test]
    fn nothing_lies_beside_a_profile_that_does_not_open() {
        let desk = Desk::new();
        desk.write("browser/Cookies", b"cookies");
        desk.pack(1).unwrap();
        // They cannot get to their place: something is there.
        assert!(desk.unpack(1).is_err());
        assert!(!desk.folders.opening(desk.id).exists());
        assert!(desk.read("browser/Cookies").is_some());
    }

    #[test]
    fn another_key_takes_the_data_over() {
        let mut desk = Desk::new();
        desk.write("browser/Cookies", b"cookies");
        desk.pack(1).unwrap();
        drop_open(&desk.folders, desk.id).unwrap();
        let new = DataKey::random().unwrap();
        desk.envelope = wrapped(&new);
        let (contents, old) = (desk.contents(2), (1, &desk.key));
        change_key(&desk.folders, desk.id, old, &new, &contents, &mut |_, _| {
            true
        })
        .unwrap();
        // Until the database speaks, the old one is still there.
        assert_eq!(find(&desk.folders, desk.id, desk.key.id), Some(1));
        keep_only(&desk.folders, desk.id, &[2]);
        assert_eq!(find(&desk.folders, desk.id, desk.key.id), None);
        desk.key = new;
        assert_eq!(find(&desk.folders, desk.id, desk.key.id), Some(2));
        desk.unpack(2).unwrap();
        assert_eq!(desk.read("browser/Cookies").unwrap(), b"cookies");
    }

    /// Nobody can look into it on its way, and another password does not make it ours.
    #[test]
    fn what_comes_from_elsewhere_is_looked_through_when_it_is_opened() {
        let mut desk = Desk::new();
        let open_and_read = |desk: &Desk, generation| {
            drop_open(&desk.folders, desk.id).unwrap();
            desk.unpack(generation).unwrap();
            let names = ["browser/cookies.sqlite", "browser/pkcs11.txt"];
            names.map(|name| desk.read(name).is_some())
        };
        for name in ["browser/cookies.sqlite", "browser/pkcs11.txt"] {
            desk.write(name, b"x");
        }
        desk.pack(1).unwrap();
        mark_foreign(&desk.folders, desk.id, 1).unwrap();
        let new = DataKey::random().unwrap();
        desk.envelope = wrapped(&new);
        let (contents, old) = (desk.contents(2), (1, &desk.key));
        change_key(&desk.folders, desk.id, old, &new, &contents, &mut |_, _| {
            true
        })
        .unwrap();
        desk.key = new;
        keep_only(&desk.folders, desk.id, &[2]);
        assert_eq!(open_and_read(&desk, 2), [true, false]);
        // What the browser writes here is ours, whatever had this number before.
        desk.write("browser/pkcs11.txt", b"own");
        mark_foreign(&desk.folders, desk.id, 3).unwrap();
        desk.pack(3).unwrap();
        assert_eq!(open_and_read(&desk, 3), [true, true]);
        drop_archives(&desk.folders, desk.id).unwrap();
        assert!(!desk.folders.archives(desk.id).exists());
    }

    #[test]
    fn nothing_is_left_of_an_archive_that_does_not_get_its_name() {
        let desk = Desk::new();
        desk.write("browser/Cookies", b"cookies");
        let taken = desk.folders.archive(desk.id, 1, WHOLE);
        fs::create_dir_all(taken.join("x")).unwrap();
        assert!(desk.pack(1).is_err());
        assert!(!desk.folders.archive(desk.id, 1, NEW).exists());
        assert!(desk.read("browser/Cookies").is_some());
    }

    #[test]
    fn a_person_can_stop_and_nothing_is_left_of_it() {
        let desk = Desk::new();
        desk.write("browser/Cookies", b"cookies");
        let contents = desk.contents(1);
        let stopped = pack(&desk.folders, desk.id, &desk.key, &contents, &mut |_, _| {
            false
        });
        assert_eq!(stopped, Err(SealProblem::Stopped));
        assert_eq!(numbers(&desk.folders, desk.id), [] as [u64; 0]);
        assert_eq!(
            fs::read_dir(desk.folders.archives(desk.id))
                .unwrap()
                .count(),
            0
        );
        assert!(desk.read("browser/Cookies").is_some());
    }
}
