//! Into the folder of a profile and out of it (05 §9). The browser of the profile must not run.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use hp_domain::extension::Family;
use serde_json::Value;

use crate::crx::ChromeId;
use crate::package::{UNPACKED, XPI, is_gecko_id};

/// Of the profile, with a folder for each extension.
const UNPACKED_HERE: &str = "ext";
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

/// Each profile has files of its own: Chromium writes beside them.
fn for_chromium(folder: &Path, wanted: &[Installed]) -> io::Result<Vec<PathBuf>> {
    let mut there = Vec::new();
    for extension in wanted {
        let version = extension.folder.file_name().unwrap_or_default();
        let name = format!("{}-{}", extension.browser_id, version.to_string_lossy());
        there.push((folder.join(name), extension.folder.join(UNPACKED)));
    }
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
            link_all(from, &half)?;
            std::fs::rename(&half, ours)?;
        }
    }
    Ok(there.into_iter().map(|(ours, _)| ours).collect())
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
    if to.exists() {
        std::fs::remove_dir_all(to)?;
    }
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
    /// Without them the browser does not have it any more.
    files: PathBuf,
}

impl Foreign {
    pub fn remove(&self) -> io::Result<()> {
        if self.files.is_dir() {
            std::fs::remove_dir_all(&self.files)
        } else {
            remove(&self.files)
        }
    }
}

/// The extensions besides `ours` that may lead the browser past its proxy.
#[must_use]
pub fn foreign_with_proxy(profile: &Path, family: Family, ours: &[Installed]) -> Vec<Foreign> {
    let browser = profile.join("browser");
    let read = |path: PathBuf| {
        let content = std::fs::read(path).ok()?;
        serde_json::from_slice::<Value>(&content).ok()
    };
    let is_ours = |id: &str| ours.iter().any(|one| one.browser_id == id);
    let has_proxy = |rights: &Value| {
        let mut rights = rights.as_array().into_iter().flatten();
        rights.any(|right| right == "proxy")
    };
    let mut found = Vec::new();
    match family {
        Family::Chromium => {
            let default = browser.join("Default");
            for file in ["Secure Preferences", "Preferences"] {
                let settings = read(default.join(file));
                let settings = settings
                    .as_ref()
                    .and_then(|all| all.pointer("/extensions/settings"));
                for (id, extension) in settings.and_then(Value::as_object).into_iter().flatten() {
                    let files = default.join("Extensions").join(id);
                    let rights = [
                        &extension["manifest"]["permissions"],
                        &extension["manifest"]["optional_permissions"],
                        &extension["granted_permissions"]["api"],
                    ];
                    // The browser itself consists of extensions too, but has no files here.
                    if ChromeId::parse(id).is_some()
                        && !is_ours(id)
                        && rights.into_iter().any(has_proxy)
                        && files.exists()
                    {
                        let name = extension["manifest"]["name"].as_str().unwrap_or(id);
                        found.push(Foreign {
                            name: name.to_owned(),
                            files,
                        });
                    }
                }
            }
        }
        Family::Firefox => {
            let all = read(browser.join("extensions.json"));
            let all = all.as_ref().and_then(|all| all["addons"].as_array());
            for extension in all.into_iter().flatten() {
                let id = extension["id"].as_str().unwrap_or_default();
                let files = browser.join("extensions").join(format!("{id}.xpi"));
                let rights = [
                    &extension["userPermissions"]["permissions"],
                    &extension["optionalPermissions"]["permissions"],
                ];
                if is_gecko_id(id)
                    && !is_ours(id)
                    && rights.into_iter().any(has_proxy)
                    && files.exists()
                {
                    let name = extension["defaultLocale"]["name"].as_str().unwrap_or(id);
                    found.push(Foreign {
                        name: name.to_owned(),
                        files,
                    });
                }
            }
        }
    }
    found.dedup_by(|one, other| one.files == other.files);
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
        let folders = install(&profile, Family::Chromium, &[one.clone(), two]).unwrap();
        assert_eq!(folders.len(), 2);
        // What the browser writes there stays until the version changes.
        std::fs::write(folders[0].join("index"), "x").unwrap();
        // Finder leaves such a file in every folder somebody has looked into.
        std::fs::write(profile.join(UNPACKED_HERE).join(".DS_Store"), "").unwrap();
        assert_eq!(
            install(&profile, Family::Chromium, &[one]).unwrap(),
            folders[..1]
        );
        assert!(folders[0].join("index").exists() && !folders[1].exists());

        let newer = library(root.path(), "one", "v3", "3");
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
        let (bad, good) = ("b".repeat(32), "c".repeat(32));
        for id in [&bad, &good] {
            std::fs::create_dir_all(default.join("Extensions").join(id)).unwrap();
        }
        let settings = json!({ "extensions": { "settings": {
            &bad: { "manifest": { "name": "Free VPN", "permissions": ["proxy"] } },
            &good: { "manifest": { "name": "Notes", "permissions": ["storage"] } },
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
}
