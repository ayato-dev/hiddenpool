//! The tabs a browser goes on with. Whoever opens the browser of a profile for a moment would
//! leave one empty tab in their place, so they lie beside it meanwhile.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;

use hp_domain::extension::Family;
use hp_platform::files::{patiently, remove_folder};
use serde_json::Value;

/// Where they lie, in the folder of the profile. There they are always whole.
const KEPT: &str = "tabs";
const HALF: &str = "tabs.new";

/// What a browser writes down of its windows, below its own folder. The names are those of the
/// sources of Chromium and Firefox 159.
fn written(family: Family) -> &'static [&'static str] {
    match family {
        Family::Chromium => &["Default/Sessions"],
        Family::Firefox => &[
            "sessionstore.jsonlz4",
            "sessionstore-backups",
            "sessionCheckpoints.json",
        ],
    }
}

/// Call before the browser starts. `folder`: that of the profile.
pub fn keep_tabs(folder: &Path, family: Family) -> io::Result<()> {
    let (browser, half) = (folder.join("browser"), folder.join(HALF));
    remove_folder(&half)?;
    fs::create_dir_all(&half)?;
    for name in written(family) {
        copy(&browser.join(name), &half.join(name))?;
    }
    patiently(|| fs::rename(&half, folder.join(KEPT)))
}

/// Call when the browser has ended, and before every start: a crash may have come in between.
/// Does nothing when no tabs are kept.
pub fn bring_tabs_back(folder: &Path, family: Family) -> io::Result<()> {
    let (browser, kept) = (folder.join("browser"), folder.join(KEPT));
    if !kept.exists() {
        return Ok(());
    }
    for name in written(family) {
        let place = browser.join(name);
        patiently(|| remove(&place))?;
        copy(&kept.join(name), &place)?;
    }
    // Gone at once: what is left of half a copy must not take the place of the tabs.
    let half = folder.join(HALF);
    remove_folder(&half)?;
    patiently(|| fs::rename(&kept, &half))?;
    patiently(|| remove_folder(&half))
}

/// Whether a browser that has just ended begins anew by itself, with the tabs it had. Both write that
/// down at their end and strike it out at their next start.
#[must_use]
pub fn begins_anew(folder: &Path) -> bool {
    let read = |name: &str| fs::read(folder.join("browser").join(name)).unwrap_or_default();
    let state: Value = serde_json::from_slice(&read("Local State")).unwrap_or_default();
    let of_firefox = read("prefs.js");
    let of_firefox = String::from_utf8_lossy(&of_firefox);
    let is_set = |name: &str| {
        let line = format!("user_pref(\"browser.sessionstore.{name}\", true);");
        of_firefox.lines().any(|other| other == line)
    };
    // The second one tells that the whole computer begins anew.
    let is_firefox = is_set("resume_session_once") && !is_set("resuming_after_os_restart");
    is_firefox || state["was"]["restarted"] == true
}

/// A file or a folder with everything in it. What is not there is not copied.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if from.is_dir() {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy(&entry.path(), &to.join(entry.file_name()))?;
        }
    } else if from.exists() {
        if let Some(folder) = to.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::copy(from, to)?;
    }
    Ok(())
}

fn remove(path: &Path) -> io::Result<()> {
    if path.is_dir() {
        return remove_folder(path);
    }
    match fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_tells_that_it_begins_anew() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        assert!(!begins_anew(folder));
        for (is_told, state) in [
            (true, r#"{"was":{"restarted":true}}"#),
            (false, r#"{"was":{"restarted":false}}"#),
            (false, "{"),
        ] {
            write(folder, "Local State", state);
            assert_eq!(begins_anew(folder), is_told, "{state}");
        }
        let line = |name: &str| format!("user_pref(\"browser.sessionstore.{name}\", true);\n");
        let once = line("resume_session_once");
        write(folder, "prefs.js", &format!("// Mozilla\n{once}"));
        assert!(begins_anew(folder));
        let with_the_computer = once + &line("resuming_after_os_restart");
        write(folder, "prefs.js", &with_the_computer);
        assert!(!begins_anew(folder));
    }

    fn write(folder: &Path, name: &str, text: &str) {
        let file = folder.join("browser").join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    /// The files of the browser with what is in them, and what else lies in the folder.
    fn all(folder: &Path, below: &str) -> Vec<String> {
        let mut all = Vec::new();
        for entry in fs::read_dir(folder.join(below)).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            let name = if below.is_empty() {
                name
            } else {
                format!("{below}/{name}")
            };
            if folder.join(&name).is_dir() {
                all.extend(self::all(folder, &name));
            } else {
                all.push(format!(
                    "{name}={}",
                    fs::read_to_string(folder.join(&name)).unwrap()
                ));
            }
        }
        all.sort();
        all
    }

    #[test]
    fn whatever_a_browser_does_meanwhile_its_tabs_come_back_as_they_were() {
        let of_chromium = [("Default/Sessions/Session_1", "twenty tabs")];
        // After a crash of Firefox there is no file with the last tabs, only the backups.
        let of_firefox = [
            ("sessionstore-backups/recovery.jsonlz4", "twenty tabs"),
            ("sessionCheckpoints.json", "{}"),
        ];
        for (family, before, meanwhile) in [
            (
                Family::Chromium,
                &of_chromium[..],
                "Default/Sessions/Session_2",
            ),
            (Family::Firefox, &of_firefox[..], "sessionstore.jsonlz4"),
        ] {
            let folder = tempfile::tempdir().unwrap();
            let folder = folder.path();
            write(folder, "cookies", "old");
            for (name, text) in before {
                write(folder, name, text);
            }
            let whole = all(folder, "");
            keep_tabs(folder, family).unwrap();
            for (name, _) in before {
                write(folder, name, "one empty tab");
            }
            write(folder, meanwhile, "one empty tab");
            bring_tabs_back(folder, family).unwrap();
            assert_eq!(all(folder, ""), whole);

            // Nobody has kept anything since.
            write(folder, "cookies", "new");
            write(folder, meanwhile, "new tabs");
            let whole = all(folder, "");
            bring_tabs_back(folder, family).unwrap();
            assert_eq!(all(folder, ""), whole);
        }
    }

    #[test]
    fn tabs_that_are_not_kept_as_a_whole_change_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        write(folder, "Default/Sessions/Session_1", "twenty tabs");
        fs::create_dir_all(folder.join(HALF)).unwrap();
        bring_tabs_back(folder, Family::Chromium).unwrap();
        let tabs = "browser/Default/Sessions/Session_1=twenty tabs";
        assert_eq!(all(folder, ""), [tabs]);
        keep_tabs(folder, Family::Chromium).unwrap();
        bring_tabs_back(folder, Family::Chromium).unwrap();
        assert_eq!(all(folder, ""), [tabs]);
    }
}
