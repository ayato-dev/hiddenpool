//! Folders inside a stream (09 §4.5): what is packed, and what may come out of it again.

use std::borrow::Cow;
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hp_platform::files::{self, is_safe_name};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use tar::{Archive, Builder, EntryType, Header};
use zeroize::Zeroizing;

/// Under this name the settings of the profile lie before its files.
const SETTINGS: &str = "profile.json";
const FILES: &str = "files";
/// Seconds of a TAR are too coarse: Firefox compares the time of its files.
const CHANGED: &str = "mtime";
const LONGEST_SETTINGS: u64 = 16 << 20;
/// So a name begins that Windows would not take. The rest of it is the name with `%`.
const ESCAPED: &str = "hp-escaped-";

#[derive(Debug, thiserror::Error)]
pub enum FolderProblem {
    #[error(transparent)]
    Io(io::Error),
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

impl From<io::Error> for FolderProblem {
    /// A person who stops the work does it in the middle of a file.
    fn from(error: io::Error) -> Self {
        error.downcast::<Self>().unwrap_or_else(Self::Io)
    }
}

/// Hears how many bytes are done, and answers whether to go on.
pub type Progress<'a> = &'a mut dyn FnMut(u64) -> bool;

/// What there is in a folder. It differs as soon as somebody has written there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    pub bytes: u64,
    /// Of the names, the sizes and the times of all that is in it.
    hash: u64,
}

/// What a folder weighs without what is left out.
pub fn weigh(folder: &Path, is_left_out: &dyn Fn(&str) -> bool) -> Result<u64, FolderProblem> {
    Ok(look(folder, is_left_out)?.bytes)
}

/// What there is in a folder besides what is left out.
pub fn look(folder: &Path, is_left_out: &dyn Fn(&str) -> bool) -> Result<Look, FolderProblem> {
    let (mut bytes, mut all) = (0, DefaultHasher::new());
    walk(folder, is_left_out, &mut |name, path| {
        let about = path.metadata()?;
        bytes += if about.is_file() { about.len() } else { 0 };
        (name, about.len(), about.modified()?).hash(&mut all);
        Ok(())
    })?;
    let hash = all.finish();
    Ok(Look { bytes, hash })
}

/// Waits until every file in the folder is on the disk.
pub fn flush(folder: &Path) -> Result<(), FolderProblem> {
    let mut files = Vec::new();
    walk(folder, &|_| false, &mut |_, path| {
        if path.is_file() {
            files.push(path.to_path_buf());
        }
        Ok(())
    })?;
    Ok(files::flush(&files)?)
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

/// Counts what really goes through it and tells about it.
struct Told<'a, R> {
    from: R,
    done: u64,
    before: u64,
    progress: Progress<'a>,
}

impl<R: Read> Read for Told<'_, R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let length = self.from.read(into)?;
        self.done += length as u64;
        if length > 0 && !(self.progress)(self.before + self.done) {
            return Err(io::Error::other(FolderProblem::Stopped));
        }
        Ok(length)
    }
}

/// Writes folders and single parts into one stream.
pub struct Packer<W: Write>(Builder<W>);

impl<W: Write> std::fmt::Debug for Packer<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Packer")
    }
}

impl<W: Write> Packer<W> {
    pub fn new(into: W) -> Self {
        Self(Builder::new(into))
    }

    pub fn put(&mut self, name: &str, content: &[u8]) -> Result<(), FolderProblem> {
        let mut header = plain(EntryType::Regular, content.len() as u64);
        Ok(self.0.append_data(&mut header, name, content)?)
    }

    /// Nobody may change the file meanwhile.
    pub fn put_file(
        &mut self,
        name: &str,
        path: &Path,
        progress: Progress<'_>,
    ) -> Result<(), FolderProblem> {
        self.put_after(name, path, 0, progress).map(|_| ())
    }

    /// Answers with the size of the file.
    fn put_after(
        &mut self,
        name: &str,
        path: &Path,
        before: u64,
        progress: Progress<'_>,
    ) -> Result<u64, FolderProblem> {
        let about = path.metadata()?;
        let length = about.len();
        if let Ok(changed) = about.modified()?.duration_since(UNIX_EPOCH) {
            let changed = format!("{}.{:09}", changed.as_secs(), changed.subsec_nanos());
            self.0
                .append_pax_extensions([(CHANGED, changed.as_bytes())])?;
        }
        let mut content = Told {
            from: File::open(path)?.take(length),
            done: 0,
            before,
            progress,
        };
        let mut header = plain(EntryType::Regular, length);
        self.0.append_data(&mut header, name, &mut content)?;
        if content.done != length {
            return Err(FolderProblem::Busy);
        }
        Ok(length)
    }

    /// Everything in the folder, with names that begin with `under`. Nobody may change it
    /// meanwhile.
    pub fn put_folder(
        &mut self,
        under: &str,
        folder: &Path,
        is_left_out: &dyn Fn(&str) -> bool,
        progress: Progress<'_>,
    ) -> Result<(), FolderProblem> {
        let mut done = 0;
        walk(folder, is_left_out, &mut |name, path| {
            let name: Vec<_> = name.split('/').map(escaped).collect();
            let inside = format!("{under}/{}", name.join("/"));
            if path.is_dir() {
                let mut header = plain(EntryType::Directory, 0);
                self.0.append_data(&mut header, inside, io::empty())?;
            } else {
                done += self.put_after(&inside, path, done, progress)?;
            }
            Ok(())
        })
    }

    pub fn finish(self) -> Result<W, FolderProblem> {
        Ok(self.0.into_inner()?)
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
    let mut packer = Packer::new(into);
    packer.put(SETTINGS, settings)?;
    packer.put_folder(FILES, folder, is_left_out, progress)?;
    packer.finish()
}

fn plain(kind: EntryType, size: u64) -> Header {
    let mut header = Header::new_gnu();
    header.set_entry_type(kind);
    header.set_size(size);
    header.set_mode(0o644);
    header
}

/// A file or a folder on its way out of a stream.
pub struct Part<'a> {
    /// With `/` in it. It may come from somebody else and is not a path yet.
    pub name: String,
    pub size: u64,
    is_folder: bool,
    changed: Option<SystemTime>,
    content: &'a mut dyn Read,
}

impl std::fmt::Debug for Part<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Part")
    }
}

impl Part<'_> {
    /// The whole of it, unless it is longer than anybody would expect.
    pub fn read(&mut self, longest: u64) -> Result<Zeroizing<Vec<u8>>, FolderProblem> {
        if self.is_folder || self.size > longest {
            return Err(FolderProblem::Unknown);
        }
        let mut content = Zeroizing::new(Vec::new());
        self.content.read_to_end(&mut content)?;
        Ok(content)
    }

    /// Writes it below `folder`, where nothing has its name yet.
    pub fn put_below(
        &mut self,
        folder: &Path,
        progress: Progress<'_>,
    ) -> Result<(), FolderProblem> {
        let path = folder.join(below(&self.name)?);
        if self.is_folder {
            return Ok(fs::create_dir_all(path)?);
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut file = File::create_new(path)?;
        let mut content = Told {
            from: &mut *self.content,
            done: 0,
            before: 0,
            progress,
        };
        io::copy(&mut content, &mut file)?;
        if let Some(changed) = self.changed {
            file.set_modified(changed)?;
        }
        Ok(())
    }
}

/// Shows the parts of a stream one after another, for as long as `visit` wants more. After the
/// last one the stream has been read to its end.
pub fn read_parts(
    from: impl Read,
    visit: &mut dyn FnMut(&mut Part<'_>) -> Result<bool, FolderProblem>,
) -> Result<(), FolderProblem> {
    let mut archive = Archive::new(from);
    for entry in archive.entries()? {
        let mut entry = entry?;
        let name = String::from_utf8(entry.path_bytes().into_owned());
        let is_folder = match entry.header().entry_type() {
            EntryType::Directory => true,
            EntryType::Regular => false,
            _ => return Err(FolderProblem::Unknown),
        };
        let mut part = Part {
            name: name.map_err(|_| FolderProblem::Name)?,
            size: entry.size(),
            is_folder,
            changed: changed(&mut entry)?,
            content: &mut entry,
        };
        if !visit(&mut part)? {
            return Ok(());
        }
    }
    // A TAR ends before the stream does, and the last piece of an encrypted one is checked
    // only when somebody reads it.
    io::copy(&mut archive.into_inner(), &mut io::sink())?;
    Ok(())
}

/// They always come first, so nothing is written for a stranger's archive.
fn read_settings(part: &mut Part<'_>) -> Result<Zeroizing<Vec<u8>>, FolderProblem> {
    if part.name != SETTINGS {
        return Err(FolderProblem::Unknown);
    }
    part.read(LONGEST_SETTINGS)
}

/// Only the settings, without a look at the files.
pub fn settings(from: impl Read) -> Result<Zeroizing<Vec<u8>>, FolderProblem> {
    let mut settings = None;
    read_parts(from, &mut |part| {
        settings = Some(read_settings(part)?);
        Ok(false)
    })?;
    settings.ok_or(FolderProblem::Unknown)
}

/// Writes the files into the empty `folder` and gives the settings back.
pub fn unpack(
    from: impl Read,
    folder: &Path,
    progress: Progress<'_>,
) -> Result<Zeroizing<Vec<u8>>, FolderProblem> {
    let mut settings = None;
    let mut done = 0;
    read_parts(from, &mut |part| {
        if settings.is_none() {
            settings = Some(read_settings(part)?);
            return Ok(true);
        }
        let rest = part.name.strip_prefix(FILES);
        let rest = rest.and_then(|rest| rest.strip_prefix('/'));
        part.name = rest.ok_or(FolderProblem::Unknown)?.to_owned();
        part.put_below(folder, &mut |of_part| progress(done + of_part))?;
        done += part.size;
        Ok(true)
    })?;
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
        let changed = Duration::from_secs(seconds.parse().ok()?);
        let changed = changed.checked_add(Duration::from_nanos(rest.parse().ok()?))?;
        UNIX_EPOCH.checked_add(changed)
    }))
}

/// The name as every system takes it.
fn escaped(name: &str) -> Cow<'_, str> {
    if is_safe_name(name) {
        return name.into();
    }
    format!("{ESCAPED}{}", utf8_percent_encode(name, NON_ALPHANUMERIC)).into()
}

/// An earlier version has written the names as they were.
fn unescaped(name: &str) -> Cow<'_, str> {
    let own = name.strip_prefix(ESCAPED);
    let own = own.and_then(|own| percent_decode_str(own).decode_utf8().ok());
    own.unwrap_or(name.into())
}

/// The path of a part below a folder. An archive may come from somebody else.
fn below(name: &str) -> Result<PathBuf, FolderProblem> {
    let name = name.strip_suffix('/').unwrap_or(name);
    let mut path = PathBuf::new();
    for name in name.split('/').map(unescaped) {
        if matches!(&*name, "" | "." | "..") || name.contains(['/', '\0']) {
            return Err(FolderProblem::Outside);
        }
        if cfg!(windows) {
            path.push(&*escaped(&name));
        } else {
            // A Mac takes all the others.
            path.push(&*name);
        }
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use std::path::Component;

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
        assert_eq!(&**settings(&archive[..]).unwrap(), b"{}");
        let settings = unpack(&archive[..], to.path(), &mut |_| true).unwrap();
        assert_eq!(&**settings, b"{}");
        flush(to.path()).unwrap();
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
            "../x",
            "a//x",
            "",
            "/",
            "/x",
            "./x",
            "a/./x",
            "a\0",
            "hp-escaped-%2E%2E/x",
            "hp-escaped-a%2F%2E%2E%2Fx",
            "hp-escaped-",
        ] {
            assert!(below(name).is_err(), "{name}");
        }
        for name in ["C:/x", "a:b", "a\\..\\x", "a./x", "a /x", "con", "a%b"] {
            let path = below(name).unwrap();
            let mut parts = path.components();
            assert!(parts.all(|part| {
                let Component::Normal(part) = part else {
                    return false;
                };
                cfg!(not(windows)) || is_safe_name(part.to_str().unwrap())
            }));
        }
        assert_eq!(below("browser/a").unwrap(), Path::new("browser/a"));
    }

    /// The archive of a Mac opens on Windows, and at home everything is called as before.
    #[test]
    fn a_name_only_a_mac_takes_is_escaped_on_its_way() {
        let names = ["a:b", "why?", "a.", "a ", "CON", "aux.js", "back\\slash"];
        for name in names {
            let there = escaped(name);
            assert!(is_safe_name(&there), "{there}");
            let here = if cfg!(windows) { &there } else { name };
            assert_eq!(below(&there).unwrap(), Path::new(here));
            assert_eq!(below(name).unwrap(), Path::new(here), "an earlier version");
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn a_folder_of_a_mac_comes_back_as_it_was() {
        let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        write(from.path(), "browser/a:b /why?", b"1");
        let archive = packed(from.path(), &|_| false);
        read_parts(&archive[..], &mut |part| {
            let mut names = part.name.trim_end_matches('/').split('/');
            assert!(names.all(is_safe_name), "{}", part.name);
            Ok(true)
        })
        .unwrap();
        unpack(&archive[..], to.path(), &mut |_| true).unwrap();
        assert_eq!(fs::read(to.path().join("browser/a:b /why?")).unwrap(), b"1");
    }

    #[test]
    fn a_folder_looks_different_once_somebody_has_written_there() {
        let folder = tempfile::tempdir().unwrap();
        write(folder.path(), "a/b", b"1");
        let look = || look(folder.path(), &|_| false).unwrap();
        let before = look();
        assert_eq!(look(), before);
        std::thread::sleep(Duration::from_millis(20));
        write(folder.path(), "a/b", b"2");
        let written = look();
        assert_ne!(written, before);
        std::thread::sleep(Duration::from_millis(20));
        write(folder.path(), "a/c", b"");
        assert_ne!(look(), written);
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

    /// An archive may come from somebody else.
    #[test]
    fn a_time_nobody_can_reckon_with_is_left_out() {
        for (time, is_known) in [
            ("1797975000.123456700", true),
            ("18446744073709551615.4294967295", false),
            ("18446744073709551615.18446744073709551615", false),
            ("yesterday.1", false),
        ] {
            let mut builder = Builder::new(Vec::new());
            builder
                .append_pax_extensions([(CHANGED, time.as_bytes())])
                .unwrap();
            let mut file = plain(EntryType::Regular, 1);
            builder.append_data(&mut file, "a", &b"1"[..]).unwrap();
            let archive = builder.into_inner().unwrap();
            let mut archive = tar::Archive::new(&archive[..]);
            let mut entry = archive.entries().unwrap().next().unwrap().unwrap();
            assert_eq!(changed(&mut entry).unwrap().is_some(), is_known, "{time}");
        }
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
