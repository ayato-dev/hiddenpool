//! A file read as memory: the system brings in only the pages somebody looks at.
#![allow(
    unsafe_code,
    reason = "the content of a mapping is only as constant as its file"
)]

use std::fs::File;
use std::io;
use std::path::Path;

use memmap2::Mmap;

/// Its bytes stay the same for as long as this lives, whatever happens to the file.
#[derive(Debug)]
pub struct MappedFile {
    map: Mmap,
    _file: File,
}

impl MappedFile {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = constant(path)?;
        // SAFETY: nobody can write to the file while it is open here, so its bytes do not
        // change under us.
        let map = unsafe { Mmap::map(&file) }?;
        Ok(Self { map, _file: file })
    }
}

/// The file itself, which nobody else can write to or remove until it is closed.
#[cfg(windows)]
fn constant(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt as _;
    /// `FILE_SHARE_READ`: others may only read it.
    const SHARE_READ: u32 = 1;
    File::options().read(true).share_mode(SHARE_READ).open(path)
}

/// A Mac has no such locks. This is a copy without a name, so nobody else can open it. On the
/// disks of a Mac a copy takes neither time nor room until one of the two is changed.
#[cfg(target_os = "macos")]
fn constant(path: &Path) -> io::Result<File> {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{}", uuid::Uuid::new_v4().simple()));
    let copy = std::path::PathBuf::from(name);
    let opened = std::fs::copy(path, &copy).and_then(|_| File::open(&copy));
    match std::fs::remove_file(&copy) {
        Err(error) if opened.is_ok() => Err(error),
        _ => opened,
    }
}

impl AsRef<[u8]> for MappedFile {
    fn as_ref(&self) -> &[u8] {
        &self.map
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mapped_file_does_not_change() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("base");
        std::fs::write(&path, b"bytes").unwrap();
        let mapped = MappedFile::open(&path).unwrap();
        assert_eq!(mapped.as_ref(), b"bytes");
        // Windows refuses both; on a Mac they do not reach the mapping.
        let changed = std::fs::write(&path, b"other").and_then(|()| std::fs::remove_file(&path));
        assert_eq!(changed.is_err(), cfg!(windows));
        assert_eq!(mapped.as_ref(), b"bytes");
        drop(mapped);
        if cfg!(windows) {
            std::fs::remove_file(&path).unwrap();
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        assert!(MappedFile::open(&path).is_err());
    }
}
