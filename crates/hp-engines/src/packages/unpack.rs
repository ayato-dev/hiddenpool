//! Unpacking an archive nobody has to trust (02 §5.8). Blocking work.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Seek as _, Write};
use std::path::{Path, PathBuf};

use flate2::read::GzDecoder;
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

/// Unpacks into the empty folder `into` and lists the files.
pub fn unpack(
    archive: &Path,
    into: &Path,
    expected: Contents,
    stop: &CancellationToken,
    on_progress: impl Fn(u64),
) -> Result<Vec<InstalledFile>, Failure> {
    let mut unpacked = Unpacked {
        // The long form of the path: without it Windows stops at 260 characters.
        into: fs::canonicalize(into)?,
        most: expected.bytes,
        done: 0,
        files: Vec::new(),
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
            let kind = entry.header().entry_type();
            if !kind.is_file() && !kind.is_dir() {
                return Err(Failure::UnsafeArchive("a link"));
            }
            count += 1;
            let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
            unpacked.put(&name, kind.is_dir(), &mut entry)?;
            on_progress(unpacked.done);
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
            if entry.is_symlink() {
                return Err(Failure::UnsafeArchive("a link"));
            }
            let name = entry.name()?.into_owned();
            unpacked.put(&name, entry.is_dir(), &mut entry)?;
            on_progress(unpacked.done);
        }
    }
    Ok(unpacked.files)
}

struct Unpacked {
    into: PathBuf,
    /// Bytes there may be.
    most: u64,
    done: u64,
    files: Vec<InstalledFile>,
    buffer: Vec<u8>,
}

impl Unpacked {
    fn put(&mut self, name: &str, is_dir: bool, entry: &mut impl Read) -> Result<(), Failure> {
        let name = safe_name(name).ok_or(Failure::UnsafeArchive("a name"))?;
        let path = self.into.join(&name);
        if is_dir {
            return Ok(fs::create_dir_all(&path)?);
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
        self.files.push(InstalledFile {
            path: name.to_string_lossy().replace('\\', "/"),
            size,
            sha256: hex(&hash.finalize()),
        });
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
