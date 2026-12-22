//! Camoucat (02 §7): the fingerprint goes into the environment, cut into pieces.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::io;

use hp_domain::identity::Geo;
use hp_domain::profile::Startup;
use hp_platform::process::{SpawnSpec, environment_without};
use serde_json::{Map, Value, json};

use super::{Launch, files, is_unwanted};

/// The longest piece the browser reads, in units of UTF-16.
const PIECE: usize = 2047;
/// The browser refuses a site without asking.
const BLOCK: u8 = 2;

pub fn prepare(launch: &Launch<'_>, cores: u16, fonts: &[String]) -> io::Result<SpawnSpec> {
    let data = launch.data();
    let prefs = prefs(launch.identity.geo.as_ref());
    // What the browser has saved would win over what it is given.
    let names: Vec<&str> = prefs.keys().map(String::as_str).collect();
    files::drop_prefs(&data.join("prefs.js"), &names)?;
    files::write(&data.join("user.js"), user_js(launch).as_bytes())?;

    let config = config(launch.identity.geo.as_ref(), cores, fonts);
    let mut env = environment_without(is_unwanted);
    env.extend(pieces("CAMOU_CONFIG", &Value::Object(config).to_string()));
    env.extend(pieces(
        "CAMOU_PREFS",
        &ascii(&Value::Object(prefs).to_string()),
    ));
    env.push(("MOZ_DISABLE_SAFE_MODE_KEY".into(), "1".into()));

    let mut args = vec![
        OsString::from("-no-remote"),
        "-profile".into(),
        data.into(),
        // Otherwise the process we start only starts another one and ends.
        "-wait-for-browser".into(),
    ];
    if let Some(window) = launch.options.window {
        args.extend(["-width".into(), window.width.to_string().into()]);
        args.extend(["-height".into(), window.height.to_string().into()]);
    }
    args.extend(launch.pages().map(OsString::from));
    Ok(SpawnSpec {
        program: launch.executable.to_path_buf(),
        args,
        env,
    })
}

/// What pages are told. The screen, the graphics card and the voices are those of the
/// computer, so they are not named.
fn config(geo: Option<&Geo>, cores: u16, fonts: &[String]) -> Map<String, Value> {
    let mut config = Map::new();
    let mut set = |key: &str, value: Value| {
        config.insert(key.to_owned(), value);
    };
    set("navigator.hardwareConcurrency", json!(cores));
    if !fonts.is_empty() {
        set("fonts", json!(fonts));
    }
    if let Some(geo) = geo {
        let main = geo.languages.first().map_or("", String::as_str);
        let (language, region) = main.split_once('-').unwrap_or((main, ""));
        set("locale:language", json!(language));
        if !region.is_empty() {
            set("locale:region", json!(region));
        }
        set("locale:all", json!(geo.languages.join(", ")));
        set("timezone", json!(geo.time_zone));
    }
    config
}

/// Preferences that belong to the fingerprint. They are not saved in the profile.
fn prefs(geo: Option<&Geo>) -> Map<String, Value> {
    let mut prefs = Map::new();
    prefs.insert("permissions.default.geo".to_owned(), json!(BLOCK));
    if let Some(main) = geo.and_then(|geo| geo.languages.first()) {
        prefs.insert("intl.locale.requested".to_owned(), json!(main));
        if let Some((_, region)) = main.split_once('-') {
            prefs.insert("browser.search.region".to_owned(), json!(region));
        }
    }
    prefs
}

/// Written anew before every start. A preference stays in the profile once it was there, so
/// each is written in both of its states.
fn user_js(launch: &Launch<'_>) -> String {
    let startup = if launch.options.startup == Startup::RestoreLast {
        3
    } else {
        1
    };
    let prefs: [(&str, Value); 12] = [
        // No question may stand in the way of closing or starting.
        ("browser.tabs.warnOnClose", json!(false)),
        ("browser.warnOnQuit", json!(false)),
        ("browser.warnOnQuitShortcut", json!(false)),
        ("browser.sessionstore.warnOnQuit", json!(false)),
        ("browser.shell.checkDefaultBrowser", json!(false)),
        ("toolkit.startup.max_resumed_crashes", json!(-1)),
        // The cache of an ordinary Firefox; Camoucat comes without one.
        ("browser.cache.memory.enable", json!(true)),
        ("browser.cache.disk_cache_ssl", json!(true)),
        ("browser.cache.disk.smart_size.enabled", json!(true)),
        ("browser.download.folderList", json!(2)),
        ("browser.download.dir", json!(launch.downloads())),
        ("browser.startup.page", json!(startup)),
    ];
    let mut text =
        String::from("// HiddenPool writes this file before every start of the profile.\n");
    for (name, value) in prefs {
        // A JSON string is a string of JavaScript as well.
        // Writing into a String cannot fail.
        let _ = writeln!(text, "user_pref(\"{name}\", {value});");
    }
    text
}

/// `NAME_1`, `NAME_2`… Cut between characters: the browser reads each piece by itself.
fn pieces(name: &str, text: &str) -> Vec<(OsString, OsString)> {
    let mut pieces = vec![String::new()];
    let mut length = 0;
    for character in text.chars() {
        if length + character.len_utf16() > PIECE {
            pieces.push(String::new());
            length = 0;
        }
        length += character.len_utf16();
        if let Some(piece) = pieces.last_mut() {
            piece.push(character);
        }
    }
    pieces
        .into_iter()
        .enumerate()
        .map(|(ix, piece)| (format!("{name}_{}", ix + 1).into(), piece.into()))
        .collect()
}

/// The script that reads the preferences knows only the letters of ASCII.
fn ascii(json: &str) -> String {
    let mut text = String::with_capacity(json.len());
    for character in json.chars() {
        if character.is_ascii() {
            text.push(character);
        } else {
            for unit in character.encode_utf16(&mut [0; 2]) {
                // Writing into a String cannot fail.
                let _ = write!(text, "\\u{unit:04x}");
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use hp_domain::identity::Machine;
    use hp_domain::profile::{LaunchOptions, StartPage};

    use super::*;
    use crate::launch::tests::{identity, launch};

    fn machine() -> Machine {
        Machine::Camoucat {
            cores: 8,
            fonts: vec!["Arial".to_owned(), "Segoe UI".to_owned()],
        }
    }

    #[test]
    fn pages_are_told_what_the_identity_says() {
        let identity = identity(machine());
        let config = config(identity.geo.as_ref(), 8, &["Arial".to_owned()]);
        assert_eq!(
            Value::Object(config),
            json!({
                "navigator.hardwareConcurrency": 8,
                "fonts": ["Arial"],
                "locale:language": "de",
                "locale:region": "DE",
                "locale:all": "de-DE, de",
                "timezone": "Europe/Berlin",
            })
        );
        assert_eq!(
            Value::Object(prefs(identity.geo.as_ref())),
            json!({
                "permissions.default.geo": 2,
                "intl.locale.requested": "de-DE",
                "browser.search.region": "DE",
            })
        );
        // Nothing is known: the browser keeps what the computer says.
        let silent = json!({ "navigator.hardwareConcurrency": 4 });
        assert_eq!(Value::Object(super::config(None, 4, &[])), silent);
    }

    #[test]
    fn pieces_join_into_the_text_again() {
        let text = format!("{}😀{}", "я".repeat(PIECE - 1), "x".repeat(3000));
        let pieces = pieces("CAMOU_CONFIG", &text);
        assert_eq!(pieces.len(), 3);
        assert_eq!(pieces[0].0, "CAMOU_CONFIG_1");
        assert_eq!(pieces[2].0, "CAMOU_CONFIG_3");
        let mut joined = String::new();
        for (_, piece) in &pieces {
            let piece = piece.to_str().unwrap();
            assert!(piece.encode_utf16().count() <= PIECE);
            joined.push_str(piece);
        }
        assert_eq!(joined, text);
    }

    #[test]
    fn letters_outside_ascii_are_written_by_their_numbers() {
        let json = json!({ "a": "é😀" }).to_string();
        let text = ascii(&json);
        assert!(text.is_ascii());
        assert_eq!(
            serde_json::from_str::<Value>(&text).unwrap(),
            json!({ "a": "é😀" })
        );
    }

    #[test]
    fn a_profile_is_prepared_on_the_disk() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("профиль 1");
        let identity = identity(machine());
        let options = LaunchOptions {
            window: None,
            startup: Startup::Pages(vec![StartPage::new("https://a.example").unwrap()]),
        };
        let launch = Launch {
            folder: &folder,
            ..launch(&identity, &options)
        };
        std::fs::create_dir_all(folder.join("browser")).unwrap();
        let saved = folder.join("browser").join("prefs.js");
        std::fs::write(
            &saved,
            "user_pref(\"permissions.default.geo\", 1);\nuser_pref(\"x\", 1);\n",
        )
        .unwrap();

        let spec = launch.prepare().unwrap();
        assert_eq!(
            std::fs::read_to_string(&saved).unwrap(),
            "user_pref(\"x\", 1);\n"
        );
        let user = std::fs::read_to_string(folder.join("browser").join("user.js")).unwrap();
        assert!(
            user.contains("user_pref(\"browser.startup.page\", 1);\n"),
            "{user}"
        );
        assert!(user.contains("профиль 1\\\\downloads\");\n"), "{user}");
        assert!(folder.join("downloads").is_dir());
        assert_eq!(spec.args.last().unwrap(), "https://a.example/");
        let config = spec.env.iter().find(|(name, _)| name == "CAMOU_CONFIG_1");
        assert!(config.is_some());
        assert!(!spec.env.iter().any(|(name, _)| name == "HTTP_PROXY"));
    }
}
