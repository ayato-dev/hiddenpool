//! Extensions of the second manifest in a Chromium that takes only the third.
//!
//! There such an extension is an app: that one may still have the second manifest and everything
//! the extension lives on, the blocking of requests included. An app may have no button on the bar
//! and no keys, though. Those belong to a small extension of the third manifest beside it, and the
//! two talk with each other. When the browser takes such extensions again, this module can go.

use serde_json::{Map, Value, json};
use sha2::{Digest as _, Sha256};
use uuid::Uuid;

use crate::archive::Entry;
use crate::crx::ChromeId;
use crate::manifest::{self, Manifest, encoded, path_in};

const ACTION: &str = include_str!("action.js");
const FRAME: &str = include_str!("frame.js");
const POPUP: &str = include_str!("popup.js");
const POPUP_PAGE: &str = include_str!("popup.html");
const WORKER: &str = include_str!("worker.js");

/// What a profile gets besides the files of the extension.
#[derive(Debug)]
pub struct Pair {
    /// Files that are new or stand in the place of others.
    pub changed: Vec<Entry>,
    /// All files of the small extension. `None`: there is neither a button nor keys.
    pub button: Option<Vec<Entry>>,
}

/// `files`: of the extension, which has got a key already. It keeps its identifier, and its button
/// always has the same one too.
pub fn as_app(manifest: &Manifest<'_>, files: &[Entry]) -> Pair {
    let mut json = manifest.json().clone();
    let key = &manifest.key().unwrap_or_default()[..];
    let mut changed = Vec::new();
    let options = ["/options_ui/page", "/options_page"];
    let whole = Value::Object(json.clone());
    let options = options.iter().find_map(|at| whole.pointer(at)?.as_str());
    let start = options.unwrap_or(manifest::NAME);
    json.insert("app".into(), json!({ "launch": { "local_path": start } }));

    let action = ["browser_action", "page_action"]
        .into_iter()
        .find_map(|name| Some((name, json.get(name)?.as_object()?.clone())));
    let button = (action.is_some() || json.contains_key("commands")).then(|| {
        let (kind, action) = action.unwrap_or_default();
        let popup = action.get("default_popup").and_then(Value::as_str);
        let button_key = Sha256::new_with_prefix(key)
            .chain_update("button")
            .finalize();
        // Any site may ask for the pages the button shows, so nobody may guess their names: they
        // would give the extension away.
        let prefix = format!("hp-{}-", Uuid::new_v4().simple());
        let pair = json!({
            "main": ChromeId::of_key(key).to_string(),
            "button": ChromeId::of_key(&button_key).to_string(),
            "prefix": prefix,
            "popup": popup,
            "isForPages": kind == "page_action",
        });
        let button = button_of(&json, &action, files, &button_key, &pair);
        changed = with_button(&mut json, files, &prefix, &pair);
        button
    });
    changed.push(file(manifest::NAME, Value::Object(json).to_string()));
    Pair { changed, button }
}

/// The script with what it has to know.
fn script(script: &str, pair: &Value) -> Vec<u8> {
    format!("({})({pair});\n", script.trim_end()).into_bytes()
}

fn file(path: &str, content: impl Into<Vec<u8>>) -> Entry {
    Entry {
        path: path.to_owned(),
        content: content.into(),
    }
}

/// The extension calls its button as it always has, and the button may show its pages.
fn with_button(
    json: &mut Map<String, Value>,
    files: &[Entry],
    prefix: &str,
    pair: &Value,
) -> Vec<Entry> {
    const NAME: &str = "hp-action.js";
    const NAME_IN_FRAME: &str = "hp-frame.js";
    if let Some(scripts) = json
        .get_mut("background")
        .and_then(|background| background.get_mut("scripts")?.as_array_mut())
    {
        scripts.insert(0, json!(NAME));
    }
    let whole = Value::Object(json.clone());
    let pages = [
        "/background/page",
        "/browser_action/default_popup",
        "/page_action/default_popup",
        "/options_ui/page",
        "/options_page",
    ];
    let mut pages: Vec<&str> = pages
        .iter()
        .filter_map(|at| Some(path_in(whole.pointer(at)?.as_str()?)))
        .collect();
    pages.sort_unstable();
    pages.dedup();
    let pages = files.iter().filter(|file| pages.contains(&&*file.path));
    let mut changed: Vec<Entry> = pages
        .map(|page| file(&page.path, with_scripts_first(&page.content, &[NAME])))
        .collect();
    let scripts = [NAME, NAME_IN_FRAME];
    // The extension may choose another page for its button at any time.
    let shown: Vec<Entry> = files
        .iter()
        .filter(|file| is_page(&file.path))
        .map(|page| {
            let (folder, name) = page.path.rsplit_once('/').unwrap_or(("", &page.path));
            let slash = if folder.is_empty() { "" } else { "/" };
            let path = format!("{folder}{slash}{prefix}{name}");
            file(&path, with_scripts_first(&page.content, &scripts))
        })
        .collect();

    let open = json
        .entry("web_accessible_resources")
        .or_insert_with(|| json!([]));
    if let Some(open) = open.as_array_mut() {
        open.extend(shown.iter().map(|page| json!(page.path)));
    }
    changed.extend(shown);
    changed.extend([
        file(NAME, script(ACTION, pair)),
        file(NAME_IN_FRAME, script(FRAME, pair)),
    ]);
    // Without this list any extension may talk to it.
    let friends = json
        .get_mut("externally_connectable")
        .and_then(Value::as_object_mut);
    if let Some(friends) = friends {
        let ids = friends.entry("ids").or_insert_with(|| json!([]));
        if let Some(ids) = ids.as_array_mut() {
            ids.push(pair["button"].clone());
        }
    }
    changed
}

fn is_page(path: &str) -> bool {
    let ending = path.rsplit_once('.').map(|(_, ending)| ending);
    ending.is_some_and(|ending| {
        ["html", "htm"]
            .iter()
            .any(|page| ending.eq_ignore_ascii_case(page))
    })
}

/// Before all the scripts of the page.
fn with_scripts_first(page: &[u8], names: &[&str]) -> Vec<u8> {
    const TAG: &[u8] = b"<script";
    let first = page
        .windows(TAG.len())
        .position(|part| part.eq_ignore_ascii_case(TAG));
    let (before, after) = page.split_at(first.unwrap_or(page.len()));
    let ours = names
        .iter()
        .map(|name| format!("<script src=\"/{name}\"></script>\n"));
    [before, ours.collect::<String>().as_bytes(), after].concat()
}

/// The small extension: the name, the pictures and the words are those of the large one.
fn button_of(
    json: &Map<String, Value>,
    action: &Map<String, Value>,
    files: &[Entry],
    key: &[u8],
    pair: &Value,
) -> Vec<Entry> {
    let icons = json.get("icons").cloned().unwrap_or_else(|| json!({}));
    let own_icon = action.get("default_icon").unwrap_or(&icons).clone();
    let title = action.get("default_title").or(json.get("name"));
    let mut manifest = json!({
        "manifest_version": 3,
        "name": json.get("name"),
        "version": json.get("version"),
        "key": encoded(key),
        "icons": icons,
        "action": { "default_icon": own_icon, "default_title": title },
        "background": { "service_worker": "hp-worker.js" },
        "externally_connectable": { "ids": [pair["main"]] },
    });
    if pair["popup"].is_string() {
        manifest["action"]["default_popup"] = json!("popup.html");
    }
    if let Some(language) = json.get("default_locale") {
        manifest["default_locale"] = language.clone();
    }
    if let Some(keys) = json.get("commands").and_then(Value::as_object) {
        let renamed = |name: &str| match name {
            "_execute_browser_action" | "_execute_page_action" => "_execute_action".to_owned(),
            _ => name.to_owned(),
        };
        let keys = keys.iter().map(|(name, key)| (renamed(name), key.clone()));
        manifest["commands"] = Value::Object(keys.collect());
    }
    let pictures: Vec<&str> = [&manifest["icons"], &manifest["action"]["default_icon"]]
        .into_iter()
        .flat_map(|icons| match icons {
            Value::Object(sizes) => sizes.values().filter_map(Value::as_str).collect(),
            Value::String(one) => vec![one.as_str()],
            _ => Vec::new(),
        })
        .map(path_in)
        .collect();
    let needed = |file: &&Entry| {
        file.path.starts_with("_locales/") || pictures.contains(&file.path.as_str())
    };
    let mut button: Vec<Entry> = files.iter().filter(needed).cloned().collect();
    button.extend([
        file(manifest::NAME, manifest.to_string()),
        file("hp-worker.js", script(WORKER, pair)),
        file("hp-popup.js", script(POPUP, pair)),
        file("popup.html", POPUP_PAGE),
    ]);
    button
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(manifest: &Value, files: &[(&str, &str)]) -> (Value, Pair) {
        let mut all = vec![file(manifest::NAME, manifest.to_string())];
        all.extend(files.iter().map(|(path, content)| file(path, *content)));
        let pair = as_app(&Manifest::read(&all).unwrap(), &all);
        (json_of(&pair.changed), pair)
    }

    fn json_of(files: &[Entry]) -> Value {
        let manifest = files.iter().find(|file| file.path == manifest::NAME);
        serde_json::from_slice(&manifest.unwrap().content).unwrap()
    }

    fn text<'a>(files: &'a [Entry], path: &str) -> &'a str {
        let found = files.iter().find(|file| file.path == path);
        std::str::from_utf8(&found.unwrap().content).unwrap()
    }

    #[test]
    fn the_button_belongs_to_a_small_extension_with_the_same_name_and_pictures() {
        let manifest = json!({
            "manifest_version": 2, "name": "__MSG_name__", "version": "1.2", "key": "a2V5",
            "default_locale": "en", "icons": { "48": "i/48.png" },
            "background": { "page": "/back.html" },
            "browser_action": { "default_icon": "./i/16.png", "default_popup": "pop.html?a=1" },
            "options_ui": { "page": "options.html" },
            "commands": { "_execute_browser_action": {}, "pick": { "description": "Pick" } },
            "externally_connectable": { "matches": ["https://a.example/*"] },
        });
        let files = [
            ("back.html", "<!doctype html><SCRIPT src=a.js></SCRIPT>"),
            ("pop.html", "<p>no scripts</p>"),
            ("options.html", "<script></script>"),
            ("a.js", "1"),
            ("i/16.png", "16"),
            ("i/48.png", "48"),
            ("i/other.png", "other"),
            ("_locales/en/messages.json", "{}"),
        ];
        let (json, pair) = made(&manifest, &files);
        assert_eq!(json["app"]["launch"]["local_path"], "options.html");
        // The extension still asks its own manifest for the button.
        assert_eq!(json["browser_action"], manifest["browser_action"]);
        let tag = "<script src=\"/hp-action.js\"></script>\n";
        let back = format!("<!doctype html>{tag}<SCRIPT src=a.js></SCRIPT>");
        assert_eq!(text(&pair.changed, "back.html"), back);
        assert_eq!(
            text(&pair.changed, "pop.html"),
            format!("<p>no scripts</p>{tag}")
        );
        assert!(!pair.changed.iter().any(|file| file.path == "a.js"));

        let button = pair.button.unwrap();
        let small = json_of(&button);
        assert_eq!(small["name"], "__MSG_name__");
        assert_eq!(small["action"]["default_title"], "__MSG_name__");
        assert_eq!(small["action"]["default_popup"], "popup.html");
        assert_eq!(small["commands"]["pick"]["description"], "Pick");
        assert!(small["commands"]["_execute_action"].is_object());
        let mut names: Vec<&str> = button.iter().map(|file| &*file.path).collect();
        names.sort_unstable();
        let wanted = [
            "_locales/en/messages.json",
            "hp-popup.js",
            "hp-worker.js",
            "i/16.png",
            "i/48.png",
            manifest::NAME,
            "popup.html",
        ];
        assert_eq!(names, wanted);
        // Each knows the other, and nobody else is heard.
        let id = |json: &Value| {
            let files = [file(manifest::NAME, json.to_string())];
            let key = Manifest::read(&files).unwrap().key().unwrap();
            ChromeId::of_key(&key).to_string()
        };
        assert_eq!(
            small["externally_connectable"],
            json!({ "ids": [id(&json)] })
        );
        assert_eq!(json["externally_connectable"]["ids"], json!([id(&small)]));
        assert!(text(&button, "hp-popup.js").contains("pop.html?a=1"));
    }

    #[test]
    fn nobody_can_guess_the_page_that_is_open_to_the_button() {
        let manifest = json!({ "manifest_version": 2, "name": "A", "version": "1", "key": "a2V5",
            "browser_action": {}, "background": { "scripts": ["a.js"] },
            "web_accessible_resources": ["a.png"] });
        let files = [("a.js", ""), ("in/pop.html", ""), ("more.html", "")];
        let [one, other] = [(); 2].map(|()| made(&manifest, &files).0);
        let open = |json: &Value| json["web_accessible_resources"].as_array().unwrap().clone();
        let (one_open, other_open) = (open(&one), open(&other));
        assert_eq!(one_open[0], "a.png");
        for ending in ["-pop.html", "-more.html"] {
            let path = |open: &[Value]| {
                let mut paths = open.iter().filter_map(Value::as_str);
                paths.find(|path| path.ends_with(ending)).map(str::to_owned)
            };
            let path = path(&one_open).filter(|own| path(&other_open).as_ref() != Some(own));
            assert!(path.unwrap().split_once("hp-").unwrap().1.len() > 32);
        }
        assert!(one_open.contains(&other_open[0]) && !one_open.contains(&json!("in/pop.html")));
        assert_eq!(
            one["background"]["scripts"],
            json!(["hp-action.js", "a.js"])
        );
        assert_eq!(one["app"]["launch"]["local_path"], manifest::NAME);
    }

    #[test]
    fn an_extension_without_a_button_stays_alone() {
        let manifest = json!({ "manifest_version": 2, "name": "A", "version": "1",
            "background": { "scripts": ["a.js"] } });
        let (json, pair) = made(&manifest, &[("a.js", "")]);
        assert!(pair.button.is_none() && pair.changed.len() == 1);
        assert_eq!(json["background"], manifest["background"]);
    }
}
