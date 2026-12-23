//! Unpacking an archive nobody has to trust (02 §5.8). Blocking work.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Seek as _, Write};
use std::path::{Path, PathBuf};

use flate2::read::GzDecoder;
use hp_platform::files::make_executable;
use sha2::{Digest as _, Sha256};
use tokio_util::sync::CancellationToken;
use zip::ZipArchive;

use super::Failure;
use super::receipt::InstalledFile;

const BUFFER: usize = 256 * 1024;
/// The first bytes of `.tar.gz`. Everything else is a zip.
const GZIP: [u8; 2] = [0x1f, 0x8b];

/// What the list of versions says is inside.
#[derive(Debug, Clone, Copy)]
pub struct Contents {
    pub entries: usize,
    pub bytes: u64,
}

/// What was inside.
#[derive(Debug, Default)]
pub struct Unpacked {
    pub files: Vec<InstalledFile>,
    /// Only on a Mac, see [`Receipt::links`](super::receipt::Receipt::links).
    pub links: BTreeMap<String, String>,
}

/// Unpacks into the empty folder `into` and lists the files.
pub fn unpack(
    archive: &Path,
    into: &Path,
    expected: Contents,
    stop: &CancellationToken,
    on_progress: impl Fn(u64),
) -> Result<Unpacked, Failure> {
    let mut place = Place {
        // The long form of the path: without it Windows stops at 260 characters.
        into: fs::canonicalize(into)?,
        most: expected.bytes,
        done: 0,
        unpacked: Unpacked::default(),
        buffer: vec![0; BUFFER],
    };
    let mut start = [0; 2];
    let mut file = File::open(archive)?;
    file.read_exact(&mut start)?;
    file.rewind()?;
    let file = BufReader::new(file);
    if start == GZIP {
        let mut archive = tar::Archive::new(GzDecoder::new(file));
        let mut count = 0;
        for entry in archive.entries()? {
            if stop.is_cancelled() {
                return Err(Failure::Stopped);
            }
            let mut entry = entry?;
            let header = entry.header();
            let kind = match header.entry_type() {
                kind if kind.is_dir() => Kind::Folder,
                kind if kind.is_file() => Kind::file(header.mode().ok()),
                _ => return Err(Failure::UnsafeArchive("a link")),
            };
            count += 1;
            let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
            place.put(&name, kind, &mut entry)?;
            on_progress(place.done);
        }
        if count != expected.entries {
            return Err(Failure::UnsafeArchive("the number of entries"));
        }
    } else {
        let mut archive = ZipArchive::new(file)?;
        if archive.len() != expected.entries {
            return Err(Failure::UnsafeArchive("the number of entries"));
        }
        for ix in 0..archive.len() {
            if stop.is_cancelled() {
                return Err(Failure::Stopped);
            }
            let mut entry = archive.by_index(ix)?;
            let kind = if entry.is_symlink() {
                Kind::Link
            } else if entry.is_dir() {
                Kind::Folder
            } else {
                Kind::file(entry.unix_mode())
            };
            let name = entry.name()?.into_owned();
            place.put(&name, kind, &mut entry)?;
            on_progress(place.done);
        }
    }
    place.tie()?;
    Ok(place.unpacked)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Folder,
    File,
    /// A file the system may run.
    Program,
    Link,
}

impl Kind {
    /// `mode`: the permissions, where the archive has them.
    fn file(mode: Option<u32>) -> Self {
        if mode.is_some_and(|mode| mode & 0o111 != 0) {
            Self::Program
        } else {
            Self::File
        }
    }
}

struct Place {
    into: PathBuf,
    /// Bytes there may be.
    most: u64,
    done: u64,
    unpacked: Unpacked,
    buffer: Vec<u8>,
}

impl Place {
    fn put(&mut self, name: &str, kind: Kind, entry: &mut impl Read) -> Result<(), Failure> {
        let name = safe_name(name).ok_or(Failure::UnsafeArchive("a name"))?;
        let path = self.into.join(&name);
        let name = name.to_string_lossy().replace('\\', "/");
        match kind {
            Kind::Folder => return Ok(fs::create_dir_all(&path)?),
            Kind::Link => return self.note_link(name, entry),
            Kind::File | Kind::Program => {}
        }
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        // The folder was empty: a file that is there already has come twice.
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        let mut hash = Sha256::new();
        let mut size = 0;
        loop {
            let read = entry.read(&mut self.buffer)?;
            if read == 0 {
                break;
            }
            size += read as u64;
            self.done += read as u64;
            if self.done > self.most {
                return Err(Failure::UnsafeArchive("the size"));
            }
            hash.update(&self.buffer[..read]);
            file.write_all(&self.buffer[..read])?;
        }
        drop(file);
        if kind == Kind::Program {
            make_executable(&path)?;
        }
        self.unpacked.files.push(InstalledFile {
            path: name,
            size,
            sha256: hex(&hash.finalize()),
        });
        Ok(())
    }

    /// Links are made after everything else: nothing is written through them.
    fn note_link(&mut self, name: String, entry: &mut impl Read) -> Result<(), Failure> {
        const LONGEST: u64 = 1024;
        let mut target = String::new();
        let read = entry.take(LONGEST).read_to_string(&mut target);
        if cfg!(windows) || read.is_err() || self.unpacked.links.contains_key(&name) {
            return Err(Failure::UnsafeArchive("a link"));
        }
        self.unpacked.links.insert(name, target);
        Ok(())
    }

    /// Makes the links and looks where each of them really leads.
    fn tie(&self) -> Result<(), Failure> {
        #[cfg(target_os = "macos")]
        {
            let links = &self.unpacked.links;
            for (name, target) in links {
                let link = self.into.join(name);
                if let Some(folder) = link.parent() {
                    fs::create_dir_all(folder)?;
                }
                std::os::unix::fs::symlink(target, link)?;
            }
            for name in links.keys() {
                let end = fs::canonicalize(self.into.join(name));
                if !end.is_ok_and(|end| end.starts_with(&self.into)) {
                    return Err(Failure::UnsafeArchive("a link"));
                }
            }
        }
        Ok(())
    }
}

/// The path of an entry, if it stays inside the folder on every kind of Windows.
fn safe_name(name: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = name
        .trim_end_matches(['/', '\\'])
        .split(['/', '\\'])
        .collect();
    parts
        .iter()
        .all(|part| is_safe_part(part))
        .then(|| parts.iter().collect())
}

fn is_safe_part(part: &str) -> bool {
    const DEVICES: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];
    let stem = part.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_ascii_uppercase();
    let numbered = |device: &str| {
        stem.strip_prefix(device)
            .is_some_and(|number| number.chars().count() == 1 && number != "0")
    };
    !part.is_empty()
        && !part.ends_with(['.', ' '])
        && !part.contains(|c: char| c.is_control() || r#"<>:"|?*"#.contains(c))
        && !DEVICES.contains(&stem.as_str())
        && !numbered("COM")
        && !numbered("LPT")
}

pub fn hash_of(path: &Path, stop: &CancellationToken) -> Result<String, Failure> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; BUFFER];
    loop {
        if stop.is_cancelled() {
            return Err(Failure::Stopped);
        }
        match file.read(&mut buffer) {
            Ok(0) => return Ok(hex(&hash.finalize())),
            Ok(read) => hash.update(&buffer[..read]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, byte| {
        // Writing into a String cannot fail.
        let _ = write!(text, "{byte:02x}");
        text
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_leave_the_folder_or_confuse_windows_are_refused() {
        for name in [
            "../x",
            "a/../../x",
            "/etc/x",
            r"\x",
            r"C:\x",
            "C:x",
            r"\\server\x",
            "a//b",
            "a:b",
            "a/CON",
            "nul.txt",
            "com1.dll",
            "LPT9",
            "a.",
            "a ",
            "a/ /b",
            "x\0y",
            "",
            "/",
        ] {
            assert_eq!(safe_name(name), None, "{name:?}");
        }
        assert_eq!(safe_name("a/b.dll"), Some(["a", "b.dll"].iter().collect()));
        assert_eq!(safe_name(r"a\b\"), Some(["a", "b"].iter().collect()));
        for name in [
            "console.dll",
            "com.dll",
            "com10.dll",
            "COM0",
            ".hidden",
            "a b.txt",
        ] {
            assert!(safe_name(name).is_some(), "{name}");
        }
    }
}
