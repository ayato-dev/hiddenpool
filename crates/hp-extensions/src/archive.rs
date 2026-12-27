//! Unpacking an archive nobody has to trust (05 §5.6), and reading a folder of a person by the
//! same rules.

use std::collections::HashSet;
use std::io::{Cursor, Read as _};
use std::path::{Path, PathBuf};

use hp_domain::extension::PackageProblem;
use hp_platform::files::is_safe_name;
use zip::ZipArchive;

use crate::manifest;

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

/// The manifest of a package as Firefox reads it. Firefox begins where the last end record says and
/// takes files for as long as they follow one another; the reader here looks for the beginning by
/// itself and believes the number of files it is told. `None`: there is no manifest, or the two would
/// not see the same files.
pub fn manifest_for_firefox(package: &[u8]) -> Option<Vec<u8>> {
    const CONTENT: [u8; 4] = *b"PK\x03\x04";
    const FILE: [u8; 4] = *b"PK\x01\x02";
    const END: [u8; 4] = *b"PK\x05\x06";
    const END_LENGTH: usize = 22;
    let is = |at: usize, mark: [u8; 4]| package.get(at..at + 4) == Some(&mark[..]);
    let short = |at: usize| {
        let bytes = package.get(at..at + 2)?;
        Some(usize::from(u16::from_le_bytes(bytes.try_into().ok()?)))
    };

    let last = package.len().checked_sub(END_LENGTH)?;
    let end = (0..=last).rfind(|at| is(*at, END))?;
    let start = short(end + 16)? + (short(end + 18)? << 16);
    let (mut at, mut count) = (start, 0);
    while is(at, FILE) {
        at += 46 + short(at + 28)? + short(at + 30)? + short(at + 32)?;
        count += 1;
    }
    let mut archive = ZipArchive::new(Cursor::new(package)).ok()?;
    let is_same = archive.central_directory_start() == start as u64 && archive.len() == count;
    // What Chromium has in front of an archive Firefox takes off before it counts, and with the
    // directory in front it does not look at the end at all.
    if !is_same || !is(0, CONTENT) || is(4, FILE) {
        return None;
    }
    let mut content = Vec::new();
    let file = archive.by_name(manifest::NAME).ok()?;
    file.take(LARGEST).read_to_end(&mut content).ok()?;
    Some(content)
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
    path.encode_utf16().count() <= LONGEST_PATH && path.split('/').all(is_safe_name)
}

/// Archives of GitHub have everything in one folder.
fn without_folder(mut entries: Vec<Entry>) -> Vec<Entry> {
    if entries.iter().any(|entry| entry.path == manifest::NAME) {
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
        let path = into.join(entry.path.split('/').collect::<PathBuf>());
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

    /// One end record, two directories: it names the first one and tells the size of the second.
    #[test]
    fn a_package_that_can_be_read_in_two_ways_is_not_read() {
        let one = sample::zip(&[(manifest::NAME, r#"{ "permissions": ["proxy"] }"#)]);
        assert!(manifest_for_firefox(&one).is_some());
        let other = sample::zip(&[(manifest::NAME, r#"{ "permissions": [] }"#)]);
        let number = |zip: &[u8], at: usize| {
            let at = zip.len() - 22 + at;
            u32::from_le_bytes(zip[at..at + 4].try_into().unwrap()) as usize
        };
        let (size, start) = (number(&other, 12), number(&other, 16));
        let mut second = other[start..start + size].to_vec();
        // The crate takes the first of the two for something in front of the archive.
        let first = number(&one, 16);
        let moved = u32::try_from(first - start).unwrap().to_le_bytes();
        second[42..46].copy_from_slice(&moved);
        let mut end = other[start + size..].to_vec();
        end[16..20].copy_from_slice(&u32::try_from(first).unwrap().to_le_bytes());
        let both = [&one, &other[..start], &second, &end].concat();
        let seen = unzip(&both).unwrap();
        assert_eq!(
            seen[0].content, br#"{ "permissions": [] }"#,
            "the crate has changed"
        );
        assert_eq!(manifest_for_firefox(&both), None);

        // Firefox goes on behind the number of files the end record tells.
        let two = sample::zip(&[("a.js", ""), (manifest::NAME, "{}")]);
        let mut fewer = two.clone();
        let end = two.len() - 22;
        for at in [8, 10] {
            fewer[end + at] = 1;
        }
        assert!(manifest_for_firefox(&two).is_some());
        assert_eq!(manifest_for_firefox(&fewer), None);

        // It takes off what a package of Chromium begins with, and all the numbers mean other places.
        let head = [&b"Cr24"[..], &3_u32.to_le_bytes(), &[0; 4]].concat();
        let mut behind = [&head[..], &one].concat();
        for at in [head.len() + first + 42, behind.len() - 22 + 16] {
            let number = u32::from_le_bytes(behind[at..at + 4].try_into().unwrap());
            let moved = number + u32::try_from(head.len()).unwrap();
            behind[at..at + 4].copy_from_slice(&moved.to_le_bytes());
        }
        assert!(unzip(&behind).is_ok());
        assert_eq!(manifest_for_firefox(&behind), None);
        assert_eq!(manifest_for_firefox(b"PK"), None);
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

    #[test]
    fn a_file_in_a_folder_is_written_into_a_folder() {
        let into = tempfile::tempdir().unwrap();
        let path = "_locales/ru/messages.json".to_owned();
        let content = b"{}".to_vec();
        write_all(&[Entry { path, content }], into.path()).unwrap();
        let locales = into.path().join("_locales");
        assert_eq!(
            std::fs::read(locales.join("ru").join("messages.json")).unwrap(),
            b"{}"
        );
    }
}
