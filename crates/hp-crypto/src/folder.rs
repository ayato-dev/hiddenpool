//! A folder inside a stream (09 §4.5): what is packed, and what may come out of it again.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tar::{Archive, Builder, EntryType, Header};
use zeroize::Zeroizing;

/// Under this name the settings of the profile lie before its files.
const SETTINGS: &str = "profile.json";
const FILES: &str = "files";
/// Seconds of a TAR are too coarse: Firefox compares the time of its files.
const CHANGED: &str = "mtime";
const LONGEST_SETTINGS: u64 = 16 << 20;

#[derive(Debug, thiserror::Error)]
pub enum FolderProblem {
    #[error(transparent)]
    Io(#[from] io::Error),
    /// Nothing may be lost in silence.
    #[error("a file has a name that cannot be written down")]
    Name,
    #[error("a file changes while it is read")]
    Busy,
    #[error("the archive wants to write outside of the folder")]
    Outside,
    #[error("the archive is not laid out like a profile")]
    Unknown,
    #[error("the person does not want it any more")]
    Stopped,
}

/// Hears how many bytes are done, and answers whether to go on.
pub type Progress<'a> = &'a mut dyn FnMut(u64) -> bool;

fn tell(progress: &mut dyn FnMut(u64) -> bool, done: u64) -> Result<(), FolderProblem> {
    progress(done).then_some(()).ok_or(FolderProblem::Stopped)
}

/// What a folder weighs without what is left out.
pub fn weigh(folder: &Path, is_left_out: &dyn Fn(&str) -> bool) -> Result<u64, FolderProblem> {
    let mut size = 0;
    walk(folder, is_left_out, &mut |_, path| {
        let about = path.metadata()?;
        size += if about.is_file() { about.len() } else { 0 };
        Ok(())
    })?;
    Ok(size)
}

/// Visits folders and files, a folder before what is in it. The names have `/` in them. Links
/// are not followed: they could lead all over the disk. A folder that is not there is empty.
fn walk(
    folder: &Path,
    is_left_out: &dyn Fn(&str) -> bool,
    visit: &mut dyn FnMut(&str, &Path) -> Result<(), FolderProblem>,
) -> Result<(), FolderProblem> {
    let mut rest = Vec::new();
    if folder.exists() {
        rest.push((folder.to_path_buf(), String::new()));
    }
    while let Some((folder, prefix)) = rest.pop() {
        let mut entries: Vec<_> = fs::read_dir(&folder)?.collect::<Result<_, _>>()?;
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            let name = entry.file_name();
            let name = name.to_str().ok_or(FolderProblem::Name)?;
            let name = format!("{prefix}{name}");
            let kind = entry.file_type()?;
            if is_left_out(&name) || !(kind.is_file() || kind.is_dir()) {
                continue;
            }
            visit(&name, &entry.path())?;
            if kind.is_dir() {
                rest.push((entry.path(), format!("{name}/")));
            }
        }
    }
    Ok(())
}

/// Counts what really comes out of a file.
struct Counted<R>(R, u64);

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let length = self.0.read(into)?;
        self.1 += length as u64;
        Ok(length)
    }
}

/// Writes the settings and the folder into the stream. Nobody may change the folder meanwhile.
pub fn pack<W: Write>(
    settings: &[u8],
    folder: &Path,
    is_left_out: &dyn Fn(&str) -> bool,
    into: W,
    progress: Progress<'_>,
) -> Result<W, FolderProblem> {
    let mut archive = Builder::new(into);
    let mut header = plain(EntryType::Regular, settings.len() as u64);
    archive.append_data(&mut header, SETTINGS, settings)?;
    let mut done = 0;
    walk(folder, is_left_out, &mut |name, path| {
        let inside = format!("{FILES}/{name}");
        let about = path.metadata()?;
        if about.is_dir() {
            archive.append_data(&mut plain(EntryType::Directory, 0), inside, io::empty())?;
            return Ok(());
        }
        let length = about.len();
        if let Ok(changed) = about.modified()?.duration_since(UNIX_EPOCH) {
            let changed = format!("{}.{:09}", changed.as_secs(), changed.subsec_nanos());
            archive.append_pax_extensions([(CHANGED, changed.as_bytes())])?;
        }
        let mut content = Counted(File::open(path)?.take(length), 0);
        archive.append_data(&mut plain(EntryType::Regular, length), inside, &mut content)?;
        if content.1 != length {
            return Err(FolderProblem::Busy);
        }
        done += length;
        tell(progress, done)
    })?;
    Ok(archive.into_inner()?)
}

fn plain(kind: EntryType, size: u64) -> Header {
    let mut header = Header::new_gnu();
    header.set_entry_type(kind);
    header.set_size(size);
    header.set_mode(0o644);
    header
}

/// Writes the files into the empty `folder` and gives the settings back.
pub fn unpack(
    from: impl Read,
    folder: &Path,
    progress: Progress<'_>,
) -> Result<Zeroizing<Vec<u8>>, FolderProblem> {
    let mut archive = Archive::new(from);
    let mut settings = None;
    let mut done = 0;
    for entry in archive.entries()? {
        let mut entry = entry?;
        let name = String::from_utf8(entry.path_bytes().into_owned());
        let name = name.map_err(|_| FolderProblem::Name)?;
        let size = entry.size();
        if settings.is_none() {
            // They always come first, so nothing is written for a stranger's archive.
            if name != SETTINGS || size > LONGEST_SETTINGS {
                return Err(FolderProblem::Unknown);
            }
            let mut content = Zeroizing::new(Vec::new());
            entry.read_to_end(&mut content)?;
            settings = Some(content);
            continue;
        }
        let path = folder.join(inside(&name)?);
        match entry.header().entry_type() {
            EntryType::Directory => fs::create_dir_all(path)?,
            EntryType::Regular => {
                let changed = changed(&mut entry)?;
                let mut file = File::create_new(path)?;
                io::copy(&mut entry, &mut file)?;
                if let Some(changed) = changed {
                    file.set_modified(changed)?;
                }
                done += size;
                tell(progress, done)?;
            }
            _ => return Err(FolderProblem::Unknown),
        }
    }
    settings.ok_or(FolderProblem::Unknown)
}

fn changed(entry: &mut tar::Entry<'_, impl Read>) -> io::Result<Option<SystemTime>> {
    let Some(extensions) = entry.pax_extensions()? else {
        return Ok(None);
    };
    let found = extensions
        .flatten()
        .find(|one| one.key_bytes() == CHANGED.as_bytes());
    let text = found.and_then(|one| one.value().ok().map(str::to_owned));
    Ok(text.and_then(|text| {
        let (seconds, rest) = text.split_once('.')?;
        let changed = Duration::new(seconds.parse().ok()?, rest.parse().ok()?);
        UNIX_EPOCH.checked_add(changed)
    }))
}

/// The path below the folder of the profile. An archive may come from somebody else.
fn inside(name: &str) -> Result<PathBuf, FolderProblem> {
    let rest = name
        .strip_prefix(FILES)
        .and_then(|rest| rest.strip_prefix('/'));
    let path = PathBuf::from(rest.ok_or(FolderProblem::Unknown)?);
    let is_below = path
        .components()
        .all(|part| matches!(part, Component::Normal(_)));
    // After a colon Windows expects a stream of the file.
    if !is_below || path.as_os_str().is_empty() || name.contains([':', '\\', '\0']) {
        return Err(FolderProblem::Outside);
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(folder: &Path, name: &str, content: &[u8]) {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn packed(folder: &Path, is_left_out: &dyn Fn(&str) -> bool) -> Vec<u8> {
        pack(b"{}", folder, is_left_out, Vec::new(), &mut |_| true).unwrap()
    }

    #[test]
    fn a_folder_comes_back_as_it_was() {
        let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let long = format!("browser/{}/{}.ldb", "д".repeat(90), "x".repeat(120));
        write(from.path(), "browser/Default/Cookies", b"cookies");
        write(from.path(), &long, b"");
        write(from.path(), "browser/Cache/one", b"cache");
        fs::create_dir(from.path().join("browser/Empty")).unwrap();
        let cookies = from.path().join("browser/Default/Cookies");
        let moment = UNIX_EPOCH + Duration::new(1_797_975_000, 123_456_700);
        let file = File::options().write(true).open(&cookies).unwrap();
        file.set_modified(moment).unwrap();
        drop(file);

        let is_cache = |name: &str| name == "browser/Cache";
        assert_eq!(weigh(from.path(), &is_cache).unwrap(), 7);
        let archive = packed(from.path(), &is_cache);
        let settings = unpack(&archive[..], to.path(), &mut |_| true).unwrap();
        assert_eq!(&**settings, b"{}");
        let there = |name: &str| to.path().join(name);
        assert_eq!(
            fs::read(there("browser/Default/Cookies")).unwrap(),
            b"cookies"
        );
        let changed = there("browser/Default/Cookies").metadata().unwrap();
        assert_eq!(changed.modified().unwrap(), moment);
        assert!(there(&long).exists() && there("browser/Empty").is_dir());
        assert!(!there("browser/Cache").exists());
    }

    #[test]
    fn nothing_gets_out_of_the_folder() {
        for name in [
            "files/../x",
            "files//x",
            "files/C:/x",
            "files/a:b",
            "files/a\\..\\x",
            "files/",
            "x",
            "/files/x",
            "files/./x",
        ] {
            assert!(inside(name).is_err(), "{name}");
        }
        assert_eq!(inside("files/browser/a").unwrap(), Path::new("browser/a"));
    }

    #[test]
    fn a_person_can_stop_it() {
        let folder = tempfile::tempdir().unwrap();
        write(folder.path(), "a", b"1");
        let stopped = pack(b"", folder.path(), &|_| false, io::sink(), &mut |_| false);
        assert!(matches!(stopped, Err(FolderProblem::Stopped)));
        let archive = packed(folder.path(), &|_| false);
        let into = tempfile::tempdir().unwrap();
        let stopped = unpack(&archive[..], into.path(), &mut |_| false);
        assert!(matches!(stopped, Err(FolderProblem::Stopped)));
    }

    #[test]
    fn an_archive_of_something_else_is_refused_before_anything_is_written() {
        let into = tempfile::tempdir().unwrap();
        let mut other = Builder::new(Vec::new());
        other
            .append_data(&mut plain(EntryType::Regular, 1), "files/a", &b"1"[..])
            .unwrap();
        let other = other.into_inner().unwrap();
        let refused = unpack(&other[..], into.path(), &mut |_| true);
        assert!(matches!(refused, Err(FolderProblem::Unknown)));
        assert_eq!(fs::read_dir(into.path()).unwrap().count(), 0);
    }
}
