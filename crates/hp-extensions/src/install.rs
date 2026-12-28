//! Into the folder of a profile and out of it (05 §9). The browser of the profile must not run.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

use hp_domain::extension::Family;
use hp_platform::files::{patiently, remove, replace};
use serde_json::Value;

use crate::archive::{self, Entry};
use crate::manifest::{self, Manifest};
use crate::package::{UNPACKED, XPI, is_gecko_id};
use crate::second;

/// Of the profile, with a folder for each extension.
const UNPACKED_HERE: &str = "ext";
/// Inside that folder, when the extension has its button beside it (see [`second`]).
const MAIN: &str = "main";
const BUTTON: &str = "button";
/// Beside the two: the version of the program that has made them. The next one may make them better.
const MADE_BY: &str = "made-by";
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
        if !ours.exists() || is_of_another_program(ours) && from.exists() {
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
                std::fs::write(half.join(MADE_BY), env!("CARGO_PKG_VERSION"))?;
            } else {
                link_all(from, &half)?;
            }
            remove(ours)?;
            patiently(|| std::fs::rename(&half, ours))?;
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

/// Whether the folder has an extension that Chromium takes as it is.
fn is_plain(ours: &Path) -> bool {
    ours.join(manifest::NAME).exists()
}

fn is_of_another_program(ours: &Path) -> bool {
    let made_by = || std::fs::read(ours.join(MADE_BY)).unwrap_or_default();
    !is_plain(ours) && made_by() != env!("CARGO_PKG_VERSION").as_bytes()
}

/// The folder of an extension, or those of an extension and its button.
fn parts(ours: &Path) -> Vec<PathBuf> {
    if is_plain(ours) {
        return vec![ours.to_path_buf()];
    }
    let both = [MAIN, BUTTON].map(|part| ours.join(part));
    both.into_iter().filter(|part| part.exists()).collect()
}

/// The packages we have put into a profile of Firefox. The folder may have come from somebody else, so
/// every name is to be judged again.
fn ours_in_firefox(profile: &Path) -> BTreeSet<String> {
    let list = std::fs::read(profile.join(OURS)).ok();
    let list = list.and_then(|list| serde_json::from_slice(&list).ok());
    list.unwrap_or_default()
}

fn for_firefox(profile: &Path, wanted: &[Installed]) -> io::Result<()> {
    let folder = profile.join("browser").join("extensions");
    let (list, before) = (profile.join(OURS), ours_in_firefox(profile));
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
    Files(PathBuf),
    /// Chromium goes by its settings in `folder`, even when the files are gone. A copy nobody names
    /// it clears away by itself, and files elsewhere belong to the person.
    Settings {
        folder: PathBuf,
        id: String,
    },
}

impl Foreign {
    pub fn remove(&self) -> io::Result<()> {
        match &self.place {
            Place::Files(files) => remove(files),
            Place::Settings { folder, id } => forget(folder, id),
        }
    }
}

/// Where Chromium keeps what it knows of its extensions.
const SETTINGS: [&str; 2] = ["Secure Preferences", "Preferences"];
/// The browser itself consists of extensions too. Its settings number the ways an extension has come
/// by, and this is the one of its own parts, `kComponent`: it knows them without the settings.
const PART_OF_THE_BROWSER: u64 = 5;
/// `kInternal` and `kUnpacked`: the person has put it into the browser, from a store or from a folder.
const BY_HAND: [u64; 2] = [1, 4];

/// The settings of a browser. A file that is not there has nothing in it.
fn read(path: &Path) -> io::Result<Value> {
    let content = patiently(|| std::fs::read(path).or_else(nothing))?;
    if content.is_empty() {
        return Ok(Value::Null);
    }
    Ok(serde_json::from_slice(&content)?)
}

/// The same for what the browser is going to find there: a damaged file it begins anew.
fn read_if_whole(path: &Path) -> io::Result<Value> {
    use io::ErrorKind::{InvalidData, UnexpectedEof};
    read(path).or_else(|error| match error.kind() {
        InvalidData | UnexpectedEof => Ok(Value::Null),
        _ => Err(error),
    })
}

/// What is not there has nothing in it.
fn nothing<T: Default>(error: io::Error) -> io::Result<T> {
    match error.kind() {
        io::ErrorKind::NotFound => Ok(T::default()),
        _ => Err(error),
    }
}

fn forget(folder: &Path, id: &str) -> io::Result<()> {
    for file in SETTINGS.map(|file| folder.join(file)) {
        let mut settings = read_if_whole(&file)?;
        let known = settings.pointer_mut("/extensions/settings");
        let known = known.and_then(Value::as_object_mut);
        if known.is_some_and(|known| known.remove(id).is_some()) {
            replace(&file, &serde_json::to_vec(&settings)?)?;
        }
    }
    Ok(())
}

/// The extensions the person has put into the browser itself: their names by their identifiers.
pub fn by_hand(profile: &Path, family: Family) -> io::Result<BTreeMap<String, String>> {
    let browser = profile.join("browser");
    match family {
        Family::Chromium => by_hand_in_chromium(&browser.join("Default")),
        Family::Firefox => by_hand_in_firefox(&browser, &ours_in_firefox(profile)),
    }
}

fn by_hand_in_chromium(folder: &Path) -> io::Result<BTreeMap<String, String>> {
    let mut found = BTreeMap::new();
    for file in SETTINGS {
        let settings = read(&folder.join(file))?;
        for (id, extension) in known_in(&settings) {
            if BY_HAND.iter().any(|way| extension["location"] == *way) {
                found.insert(id.clone(), name_of(folder, id, extension));
            }
        }
    }
    Ok(found)
}

fn by_hand_in_firefox(
    browser: &Path,
    ours: &BTreeSet<String>,
) -> io::Result<BTreeMap<String, String>> {
    let mut found = BTreeMap::new();
    let entries = match std::fs::read_dir(browser.join("extensions")) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(found),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        let file = entry.file_name().to_string_lossy().into_owned();
        // We put only packages there. A folder, or a file that leads to one, has no ending.
        let package = file.strip_suffix(".xpi");
        if package.is_some_and(|id| ours.contains(id)) {
            continue;
        }
        let id = package.unwrap_or(&file).to_owned();
        let manifest = manifest_there(&entry.path());
        let name = manifest.as_ref().and_then(name_in).unwrap_or(&id);
        found.insert(id.clone(), name.to_owned());
    }
    Ok(found)
}

/// What the settings of Chromium tell of extensions.
fn known_in(settings: &Value) -> impl Iterator<Item = (&String, &Value)> {
    let known = settings.pointer("/extensions/settings");
    known.and_then(Value::as_object).into_iter().flatten()
}

fn name_of(folder: &Path, id: &str, extension: &Value) -> String {
    let there = manifest_of(folder, id, extension);
    let name = name_in(&extension["manifest"]).or_else(|| name_in(&there));
    name.or_else(|| extension["path"].as_str())
        .unwrap_or(id)
        .to_owned()
}

/// The manifest among the files of the extension.
fn manifest_of(folder: &Path, id: &str, extension: &Value) -> Value {
    let path = extension["path"].as_str().unwrap_or(id);
    manifest_there(&folder.join("Extensions").join(path)).unwrap_or_default()
}

/// The extensions besides `ours` that may lead the browser past its proxy, or may do anything. An
/// error tells that nobody knows.
pub fn foreign_with_proxy(
    profile: &Path,
    family: Family,
    ours: &[Installed],
) -> io::Result<Vec<Foreign>> {
    let browser = profile.join("browser");
    let is_ours = |id: &str| ours.iter().any(|one| one.browser_id == id);
    match family {
        Family::Chromium => in_chromium(&browser.join("Default"), is_ours),
        Family::Firefox => in_firefox(&browser, is_ours),
    }
}

fn wants_proxy(manifest: &Value) -> bool {
    has_proxy(&manifest["permissions"]) || has_proxy(&manifest["optional_permissions"])
}

fn has_proxy(rights: &Value) -> bool {
    let mut rights = rights.as_array().into_iter().flatten();
    rights.any(|right| right == "proxy")
}

/// The words of a translation are in other files.
fn name_in(manifest: &Value) -> Option<&str> {
    let name = manifest["name"].as_str();
    name.filter(|name| !name.starts_with("__MSG_"))
}

fn in_chromium(folder: &Path, is_ours: impl Fn(&str) -> bool) -> io::Result<Vec<Foreign>> {
    // By their identifiers: both files of the settings may tell of one extension.
    let mut found = BTreeMap::new();
    for file in SETTINGS {
        let settings = read_if_whole(&folder.join(file))?;
        for (id, extension) in known_in(&settings) {
            let there = manifest_of(folder, id, extension);
            let is_known = is_ours(id) || extension["location"] == PART_OF_THE_BROWSER;
            if has_set_proxy(extension) || !is_known && may_set_proxy(extension, &there) {
                let name = name_of(folder, id, extension);
                let place = Place::Settings {
                    folder: folder.to_path_buf(),
                    id: id.clone(),
                };
                found.insert(id.clone(), Foreign { name, place });
            }
        }
    }
    Ok(found.into_values().collect())
}

/// It counts from the start and above the arguments, whatever has become of the extension.
fn has_set_proxy(extension: &Value) -> bool {
    let of_windows = [
        "preferences",
        "regular_only_preferences",
        "incognito_preferences",
    ];
    let mut set = of_windows.iter().map(|kind| &extension[kind]["proxy"]);
    set.any(|proxy| !proxy.is_null())
}

/// Chromium goes by the manifest it remembers, by the one that is `there` when the language has
/// changed, and by that of a newer version when its turn comes.
fn may_set_proxy(extension: &Value, there: &Value) -> bool {
    let newer = &extension["idle_install_info"]["manifest"];
    let mut manifests = [&extension["manifest"], there, newer].into_iter();
    manifests.any(wants_proxy) || has_proxy(&extension["granted_permissions"]["api"])
}

/// By what lies in the folders Firefox takes extensions from at its start: its own list of them is
/// from its last run, and may be from somebody else.
fn in_firefox(browser: &Path, is_ours: impl Fn(&str) -> bool) -> io::Result<Vec<Foreign>> {
    let folder = browser.join("extensions");
    let entries = |folder: &Path| {
        let entries = std::fs::read_dir(folder).and_then(Iterator::collect::<io::Result<Vec<_>>>);
        entries.or_else(nothing)
    };
    // The package of an extension of ours gets there from the library.
    let not_ours = entries(&folder)?.into_iter().filter(|entry| {
        let name = entry.file_name();
        let id = name.to_str().and_then(|name| name.strip_suffix(".xpi"));
        !id.is_some_and(&is_ours) || entry.path().is_dir()
    });
    // What waits there takes the place of whatever has its name.
    let waiting = entries(&folder.join("staged"))?;
    let mut found: Vec<Foreign> = not_ours
        .chain(waiting)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let id = name.strip_suffix(".xpi").unwrap_or(&name);
            // Firefox passes over everything with another name.
            if !(id.contains('@') || id.starts_with('{')) {
                return None;
            }
            let manifest = manifest_there(&entry.path());
            let is_harmless = manifest.as_ref().is_some_and(is_harmless);
            (!is_harmless).then(|| Foreign {
                name: manifest.as_ref().and_then(name_in).unwrap_or(id).to_owned(),
                place: Place::Files(entry.path()),
            })
        })
        .collect();
    found.sort_by(|one, other| one.name.cmp(&other.name));
    Ok(found)
}

/// Of a package of Firefox, or of a folder. `None`: nobody can tell what the browser makes of it.
/// Firefox takes a file without the ending for the way to a folder, whatever else is in it.
fn manifest_there(extension: &Path) -> Option<Value> {
    let content = if extension.is_dir() {
        std::fs::read(extension.join(manifest::NAME)).ok()?
    } else if extension.extension().is_some_and(|ending| ending == "xpi") {
        archive::manifest_for_firefox(&std::fs::read(extension).ok()?)?
    } else {
        return None;
    };
    manifest::parse(&content).map(Value::Object)
}

/// With an interface of its own making an extension has every right the browser has.
fn is_harmless(manifest: &Value) -> bool {
    !wants_proxy(manifest) && manifest["experiment_apis"].is_null()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::sample;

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

    /// As an antivirus does it: Windows gives a folder no other name while a file in it is open.
    #[cfg(windows)]
    #[test]
    fn files_somebody_looks_at_do_not_keep_an_extension_out() {
        use std::time::Duration;

        let root = tempfile::tempdir().unwrap();
        let profile = root.path().join("profile");
        let one = library(root.path(), "one", "v1", "1");
        let folder = profile.join(UNPACKED_HERE);
        let (new, ours) = (folder.join("new"), own_folder(&folder, &one));
        let looks = std::thread::spawn(move || {
            while !ours.exists() {
                if let Ok(held) = std::fs::File::open(new.join(manifest::NAME)) {
                    std::thread::sleep(Duration::from_secs(1));
                    drop(held);
                    return;
                }
            }
        });
        install(&profile, Family::Chromium, &[one]).unwrap();
        looks.join().unwrap();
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
    fn a_pair_of_another_program_is_made_anew() {
        let root = tempfile::tempdir().unwrap();
        let profile = root.path().join("profile");
        let [old, new] = [("one", 2), ("two", 3)].map(|(id, version)| {
            let one = library(root.path(), id, id, "1");
            let manifest = json!({ "manifest_version": version, "key": "a2V5" }).to_string();
            std::fs::write(one.folder.join(UNPACKED).join(manifest::NAME), manifest).unwrap();
            one
        });
        let both = [old, new];
        let install = || install(&profile, Family::Chromium, &both).unwrap();
        let folders = install();
        let written = || folders.iter().map(|folder| folder.join("index").exists());
        let write = || {
            for folder in &folders {
                std::fs::write(folder.join("index"), "x").unwrap();
            }
        };
        write();
        assert_eq!(install(), folders);
        assert_eq!(written().collect::<Vec<_>>(), [true, true]);
        let mark = folders[0].with_file_name(MADE_BY);
        std::fs::write(&mark, "0.0.1").unwrap();
        assert_eq!(install(), folders);
        assert_eq!(written().collect::<Vec<_>>(), [false, true]);

        // One that nobody can make anew is better than none.
        write();
        std::fs::remove_file(mark).unwrap();
        let broken = both[0].folder.join(UNPACKED).join(manifest::NAME);
        std::fs::write(broken, "{").unwrap();
        assert!(super::install(&profile, Family::Chromium, &both).is_err());
        assert_eq!(written().collect::<Vec<_>>(), [true, true]);
        std::fs::remove_dir_all(root.path().join("library")).unwrap();
        assert_eq!(install(), folders);
        assert_eq!(written().collect::<Vec<_>>(), [true, true]);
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

    fn told(profile: &Path, settings: &Value) {
        let default = profile.join("browser").join("Default");
        std::fs::create_dir_all(&default).unwrap();
        let settings = json!({ "extensions": { "settings": settings } });
        std::fs::write(default.join("Secure Preferences"), settings.to_string()).unwrap();
    }

    #[test]
    fn a_foreign_extension_that_may_change_the_proxy_is_found() {
        let root = tempfile::tempdir().unwrap();
        let profile = root.path();
        let proxy = json!({ "name": "Free VPN", "permissions": ["proxy"] });
        let notes = json!({ "name": "Notes", "permissions": ["storage"] });
        let changed = profile.join("browser/Default/Extensions/changed/1.0_0");
        std::fs::create_dir_all(&changed).unwrap();
        std::fs::write(changed.join(manifest::NAME), proxy.to_string()).unwrap();
        for (extension, name) in [
            (
                json!({ "location": 1, "path": "a/1.0_0", "manifest": proxy }),
                "Free VPN",
            ),
            (
                json!({ "location": 1, "path": "changed/1.0_0", "manifest": notes }),
                "Notes",
            ),
            (
                json!({ "manifest": notes, "idle_install_info": { "manifest": proxy } }),
                "Notes",
            ),
            // One of a folder of the person, of which nothing is left.
            (
                json!({ "location": 4, "path": "/gone", "granted_permissions": { "api": ["proxy"] } }),
                "/gone",
            ),
        ] {
            let id = "b".repeat(32);
            told(
                profile,
                &json!({ &id: extension, "c": { "manifest": notes } }),
            );
            let find =
                |ours: &[Installed]| foreign_with_proxy(profile, Family::Chromium, ours).unwrap();
            let found = find(&[]);
            assert_eq!(found.len(), 1, "{extension}");
            assert_eq!(found[0].name, name);
            let ours = Installed {
                browser_id: id,
                folder: PathBuf::new(),
            };
            assert_eq!(find(&[ours]), []);
            found[0].remove().unwrap();
            assert_eq!(find(&[]), []);
        }
        let settings = profile.join("browser/Default/Secure Preferences");
        let settings = read(&settings).unwrap();
        let left = json!({ "extensions": { "settings": { "c": { "manifest": notes } } } });
        assert_eq!(settings, left);
    }

    /// The numbers of the ways are the browser's own, and anybody can write one down.
    #[test]
    fn an_extension_that_has_set_the_proxy_is_found_whatever_it_says_it_is() {
        let root = tempfile::tempdir().unwrap();
        let ours = Installed {
            browser_id: "ours".to_owned(),
            folder: PathBuf::new(),
        };
        let ours = std::slice::from_ref(&ours);
        let find = || foreign_with_proxy(root.path(), Family::Chromium, ours).unwrap();
        let direct = json!({ "proxy": { "mode": "direct" } });
        for kind in [
            "preferences",
            "regular_only_preferences",
            "incognito_preferences",
        ] {
            told(
                root.path(),
                &json!({
                    "part": { "location": 5, "manifest": { "permissions": ["proxy"] }, kind: {} },
                    "B": { "location": 5, "path": "B", kind: direct },
                    "ours": { "location": 8, "path": "ours", kind: direct },
                }),
            );
            let found = find();
            let names: Vec<_> = found.iter().map(|foreign| &foreign.name).collect();
            assert_eq!(names, ["B", "ours"], "{kind}");
            for foreign in found {
                foreign.remove().unwrap();
            }
            assert_eq!(find(), []);
        }
    }

    #[test]
    fn firefox_is_asked_about_by_its_packages_and_not_by_its_list() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("browser").join("extensions");
        let staged = folder.join("staged");
        std::fs::create_dir_all(&staged).unwrap();
        let package = |manifest: Value| {
            let mut whole = json!({ "manifest_version": 2, "version": "1" });
            whole
                .as_object_mut()
                .unwrap()
                .extend(manifest.as_object().unwrap().clone());
            sample::zip(&[(manifest::NAME, &whole.to_string())])
        };
        let vpn = package(json!({ "name": "VPN", "permissions": ["proxy", "storage"] }));
        let notes = package(json!({ "name": "Notes", "permissions": ["storage"] }));
        let later = package(json!({ "name": "Later", "optional_permissions": ["proxy"] }));
        let deep = package(json!({ "name": "Deep", "experiment_apis": { "a": {} } }));
        for (name, content) in [
            ("vpn@x.y.xpi", &vpn),
            ("ours@x.y.xpi", &vpn),
            ("notes@x.y.xpi", &notes),
            ("later@x.y.xpi", &later),
            ("{446900e4-71c2-419f-a6a7-df9c091e268b}.xpi", &deep),
            ("broken@x.y.xpi", &b"PK".to_vec()),
            // Whatever is in such a file, it leads to a folder.
            ("pointer@x.y", &notes),
            ("staged/ours@x.y.xpi", &vpn),
            (".DS_Store", &b"x".to_vec()),
        ] {
            std::fs::write(folder.join(name), content).unwrap();
        }
        // The first wins over the package of the same name, and no file can take the place of the other.
        for name in ["ours@x.y", "also@x.y.xpi"] {
            std::fs::create_dir(folder.join(name)).unwrap();
            let unpacked = r#"{ "name": "Unpacked", "permissions": ["proxy"] }"#;
            std::fs::write(folder.join(name).join(manifest::NAME), unpacked).unwrap();
        }

        let ours = ["ours@x.y", "also@x.y"].map(|id| Installed {
            browser_id: id.to_owned(),
            folder: PathBuf::new(),
        });
        let find = || foreign_with_proxy(root.path(), Family::Firefox, &ours).unwrap();
        let names: Vec<_> = find().into_iter().map(|foreign| foreign.name).collect();
        let all = [
            "Deep",
            "Later",
            "Unpacked",
            "Unpacked",
            "VPN",
            "VPN",
            "broken@x.y",
            "pointer@x.y",
        ];
        assert_eq!(names, all);
        for foreign in find() {
            foreign.remove().unwrap();
        }
        assert_eq!(find(), []);
        let left = ["ours@x.y.xpi", "notes@x.y.xpi"];
        assert!(left.iter().all(|name| folder.join(name).exists()));
        assert_eq!(std::fs::read_dir(staged).unwrap().count(), 0);
    }

    #[test]
    fn whatever_the_person_has_put_into_the_browser_is_known() {
        let profile = tempfile::tempdir().unwrap();
        let profile = profile.path();
        assert_eq!(by_hand(profile, Family::Chromium).unwrap(), <_>::default());
        assert_eq!(by_hand(profile, Family::Firefox).unwrap(), <_>::default());
        let (default, packages) = (
            profile.join("browser/Default"),
            profile.join("browser/extensions"),
        );
        std::fs::create_dir_all(&default).unwrap();
        std::fs::create_dir_all(&packages).unwrap();
        let settings = json!({ "extensions": { "settings": {
            "store": { "location": 1, "manifest": { "name": "Notes" } },
            "folder": { "location": 4, "manifest": { "name": "Work" } },
            "ours": { "location": 8, "manifest": { "name": "Clock" } },
            "of the browser": { "location": 5 },
        } } });
        std::fs::write(default.join(SETTINGS[0]), settings.to_string()).unwrap();
        let of = |pairs: [(&str, &str); 2]| {
            let pairs = pairs.map(|(id, name)| (id.to_owned(), name.to_owned()));
            BTreeMap::from(pairs)
        };
        let known = of([("store", "Notes"), ("folder", "Work")]);
        assert_eq!(by_hand(profile, Family::Chromium).unwrap(), known);

        for file in ["ours@test.xpi", "store@test.xpi", "folder@test"] {
            std::fs::write(packages.join(file), "").unwrap();
        }
        std::fs::write(profile.join(OURS), r#"["ours@test", "folder@test"]"#).unwrap();
        let known = of([("store@test", "store@test"), ("folder@test", "folder@test")]);
        assert_eq!(by_hand(profile, Family::Firefox).unwrap(), known);
        std::fs::write(default.join(SETTINGS[1]), "{").unwrap();
        assert!(
            by_hand(profile, Family::Chromium).is_err(),
            "nobody can tell"
        );
    }

    #[test]
    fn settings_nobody_can_read_are_not_taken_for_a_browser_without_extensions() {
        let root = tempfile::tempdir().unwrap();
        let find = || foreign_with_proxy(root.path(), Family::Chromium, &[]);
        assert_eq!(find().unwrap(), []);
        let settings = root.path().join("browser/Default").join(SETTINGS[0]);
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        // The browser begins these anew.
        std::fs::write(&settings, "{").unwrap();
        assert_eq!(find().unwrap(), []);
        std::fs::remove_file(&settings).unwrap();
        std::fs::create_dir(&settings).unwrap();
        find().unwrap_err();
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
        let find = || foreign_with_proxy(root.path(), Family::Chromium, &[]).unwrap();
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
