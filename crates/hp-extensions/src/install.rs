//! Into the folder of a profile and out of it (05 §9). The browser of the profile must not run.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

use hp_domain::extension::Family;
use hp_platform::files::replace;
use serde_json::Value;

use crate::archive::{self, Entry};
use crate::crx::ChromeId;
use crate::manifest::{self, Manifest};
use crate::package::{UNPACKED, XPI, is_gecko_id};
use crate::second;

/// Of the profile, with a folder for each extension.
const UNPACKED_HERE: &str = "ext";
/// Inside that folder, when the extension has its button beside it (see [`second`]).
const MAIN: &str = "main";
const BUTTON: &str = "button";
/// What we have put into the folder of Firefox. A person may have put something there too.
const OURS: &str = "ext-firefox.json";

/// A version of the library that a profile gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub browser_id: String,
    /// Its folder in the library. The name of the folder is different for each version.
    pub folder: PathBuf,
}

/// Makes the profile have these extensions and no others of ours. Answers with the folders
/// Chromium has to be told about.
pub fn install(profile: &Path, family: Family, wanted: &[Installed]) -> io::Result<Vec<PathBuf>> {
    match family {
        Family::Chromium => for_chromium(&profile.join(UNPACKED_HERE), wanted),
        Family::Firefox => {
            for_firefox(profile, wanted)?;
            Ok(Vec::new())
        }
    }
}

/// Whether there is anything to [`install`]: the library has the files, or the profile has got them
/// already.
#[must_use]
pub fn has_files(profile: &Path, family: Family, wanted: &Installed) -> bool {
    match family {
        Family::Chromium => {
            let ours = own_folder(&profile.join(UNPACKED_HERE), wanted);
            ours.exists() || wanted.folder.join(UNPACKED).exists()
        }
        Family::Firefox => wanted.folder.join(XPI).exists(),
    }
}

/// Another one for each version.
fn own_folder(folder: &Path, extension: &Installed) -> PathBuf {
    let version = extension.folder.file_name().unwrap_or_default();
    let name = format!("{}-{}", extension.browser_id, version.to_string_lossy());
    folder.join(name)
}

/// Each profile has files of its own: Chromium writes beside them.
fn for_chromium(folder: &Path, wanted: &[Installed]) -> io::Result<Vec<PathBuf>> {
    let there: Vec<_> = wanted
        .iter()
        .map(|extension| {
            let ours = own_folder(folder, extension);
            (ours, extension.folder.join(UNPACKED))
        })
        .collect();
    if folder.exists() {
        for entry in std::fs::read_dir(folder)?.flatten() {
            // A Mac puts files of its own beside them.
            let is_folder = entry.file_type()?.is_dir();
            if is_folder && !there.iter().any(|(ours, _)| *ours == entry.path()) {
                std::fs::remove_dir_all(entry.path())?;
            }
        }
    }
    for (ours, from) in &there {
        if !ours.exists() {
            // Under its name it is always whole.
            let half = folder.join("new");
            if half.exists() {
                std::fs::remove_dir_all(&half)?;
            }
            if let Some(pair) = pair_of(from)? {
                link_all(from, &half.join(MAIN))?;
                write_over(&pair.changed, &half.join(MAIN))?;
                if let Some(button) = pair.button {
                    archive::write_all(&button, &half.join(BUTTON))?;
                }
            } else {
                link_all(from, &half)?;
            }
            std::fs::rename(&half, ours)?;
        }
    }
    Ok(there.iter().flat_map(|(ours, _)| parts(ours)).collect())
}

/// `None`: Chromium takes the extension as it is.
fn pair_of(library: &Path) -> io::Result<Option<second::Pair>> {
    let content = std::fs::read(library.join(manifest::NAME))?;
    let only = [Entry {
        path: manifest::NAME.to_owned(),
        content,
    }];
    let unreadable = |problem| io::Error::other(format!("{problem:?}"));
    if !Manifest::read(&only).map_err(unreadable)?.is_second() {
        return Ok(None);
    }
    let files = archive::read_folder(library).map_err(unreadable)?;
    let manifest = Manifest::read(&files).map_err(unreadable)?;
    Ok(Some(second::as_app(&manifest, &files)))
}

/// The library must not change with it, so no file is written into while it is a link.
fn write_over(files: &[Entry], folder: &Path) -> io::Result<()> {
    for file in files {
        remove(&folder.join(&file.path))?;
    }
    archive::write_all(files, folder)
}

/// The folder of an extension, or those of an extension and its button.
fn parts(ours: &Path) -> Vec<PathBuf> {
    if ours.join(manifest::NAME).exists() {
        return vec![ours.to_path_buf()];
    }
    let both = [MAIN, BUTTON].map(|part| ours.join(part));
    both.into_iter().filter(|part| part.exists()).collect()
}

fn for_firefox(profile: &Path, wanted: &[Installed]) -> io::Result<()> {
    let folder = profile.join("browser").join("extensions");
    let list = profile.join(OURS);
    // The folder may have come from somebody else, so every name is judged again.
    let before = std::fs::read(&list).ok();
    let before = before.and_then(|list| serde_json::from_slice::<BTreeSet<String>>(&list).ok());
    let before = before.unwrap_or_default();
    let wanted_ids: BTreeSet<String> = wanted.iter().map(|one| one.browser_id.clone()).collect();
    if before.is_empty() && wanted.is_empty() {
        return Ok(());
    }
    let file = |id: &str| folder.join(format!("{id}.xpi"));
    std::fs::create_dir_all(&folder)?;
    // Should the program fall over in between, it still knows whose files they are.
    write_list(&list, &before.union(&wanted_ids).cloned().collect())?;
    for id in before.difference(&wanted_ids).filter(|id| is_gecko_id(id)) {
        remove(&file(id))?;
    }
    for extension in wanted {
        let (from, to) = (extension.folder.join(XPI), file(&extension.browser_id));
        if !is_same(&from, &to)? {
            remove(&to)?;
            link(&from, &to)?;
        }
    }
    write_list(&list, &wanted_ids)
}

fn write_list(list: &Path, ids: &BTreeSet<String>) -> io::Result<()> {
    std::fs::write(list, serde_json::to_vec(ids)?)
}

/// A link and a copy both keep the time of the last change.
fn is_same(one: &Path, other: &Path) -> io::Result<bool> {
    let Ok(other) = other.metadata() else {
        return Ok(false);
    };
    let one = one.metadata()?;
    Ok(one.len() == other.len() && one.modified()? == other.modified()?)
}

fn remove(file: &Path) -> io::Result<()> {
    match std::fs::remove_file(file) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Thousands of profiles share the same bytes when the disk can do it.
fn link(from: &Path, to: &Path) -> io::Result<()> {
    if std::fs::hard_link(from, to).is_err() {
        std::fs::copy(from, to)?;
    }
    Ok(())
}

fn link_all(from: &Path, to: &Path) -> io::Result<()> {
    let mut rest = vec![(from.to_path_buf(), to.to_path_buf())];
    while let Some((from, to)) = rest.pop() {
        std::fs::create_dir_all(&to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            let to = to.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                rest.push((entry.path(), to));
            } else {
                link(&entry.path(), &to)?;
            }
        }
    }
    Ok(())
}

/// An extension a person has put into the browser by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Foreign {
    pub name: String,
    place: Place,
}

/// Without what is there the browser does not have the extension any more.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Place {
    /// The copy of the browser.
    Files(PathBuf),
    /// Files elsewhere belong to the person: only the settings of Chromium in `folder` lead there.
    Settings { folder: PathBuf, id: String },
}

impl Foreign {
    pub fn remove(&self) -> io::Result<()> {
        match &self.place {
            Place::Files(files) if files.is_dir() => std::fs::remove_dir_all(files),
            Place::Files(file) => remove(file),
            Place::Settings { folder, id } => forget(folder, id),
        }
    }
}

/// Where Chromium keeps what it knows of its extensions.
const SETTINGS: [&str; 2] = ["Secure Preferences", "Preferences"];
/// The browser itself consists of extensions too. Its settings number the ways an extension has come
/// by, and these are the ones of its own parts: `kComponent` and `kExternalComponent`.
const PARTS_OF_THE_BROWSER: [u64; 2] = [5, 10];

/// The settings of a browser. A file that is not there has nothing in it.
fn read(path: &Path) -> io::Result<Value> {
    match std::fs::read(path) {
        Ok(content) => Ok(serde_json::from_slice(&content)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Value::Null),
        Err(error) => Err(error),
    }
}

fn forget(folder: &Path, id: &str) -> io::Result<()> {
    for file in SETTINGS.map(|file| folder.join(file)) {
        let mut settings = read(&file)?;
        let known = settings.pointer_mut("/extensions/settings");
        let known = known.and_then(Value::as_object_mut);
        if known.is_some_and(|known| known.remove(id).is_some()) {
            replace(&file, &serde_json::to_vec(&settings)?)?;
        }
    }
    Ok(())
}

/// The extensions besides `ours` that may lead the browser past its proxy.
#[must_use]
pub fn foreign_with_proxy(profile: &Path, family: Family, ours: &[Installed]) -> Vec<Foreign> {
    let browser = profile.join("browser");
    let is_ours = |id: &str| ours.iter().any(|one| one.browser_id == id);
    let found = match family {
        Family::Chromium => in_chromium(&browser.join("Default"), is_ours),
        Family::Firefox => in_firefox(&browser, is_ours),
    };
    found.into_values().collect()
}

fn has_proxy(rights: &Value) -> bool {
    let mut rights = rights.as_array().into_iter().flatten();
    rights.any(|right| right == "proxy")
}

/// What an extension says of itself. Of a folder of the person Chromium remembers nothing, for it may
/// change.
fn manifest_of(extension: &Value, files: &Path) -> Value {
    if let Some(remembered) = extension.get("manifest") {
        return remembered.clone();
    }
    let content = std::fs::read(files.join(manifest::NAME)).unwrap_or_default();
    manifest::parse(&content).map_or_default(Value::Object)
}

/// By their identifiers: both files of the settings may tell of one extension.
fn in_chromium(folder: &Path, is_ours: impl Fn(&str) -> bool) -> BTreeMap<String, Foreign> {
    let mut found = BTreeMap::new();
    let copies = folder.join("Extensions");
    for file in SETTINGS {
        let settings = read(&folder.join(file)).unwrap_or_default();
        let known = settings.pointer("/extensions/settings");
        for (id, extension) in known.and_then(Value::as_object).into_iter().flatten() {
            let way = extension["location"].as_u64();
            let is_part = way.is_some_and(|way| PARTS_OF_THE_BROWSER.contains(&way));
            let is_foreign = ChromeId::parse(id).is_some() && !is_ours(id) && !is_part;
            let Some(path) = extension["path"].as_str().filter(|_| is_foreign) else {
                continue;
            };
            let files = copies.join(path);
            let manifest = manifest_of(extension, &files);
            let rights = [
                &manifest["permissions"],
                &manifest["optional_permissions"],
                &extension["granted_permissions"]["api"],
            ];
            if !files.exists() || !rights.into_iter().any(has_proxy) {
                continue;
            }
            // The words of a translation are in other files.
            let name = manifest["name"].as_str();
            let name = name.filter(|name| !name.starts_with("__MSG_"));
            let name = name.unwrap_or(path).to_owned();
            // Only the way to a copy of the browser begins in its own folder.
            let place = if Path::new(path).is_relative() {
                Place::Files(copies.join(id))
            } else {
                let folder = folder.to_path_buf();
                let id = id.clone();
                Place::Settings { folder, id }
            };
            found.insert(id.clone(), Foreign { name, place });
        }
    }
    found
}

fn in_firefox(folder: &Path, is_ours: impl Fn(&str) -> bool) -> BTreeMap<String, Foreign> {
    let mut found = BTreeMap::new();
    let all = read(&folder.join("extensions.json")).unwrap_or_default();
    for extension in all["addons"].as_array().into_iter().flatten() {
        let id = extension["id"].as_str().unwrap_or_default();
        let file = folder.join("extensions").join(format!("{id}.xpi"));
        let rights = [
            &extension["userPermissions"]["permissions"],
            &extension["optionalPermissions"]["permissions"],
        ];
        if is_gecko_id(id) && !is_ours(id) && rights.into_iter().any(has_proxy) && file.exists() {
            let name = extension["defaultLocale"]["name"].as_str().unwrap_or(id);
            let (name, place) = (name.to_owned(), Place::Files(file));
            found.insert(id.to_owned(), Foreign { name, place });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn library(root: &Path, id: &str, version: &str, content: &str) -> Installed {
        let folder = root.join("library").join(version);
        std::fs::create_dir_all(folder.join(UNPACKED).join("js")).unwrap();
        std::fs::write(folder.join(UNPACKED).join("js").join("a.js"), content).unwrap();
        let manifest = r#"{ "manifest_version": 3 }"#;
        std::fs::write(folder.join(UNPACKED).join(manifest::NAME), manifest).unwrap();
        std::fs::write(folder.join(XPI), content).unwrap();
        Installed {
            browser_id: id.to_owned(),
            folder,
        }
    }

    #[test]
    fn chromium_gets_folders_of_its_own_and_loses_what_is_not_wanted() {
        let root = tempfile::tempdir().unwrap();
        let profile = root.path().join("profile");
        let one = library(root.path(), "one", "v1", "1");
        let two = library(root.path(), "two", "v2", "2");
        let both = [one, two];
        let folders = install(&profile, Family::Chromium, &both).unwrap();
        let [one, two] = &both;
        assert_eq!(folders.len(), 2);
        // What the browser writes there stays until the version changes.
        std::fs::write(folders[0].join("index"), "x").unwrap();
        // Finder leaves such a file in every folder somebody has looked into.
        std::fs::write(profile.join(UNPACKED_HERE).join(".DS_Store"), "").unwrap();
        assert_eq!(
            install(&profile, Family::Chromium, &both[..1]).unwrap(),
            folders[..1]
        );
        assert!(folders[0].join("index").exists() && !folders[1].exists());

        let newer = library(root.path(), "one", "v3", "3");
        // What the profile has got does not need the library any more.
        for gone in ["library/v1", "library/v2"] {
            std::fs::remove_dir_all(root.path().join(gone)).unwrap();
        }
        let has = |one: &Installed| has_files(&profile, Family::Chromium, one);
        assert!(has(one) && has(&newer) && !has(two));
        let now = install(&profile, Family::Chromium, &[newer]).unwrap();
        assert_eq!(std::fs::read(now[0].join("js").join("a.js")).unwrap(), b"3");
        assert!(!folders[0].exists());
        assert_eq!(
            install(&profile, Family::Chromium, &[]).unwrap(),
            Vec::<PathBuf>::new()
        );
        assert!(!now[0].exists());
    }

    #[test]
    fn an_extension_of_the_second_manifest_comes_with_its_button() {
        let root = tempfile::tempdir().unwrap();
        let profile = root.path().join("profile");
        let one = library(root.path(), "one", "v1", "1");
        let own = one.folder.join(UNPACKED).join(manifest::NAME);
        let old = r#"{ "manifest_version": 2, "key": "a2V5", "browser_action": {},
            "background": { "scripts": ["js/a.js"] } }"#;
        std::fs::write(&own, old).unwrap();
        for _ in 0..2 {
            let one = std::slice::from_ref(&one);
            let folders = install(&profile, Family::Chromium, one).unwrap();
            let names = folders.iter().map(|folder| folder.file_name().unwrap());
            assert_eq!(names.collect::<Vec<_>>(), [MAIN, BUTTON]);
            let read = |folder: &Path| read(&folder.join(manifest::NAME)).unwrap();
            assert_eq!(read(&folders[0])["background"]["scripts"][1], "js/a.js");
            assert_eq!(read(&folders[1])["manifest_version"], 3);
        }
        // The files of the library are the same bytes on the disk, and they have not changed.
        assert_eq!(std::fs::read_to_string(own).unwrap(), old);
        install(&profile, Family::Chromium, &[]).unwrap();
        let left = std::fs::read_dir(profile.join(UNPACKED_HERE)).unwrap();
        assert_eq!(left.count(), 0);
    }

    #[test]
    fn firefox_keeps_what_a_person_has_put_there() {
        let root = tempfile::tempdir().unwrap();
        let profile = root.path().join("profile");
        let extensions = profile.join("browser").join("extensions");
        std::fs::create_dir_all(&extensions).unwrap();
        std::fs::write(extensions.join("own@x.y.xpi"), "own").unwrap();
        let file = |id: &str| std::fs::read_to_string(extensions.join(format!("{id}.xpi"))).ok();

        let one = library(root.path(), "a@b.c", "v1", "1");
        install(&profile, Family::Firefox, &[one]).unwrap();
        assert_eq!(file("a@b.c").as_deref(), Some("1"));
        let newer = library(root.path(), "a@b.c", "v2", "22");
        install(&profile, Family::Firefox, &[newer]).unwrap();
        assert_eq!(file("a@b.c").as_deref(), Some("22"));
        install(&profile, Family::Firefox, &[]).unwrap();
        assert_eq!((file("a@b.c"), file("own@x.y")), (None, Some("own".into())));

        // A list from somebody else leads nowhere.
        std::fs::write(profile.join("prefs.js"), "x").unwrap();
        std::fs::write(profile.join(OURS), r#"["../../prefs.js", "..\\..\\x"]"#).unwrap();
        install(&profile, Family::Firefox, &[]).unwrap();
        assert!(profile.join("prefs.js").exists());
    }

    #[test]
    fn a_foreign_extension_that_may_change_the_proxy_is_found() {
        let root = tempfile::tempdir().unwrap();
        let profile = root.path();
        let default = profile.join("browser").join("Default");
        let (bad, good, part) = ("b".repeat(32), "c".repeat(32), "d".repeat(32));
        let copy = |id: &str| {
            let path = Path::new(id).join("1.0_0");
            std::fs::create_dir_all(default.join("Extensions").join(&path)).unwrap();
            path
        };
        let inside = root.path().join("resources");
        std::fs::create_dir(&inside).unwrap();
        let settings = json!({ "extensions": { "settings": {
            &bad: { "location": 1, "path": copy(&bad),
                "manifest": { "name": "Free VPN", "permissions": ["proxy"] } },
            &good: { "location": 1, "path": copy(&good),
                "manifest": { "name": "Notes", "permissions": ["storage"] } },
            &part: { "location": 5, "path": inside,
                "manifest": { "name": "Part", "permissions": ["proxy"] } },
        } } });
        std::fs::write(default.join("Secure Preferences"), settings.to_string()).unwrap();
        let find = |ours: &[Installed]| foreign_with_proxy(profile, Family::Chromium, ours);
        let found = find(&[]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Free VPN");
        let ours = Installed {
            browser_id: bad,
            folder: PathBuf::new(),
        };
        assert_eq!(find(&[ours]), []);
        found[0].remove().unwrap();
        assert_eq!(find(&[]), []);

        let extensions = profile.join("browser").join("extensions");
        std::fs::create_dir_all(&extensions).unwrap();
        std::fs::write(extensions.join("vpn@x.y.xpi"), "").unwrap();
        let addons = json!({ "addons": [
            { "id": "vpn@x.y", "defaultLocale": { "name": "VPN" },
              "userPermissions": { "permissions": ["proxy", "storage"] } },
            { "id": "builtin@x.y", "userPermissions": { "permissions": ["proxy"] } },
        ] });
        let list = profile.join("browser").join("extensions.json");
        std::fs::write(list, addons.to_string()).unwrap();
        let found = foreign_with_proxy(profile, Family::Firefox, &[]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "VPN");
    }

    #[test]
    fn a_folder_of_the_person_is_only_forgotten() {
        let (root, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let default = root.path().join("browser").join("Default");
        std::fs::create_dir_all(&default).unwrap();
        let (one, two, three) = ("b".repeat(32), "c".repeat(32), "d".repeat(32));
        // Of an extension in developer mode the browser remembers the way and the rights it has given.
        let unpacked = |id: &str, manifest: &str| {
            let folder = work.path().join(&id[..1]);
            std::fs::create_dir(&folder).unwrap();
            std::fs::write(folder.join("manifest.json"), manifest).unwrap();
            json!({ "location": 4, "path": folder, "granted_permissions": { "api": ["tabs"] } })
        };
        let settings = json!({ "extensions": { "settings": {
            &one: unpacked(&one, r#"{ "name": "Mine", // so far
                "optional_permissions": ["proxy"] }"#),
            &two: unpacked(&two, r#"{ "name": "__MSG_name__", "permissions": ["proxy"] }"#),
            &three: unpacked(&three, r#"{ "name": "Notes" }"#),
        } }, "homepage": "about:blank" });
        // Both files may tell of the same ones.
        for file in SETTINGS {
            std::fs::write(default.join(file), settings.to_string()).unwrap();
        }
        let find = || foreign_with_proxy(root.path(), Family::Chromium, &[]);
        let found = find();
        let names: Vec<_> = found.iter().map(|foreign| foreign.name.as_str()).collect();
        let second = work.path().join("c");
        assert_eq!(names, ["Mine", second.to_str().unwrap()]);
        for foreign in found {
            foreign.remove().unwrap();
        }
        assert_eq!(find(), []);
        for file in SETTINGS {
            let left = read(&default.join(file)).unwrap();
            let known = left["extensions"]["settings"].as_object().unwrap();
            assert_eq!(known.keys().collect::<Vec<_>>(), [&three]);
            assert_eq!(left["homepage"], "about:blank");
        }
        assert!(second.join("manifest.json").exists());
    }
}
