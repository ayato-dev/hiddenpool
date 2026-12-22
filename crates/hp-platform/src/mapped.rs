//! A file read as memory: the system brings in only the pages somebody looks at.
#![allow(
    unsafe_code,
    reason = "the content of a mapping is only as constant as its file"
)]

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

use memmap2::Mmap;

/// Nobody can write to the file or remove it while it is mapped.
#[derive(Debug)]
pub struct MappedFile {
    map: Mmap,
    _file: File,
}

impl MappedFile {
    pub fn open(path: &Path) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            /// `FILE_SHARE_READ`: others may only read it.
            const SHARE_READ: u32 = 1;
            options.share_mode(SHARE_READ);
        }
        let file = options.open(path)?;
        // SAFETY: the file is open without the right for others to write, for as long as the
        // map lives, so its bytes do not change under us.
        let map = unsafe { Mmap::map(&file) }?;
        Ok(Self { map, _file: file })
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
    fn a_mapped_file_cannot_be_changed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("base");
        std::fs::write(&path, b"bytes").unwrap();
        let mapped = MappedFile::open(&path).unwrap();
        assert_eq!(mapped.as_ref(), b"bytes");
        assert!(std::fs::write(&path, b"other").is_err());
        assert!(std::fs::remove_file(&path).is_err());
        drop(mapped);
        std::fs::remove_file(&path).unwrap();
        assert!(MappedFile::open(&path).is_err());
    }
}
