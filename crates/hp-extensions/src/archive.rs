//! Unpacking an archive nobody has to trust (05 §5.6), and reading a folder of a person by the
//! same rules.

use std::collections::HashSet;
use std::io::{Cursor, Read as _};
use std::path::{Path, PathBuf};

use hp_domain::extension::PackageProblem;
use zip::ZipArchive;

const MOST_FILES: usize = 20_000;
/// With the folders of the program around it, a longer path would not fit into Windows.
const LONGEST_PATH: usize = 200;
/// Of all files together. Real extensions take hundreds of times less.
const LARGEST: u64 = 512 << 20;

/// A file of a package: its path with `/`, and what is inside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub content: Vec<u8>,
}

/// The files of an archive. A single folder around all of them is taken off.
pub fn unzip(archive: &[u8]) -> Result<Vec<Entry>, PackageProblem> {
    let not_one = |_| PackageProblem::NotAnExtension;
    let mut archive = ZipArchive::new(Cursor::new(archive)).map_err(not_one)?;
    let mut files = Collected::default();
    for ix in 0..archive.len() {
        let mut file = archive.by_index(ix).map_err(not_one)?;
        if file.is_symlink() {
            return Err(PackageProblem::Unsafe);
        }
        let path = file.name().map_err(not_one)?.replace('\\', "/");
        if file.is_dir() || path.ends_with('/') {
            continue;
        }
        let room = files.room();
        let mut content = Vec::new();
        // What the archive says of its size is not to be believed.
        let read = file.by_ref().take(room + 1).read_to_end(&mut content);
        read.map_err(|_| PackageProblem::NotAnExtension)?;
        files.add(path, content)?;
    }
    Ok(without_folder(files.entries))
}

/// The files of a folder of this computer. Links lead somewhere else, so there may be none.
pub fn read_folder(folder: &Path) -> Result<Vec<Entry>, PackageProblem> {
    let unreadable = |_| PackageProblem::Unreadable;
    let mut files = Collected::default();
    let mut rest = vec![(folder.to_path_buf(), String::new())];
    while let Some((folder, prefix)) = rest.pop() {
        for entry in std::fs::read_dir(folder).map_err(unreadable)? {
            let entry = entry.map_err(unreadable)?;
            let kind = entry.file_type().map_err(unreadable)?;
            let name = entry.file_name().into_string();
            let name = name.map_err(|_| PackageProblem::Unsafe)?;
            // What developers keep beside their work is no part of it.
            if prefix.is_empty() && name.starts_with('.') {
                continue;
            }
            let path = format!("{prefix}{name}");
            if kind.is_dir() {
                rest.push((entry.path(), format!("{path}/")));
            } else if kind.is_file() {
                let size = entry.metadata().map_err(unreadable)?.len();
                if size > files.room() {
                    return Err(PackageProblem::TooLarge);
                }
                let content = std::fs::read(entry.path()).map_err(unreadable)?;
                files.add(path, content)?;
            } else {
                return Err(PackageProblem::Unsafe);
            }
        }
    }
    files
        .entries
        .sort_by(|one, other| one.path.cmp(&other.path));
    Ok(files.entries)
}

#[derive(Default)]
struct Collected {
    entries: Vec<Entry>,
    /// Without capitals: Windows would write one of two such files over the other.
    names: HashSet<String>,
    size: u64,
}

impl Collected {
    fn room(&self) -> u64 {
        LARGEST - self.size
    }

    fn add(&mut self, path: String, content: Vec<u8>) -> Result<(), PackageProblem> {
        let size = u64::try_from(content.len()).unwrap_or(u64::MAX);
        if size > self.room() || self.entries.len() == MOST_FILES {
            return Err(PackageProblem::TooLarge);
        }
        if !is_safe(&path) || !self.names.insert(path.to_lowercase()) {
            return Err(PackageProblem::Unsafe);
        }
        self.size += size;
        self.entries.push(Entry { path, content });
        Ok(())
    }
}

/// Whether the path stays below the folder and is a name Windows can write.
fn is_safe(path: &str) -> bool {
    const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];
    let is_good = |part: &str| {
        let stem = part.split('.').next().unwrap_or(part).trim_end();
        let stem = stem.to_lowercase();
        let is_port = |name: &str| {
            let number = stem.strip_prefix(name);
            number.is_some_and(|number| number.len() == 1 && number != "0")
        };
        !part.is_empty()
            && !part.ends_with(['.', ' '])
            && !part.contains(['<', '>', ':', '"', '|', '?', '*'])
            && !part.chars().any(char::is_control)
            && !RESERVED.contains(&stem.as_str())
            && !is_port("com")
            && !is_port("lpt")
    };
    path.encode_utf16().count() <= LONGEST_PATH && path.split('/').all(is_good)
}

/// Archives of GitHub have everything in one folder.
fn without_folder(mut entries: Vec<Entry>) -> Vec<Entry> {
    if entries.iter().any(|entry| entry.path == "manifest.json") {
        return entries;
    }
    let first = entries.first().and_then(|entry| entry.path.split_once('/'));
    let Some(prefix) = first.map(|(folder, _)| format!("{folder}/")) else {
        return entries;
    };
    if entries.iter().all(|entry| entry.path.starts_with(&prefix)) {
        for entry in &mut entries {
            entry.path.drain(..prefix.len());
        }
    }
    entries
}

/// Writes the files below the empty folder `into`.
pub fn write_all(entries: &[Entry], into: &Path) -> std::io::Result<()> {
    for entry in entries {
        let path: PathBuf = into.join(entry.path.replace('/', "\\"));
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(path, &entry.content)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;

    #[test]
    fn a_path_that_leads_away_or_harms_windows_is_refused() {
        for path in [
            "../evil.js",
            "a/../../evil.js",
            "/etc/passwd",
            "C:/evil.js",
            "a//b.js",
            "con.js",
            "a/NUL",
            "lpt1.txt",
            "dot.",
            "space /x.js",
            "a:stream",
            "a\nb",
        ] {
            assert!(!is_safe(path), "{path:?}");
            let archive = sample::zip(&[("manifest.json", "{}"), (path, "")]);
            assert_eq!(unzip(&archive), Err(PackageProblem::Unsafe), "{path:?}");
        }
        for path in [
            "a/b.js",
            "_locales/ru/messages.json",
            "компьютер.js",
            "com.js",
            "com10.js",
        ] {
            assert!(is_safe(path), "{path}");
        }
        assert!(!is_safe(&"a/".repeat(120)));
        let twins = sample::zip(&[("manifest.json", "{}"), ("a.js", "1"), ("A.js", "2")]);
        assert_eq!(unzip(&twins), Err(PackageProblem::Unsafe));
        assert_eq!(unzip(b"hello"), Err(PackageProblem::NotAnExtension));
    }

    #[test]
    fn a_folder_around_everything_is_taken_off() {
        let archive = sample::zip(&[
            ("work-main/manifest.json", "{}"),
            ("work-main/js/a.js", "1"),
        ]);
        let paths: Vec<_> = unzip(&archive)
            .unwrap()
            .into_iter()
            .map(|e| e.path)
            .collect();
        assert_eq!(paths, ["manifest.json", "js/a.js"]);
    }

    #[test]
    fn a_folder_of_a_developer_is_read_without_what_is_hidden() {
        let folder = tempfile::tempdir().unwrap();
        for (path, content) in [
            ("manifest.json", "{}"),
            ("js/a.js", "1"),
            (".git/config", "x"),
        ] {
            let path = folder.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
        let entries = read_folder(folder.path()).unwrap();
        let paths: Vec<_> = entries.iter().map(|entry| entry.path.as_str()).collect();
        assert_eq!(paths, ["js/a.js", "manifest.json"]);
    }
}
