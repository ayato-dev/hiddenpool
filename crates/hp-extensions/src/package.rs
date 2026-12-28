//! From what somebody gives to what a browser takes (05 §5, §7): the files of one version in a
//! folder of the library.

use std::fs::File;
use std::io::{Cursor, Read as _, Write as _};
use std::path::{Path, PathBuf};

use hp_domain::extension::{Description, Family, PackageProblem, compare_versions};
use hp_platform::files::flush;
use uuid::Uuid;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::archive::{self, Entry};
use crate::crx::{ChromeId, Crx};
use crate::manifest::{self, Manifest};

/// The unpacked files of a version for Chromium.
pub const UNPACKED: &str = "files";
/// The package of a version for Firefox.
pub const XPI: &str = "package.xpi";
/// A picture larger than this is no icon.
const LARGEST_ICON: usize = 2 << 20;
/// Where a package of Firefox has its signatures.
const SIGNATURES: &str = "META-INF/";

/// What is known of the package before it is opened: a store has promised it.
#[derive(Debug, Clone, Default)]
pub struct Asked {
    pub family: Option<Family>,
    pub browser_id: Option<String>,
    pub version: Option<String>,
    /// The hash of the package was known before it came, from the store or from the list of ready
    /// extensions, and it fits.
    pub is_vouched_for: bool,
    /// The Chrome Web Store sends it, and signs whatever it sends.
    pub is_signed_by_store: bool,
    /// For a package of Chromium that brings no key of its own.
    pub key: Option<Vec<u8>>,
}

/// What to prepare.
#[derive(Debug)]
pub enum Files {
    /// A CRX, a XPI or a ZIP.
    Package(Vec<u8>),
    Folder(PathBuf),
}

/// A version that lies in its folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub description: Description,
    /// Of all its files, in bytes.
    pub size: u64,
    /// The name of the picture in the same folder.
    pub icon: Option<String>,
    /// Signed by the Chrome Web Store, wherever it comes from.
    pub is_from_store: bool,
}

/// Checks everything and writes the version into the empty folder `into`.
pub fn prepare(files: &Files, asked: &Asked, into: &Path) -> Result<Prepared, PackageProblem> {
    let bytes = match files {
        Files::Package(bytes) => &bytes[..],
        Files::Folder(_) => &[],
    };
    let crx = Crx::open(bytes).transpose()?;
    let is_from_store = crx.as_ref().is_some_and(|crx| crx.is_from_store);
    if asked.is_signed_by_store && !is_from_store {
        return Err(PackageProblem::Signature);
    }
    let entries = match (files, &crx) {
        (Files::Folder(folder), _) => archive::read_folder(folder)?,
        (_, Some(crx)) => archive::unzip(crx.zip)?,
        (_, None) => archive::unzip(bytes)?,
    };
    let manifest = Manifest::read(&entries)?;
    let known = asked.family.or(crx.as_ref().map(|_| Family::Chromium));
    let family = manifest.family(known)?;
    let icons = manifest.icons().into_iter();
    let icon = icons
        .filter(|icon| icon.content.len() <= LARGEST_ICON)
        .find_map(|icon| Some((kind_of(&icon.content)?, &icon.content)));
    let disk = |error: std::io::Error| {
        tracing::error!(%error, "an extension cannot be written");
        PackageProblem::Disk
    };
    let description = match family {
        Family::Chromium => {
            let key = crx.as_ref().map(|crx| crx.key.clone());
            // Chromium takes any bytes for a key; they only have to stay the same.
            let new = || {
                [Uuid::new_v4(), Uuid::new_v4()]
                    .map(Uuid::into_bytes)
                    .concat()
            };
            let key = key.or_else(|| manifest.key()).or_else(|| asked.key.clone());
            let key = key.unwrap_or_else(new);
            let id = ChromeId::of_key(&key).to_string();
            let description = manifest.describe(family, id)?;
            let mut entries = entries.clone();
            replace_manifest(&mut entries, manifest.with_key(&key));
            archive::write_all(&entries, &into.join(UNPACKED)).map_err(disk)?;
            description
        }
        Family::Firefox => {
            let new = || format!("{{{}}}", Uuid::new_v4());
            let id = manifest.gecko_id().map_or_else(new, str::to_owned);
            if !is_gecko_id(&id) {
                return Err(PackageProblem::Broken);
            }
            let description = manifest.describe(family, id.clone())?;
            // Firefox may find other files in an archive than are found here. So it gets those that
            // were looked at, unless the store has looked too: then the signature can stay.
            let package = if asked.is_vouched_for {
                bytes.to_vec()
            } else {
                let mut entries = entries.clone();
                entries.retain(|entry| !entry.path.starts_with(SIGNATURES));
                replace_manifest(&mut entries, manifest.with_gecko_id(&id));
                pack(&entries).map_err(disk)?
            };
            std::fs::write(into.join(XPI), package).map_err(disk)?;
            description
        }
    };
    let is_it = |id: &String| *id == description.browser_id;
    let is_so_new = |version: &String| compare_versions(version, &description.version).is_eq();
    let fits =
        asked.browser_id.as_ref().is_none_or(is_it) && asked.version.as_ref().is_none_or(is_so_new);
    if !fits {
        return Err(PackageProblem::AnotherOne);
    }
    let icon = icon.and_then(|(kind, content)| {
        let name = format!("icon.{kind}");
        // Without its picture an extension works all the same.
        let written = std::fs::write(into.join(&name), content);
        written.is_ok().then_some(name)
    });
    let size = entries.iter().map(|entry| entry.content.len() as u64).sum();
    // The library names it from here on, and forgets the files of the version before.
    flush(into).map_err(disk)?;
    Ok(Prepared {
        description,
        size,
        icon,
        is_from_store,
    })
}

/// Of a picture made of dots, by its first bytes. A drawing is none of them: whoever draws it opens
/// every file and every address it names.
fn kind_of(picture: &[u8]) -> Option<&'static str> {
    if picture.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if picture.starts_with(b"\xff\xd8\xff") {
        Some("jpg")
    } else if picture.starts_with(b"RIFF") && picture.get(8..12) == Some(b"WEBP") {
        Some("webp")
    } else {
        None
    }
}

/// Whether the file is such a picture. Earlier versions have kept drawings too.
#[must_use]
pub fn is_picture(file: &Path) -> bool {
    let mut start = [0; 12];
    let read = File::open(file).and_then(|mut file| file.read_exact(&mut start));
    read.is_ok() && kind_of(&start).is_some()
}

fn replace_manifest(entries: &mut [Entry], manifest: Vec<u8>) {
    let old = entries
        .iter_mut()
        .find(|entry| entry.path == manifest::NAME);
    if let Some(old) = old {
        old.content = manifest;
    }
}

fn pack(entries: &[Entry]) -> std::io::Result<Vec<u8>> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    for entry in entries {
        archive.start_file(entry.path.as_str(), SimpleFileOptions::default())?;
        archive.write_all(&entry.content)?;
    }
    Ok(archive.finish()?.into_inner())
}

/// `{UUID}` or `name@example.com`, as Firefox wants it. It becomes the name of a file.
pub(crate) fn is_gecko_id(id: &str) -> bool {
    let is_uuid = id.len() == 38
        && id
            .strip_prefix('{')
            .and_then(|id| id.strip_suffix('}'))
            .is_some_and(|id| id.parse::<Uuid>().is_ok());
    let is_name = |part: &str| {
        part.bytes()
            .all(|letter| letter.is_ascii_alphanumeric() || b"._-".contains(&letter))
    };
    let is_address = id.len() <= 80
        && !id.ends_with('.')
        && id
            .split_once('@')
            .is_some_and(|(name, host)| is_name(name) && is_name(host) && !host.is_empty());
    is_uuid || is_address
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;

    const PLAIN: &str = r#"{ "manifest_version": 3, "name": "A", "version": "1",
        "icons": { "48": "a.png" } }"#;

    /// Its first bytes.
    const PICTURE: &str = "RIFF\0\0\0\0WEBP";

    fn made(files: &Files, asked: &Asked) -> (tempfile::TempDir, Result<Prepared, PackageProblem>) {
        let folder = tempfile::tempdir().unwrap();
        let prepared = prepare(files, asked, folder.path());
        (folder, prepared)
    }

    fn manifest_of(folder: &Path) -> serde_json::Value {
        let file = std::fs::read(folder.join(UNPACKED).join("manifest.json")).unwrap();
        serde_json::from_slice(&file).unwrap()
    }

    #[test]
    fn a_package_of_chromium_keeps_the_identifier_of_its_author() {
        let author = sample::Author::new();
        let crx = author.crx(&sample::zip(&[
            ("manifest.json", PLAIN),
            ("a.png", PICTURE),
        ]));
        let asked = Asked {
            family: Some(Family::Chromium),
            browser_id: Some(author.id().to_string()),
            key: Some(b"not needed".to_vec()),
            ..Asked::default()
        };
        let (folder, prepared) = made(&Files::Package(crx.clone()), &asked);
        let prepared = prepared.unwrap();
        assert_eq!(prepared.description.browser_id, author.id().to_string());
        assert_eq!(prepared.icon.as_deref(), Some("icon.webp"));
        assert!(folder.path().join("icon.webp").exists() && !prepared.is_from_store);
        assert!(manifest_of(folder.path())["key"].is_string());

        let another = Asked {
            browser_id: Some("a".repeat(32)),
            ..asked.clone()
        };
        let newer = Asked {
            version: Some("1.1".to_owned()),
            ..asked.clone()
        };
        // Only the author has signed it.
        let of_the_store = Asked {
            is_signed_by_store: true,
            ..asked
        };
        for (asked, problem) in [
            (another, PackageProblem::AnotherOne),
            (newer, PackageProblem::AnotherOne),
            (of_the_store, PackageProblem::Signature),
        ] {
            let (_folder, refused) = made(&Files::Package(crx.clone()), &asked);
            assert_eq!(refused.unwrap_err(), problem);
        }
    }

    #[test]
    fn a_package_without_a_key_gets_one_and_keeps_it() {
        let zip = sample::zip(&[("manifest.json", PLAIN), ("a.png", "")]);
        let (folder, prepared) = made(&Files::Package(zip), &Asked::default());
        let id = prepared.unwrap().description.browser_id;
        // The same files as a folder: the key is in the manifest now.
        let files = Files::Folder(folder.path().join(UNPACKED));
        let (_folder, again) = made(&files, &Asked::default());
        assert_eq!(again.unwrap().description.browser_id, id);
    }

    /// Whoever draws a drawing opens every file and every address it names.
    #[test]
    fn only_a_picture_made_of_dots_is_kept() {
        let manifest = r#"{ "manifest_version": 3, "name": "A", "version": "1",
            "icons": { "48": "a.svg", "64": "b.png", "96": "c.webp" } }"#;
        let drawing = r#"<svg><image href="//198.51.100.7/a.png"/></svg>"#;
        let made_of = |last: &str| {
            made(
                &Files::Package(sample::zip(&[
                    ("manifest.json", manifest),
                    ("a.svg", drawing),
                    ("b.png", drawing),
                    ("c.webp", last),
                ])),
                &Asked::default(),
            )
        };
        let (folder, prepared) = made_of(PICTURE);
        let icon = prepared.unwrap().icon.unwrap();
        assert_eq!(icon, "icon.webp");
        assert!(is_picture(&folder.path().join(icon)));
        let (_folder, prepared) = made_of(drawing);
        assert_eq!(prepared.unwrap().icon, None);
        // An earlier version has kept it.
        let old = folder.path().join("icon.png");
        std::fs::write(&old, drawing).unwrap();
        assert!(!is_picture(&old) && !is_picture(&folder.path().join("gone")));
    }

    #[test]
    fn a_package_without_a_key_takes_the_one_it_is_given() {
        let zip = sample::zip(&[("manifest.json", PLAIN), ("a.png", "")]);
        let asked = Asked {
            key: Some(b"the same for everybody".to_vec()),
            ..Asked::default()
        };
        let ids = [(); 2].map(|()| {
            let (_folder, prepared) = made(&Files::Package(zip.clone()), &asked);
            prepared.unwrap().description.browser_id
        });
        assert_eq!(ids[0], ids[1]);
        assert_eq!(
            ids[0],
            ChromeId::of_key(b"the same for everybody").to_string()
        );
    }

    #[test]
    fn a_package_of_firefox_gets_what_was_looked_at() {
        let named = r#"{ "manifest_version": 2, "name": "A", "version": "1",
            "browser_specific_settings": { "gecko": { "id": "a@example.com" } } }"#;
        let xpi = sample::zip(&[("manifest.json", named), ("META-INF/mozilla.rsa", "x")]);
        // Something nobody looks at stands in front of the archive.
        let xpi = [b"PK\x01\x02 something else", &xpi[..]].concat();
        let (folder, prepared) = made(&Files::Package(xpi.clone()), &Asked::default());
        assert_eq!(prepared.unwrap().description.browser_id, "a@example.com");
        let written = std::fs::read(folder.path().join(XPI)).unwrap();
        assert!(archive::manifest_for_firefox(&written).is_some());
        let paths = archive::unzip(&written).unwrap().into_iter();
        assert_eq!(
            paths.map(|entry| entry.path).collect::<Vec<_>>(),
            ["manifest.json"]
        );

        // The store has told the hash of it, so its signature is good.
        let vouched = Asked {
            is_vouched_for: true,
            ..Asked::default()
        };
        let (folder, prepared) = made(&Files::Package(xpi.clone()), &vouched);
        assert!(prepared.is_ok());
        assert_eq!(std::fs::read(folder.path().join(XPI)).unwrap(), xpi);
    }

    #[test]
    fn a_package_of_firefox_without_a_name_gets_one() {
        for settings in [
            "{}",
            "\"odd\"",
            r#"{ "gecko": "odd" }"#,
            r#"{ "gecko": {} }"#,
        ] {
            let nameless = format!(
                r#"{{ "manifest_version": 2, "name": "A", "version": "1",
                "browser_specific_settings": {settings} }}"#
            );
            let xpi = sample::zip(&[("manifest.json", &nameless)]);
            let (folder, prepared) = made(&Files::Package(xpi), &Asked::default());
            let id = prepared.unwrap().description.browser_id;
            assert!(is_gecko_id(&id), "{id}");
            let written = std::fs::read(folder.path().join(XPI)).unwrap();
            let entries = archive::unzip(&written).unwrap();
            assert_eq!(Manifest::read(&entries).unwrap().gecko_id(), Some(&*id));
        }
    }

    #[test]
    fn a_name_that_is_a_path_is_no_identifier() {
        for id in ["../x@y", "a/b@c", "a@", "a", "", "{1}", "a:b@c", "a@b."] {
            assert!(!is_gecko_id(id), "{id}");
        }
        for id in [
            "uBlock0@raymondhill.net",
            "@x",
            "{446900e4-71c2-419f-a6a7-df9c091e268b}",
        ] {
            assert!(is_gecko_id(id), "{id}");
        }
    }
}
