//! What a package says of itself in `manifest.json` (05 §6).

use std::collections::BTreeMap;

use hp_domain::extension::{ALL_SITES, Description, Family, PackageProblem, Rights, Words};
use serde_json::{Map, Value, json};

use crate::archive::Entry;

pub const NAME: &str = "manifest.json";
const LONGEST: usize = 1 << 20;
/// Languages of the program.
const LANGUAGES: [&str; 2] = ["ru", "en"];
/// A larger picture only costs time to draw.
const ENOUGH: u64 = 48;

/// The manifest and the files around it.
pub struct Manifest<'a> {
    json: Map<String, Value>,
    files: &'a [Entry],
}

impl<'a> Manifest<'a> {
    pub fn read(files: &'a [Entry]) -> Result<Self, PackageProblem> {
        let found = files.iter().find(|file| file.path == NAME);
        let content = &found.ok_or(PackageProblem::NotAnExtension)?.content;
        let json = parse(content).ok_or(PackageProblem::Broken)?;
        let is_extension = json.get("theme").is_none() && json.get("langpack_id").is_none();
        let is_extension = is_extension && json.get("dictionaries").is_none();
        if !is_extension {
            return Err(PackageProblem::NotAnExtension);
        }
        Ok(Self { json, files })
    }

    /// `family`: the store the package comes from knows it. Otherwise the package tells by
    /// itself; one that suits both is for Chromium, for Firefox has a store without limits.
    pub fn family(&self, known: Option<Family>) -> Result<Family, PackageProblem> {
        let has = |name: &str| self.json.contains_key(name);
        let background = &self.json.get("background").unwrap_or(&Value::Null);
        let has_scripts =
            background.get("scripts").is_some() && background.get("service_worker").is_none();
        // Only Chromium knows these names.
        let names_chromium = has("minimum_chrome_version") || has("key") || has("update_url");
        let is_for_firefox = has_scripts && !self.is_second()
            || self.is_second() && (self.gecko().is_some() || !names_chromium);
        let family = known.unwrap_or(if is_for_firefox {
            Family::Firefox
        } else {
            Family::Chromium
        });
        let is_too_old = !self.is_second() && self.json.get("manifest_version") != Some(&json!(3));
        if family == Family::Chromium && is_too_old {
            return Err(PackageProblem::OldManifest);
        }
        Ok(family)
    }

    /// Chromium runs it only as [`crate::second`] makes it.
    pub fn is_second(&self) -> bool {
        self.json.get("manifest_version") == Some(&json!(2))
    }

    pub const fn json(&self) -> &Map<String, Value> {
        &self.json
    }

    pub fn describe(
        &self,
        family: Family,
        browser_id: String,
    ) -> Result<Description, PackageProblem> {
        let version = self.text("version").ok_or(PackageProblem::Broken)?;
        self.check_files()?;
        let rights = self.rights()?;
        let gecko = self.gecko();
        let bound = |name: &str| Some(gecko?.get(name)?.as_str()?.to_owned());
        let (oldest_browser, newest_browser) = match family {
            Family::Chromium => (self.text("minimum_chrome_version").map(Into::into), None),
            Family::Firefox => (bound("strict_min_version"), bound("strict_max_version")),
        };
        Ok(Description {
            family,
            browser_id,
            name: self.words("name").ok_or(PackageProblem::Broken)?,
            about: self.words("description").unwrap_or_default(),
            version: version.to_owned(),
            rights,
            oldest_browser,
            newest_browser,
        })
    }

    fn text(&self, name: &str) -> Option<&str> {
        self.json.get(name)?.as_str()
    }

    fn gecko(&self) -> Option<&Value> {
        ["browser_specific_settings", "applications"]
            .iter()
            .find_map(|name| self.json.get(*name)?.get("gecko"))
    }

    pub fn gecko_id(&self) -> Option<&str> {
        self.gecko()?.get("id")?.as_str()
    }

    /// The key the package has brought with it, as Chromium reads it.
    pub fn key(&self) -> Option<Vec<u8>> {
        decoded(self.text("key")?)
    }

    /// The manifest with the key, so that the identifier is the same everywhere.
    pub fn with_key(mut self, key: &[u8]) -> Vec<u8> {
        self.json.insert("key".into(), json!(encoded(key)));
        Value::Object(self.json).to_string().into_bytes()
    }

    pub fn with_gecko_id(mut self, id: &str) -> Vec<u8> {
        // Whatever else stands there may be of any shape.
        let gecko = self.gecko().and_then(Value::as_object);
        let mut gecko = gecko.cloned().unwrap_or_default();
        gecko.insert("id".into(), json!(id));
        let settings = json!({ "gecko": gecko });
        self.json
            .insert("browser_specific_settings".into(), settings);
        Value::Object(self.json).to_string().into_bytes()
    }

    fn rights(&self) -> Result<Rights, PackageProblem> {
        let list = |name: &str| {
            let list = self.json.get(name).and_then(Value::as_array);
            list.into_iter().flatten().filter_map(Value::as_str)
        };
        // Such an extension could lead the browser past the proxy of its profile.
        if list("permissions")
            .chain(list("optional_permissions"))
            .any(|right| right == "proxy")
        {
            return Err(PackageProblem::ChangesProxy);
        }
        let is_site = |right: &&str| right.contains("://") || *right == ALL_SITES;
        let scripts = self.json.get("content_scripts").and_then(Value::as_array);
        let of_scripts = scripts.into_iter().flatten().flat_map(|script| {
            let matches = script.get("matches").and_then(Value::as_array);
            matches.into_iter().flatten().filter_map(Value::as_str)
        });
        let sites = list("permissions")
            .filter(is_site)
            .chain(list("host_permissions"));
        let mut sites: Vec<String> = sites.chain(of_scripts).map(str::to_owned).collect();
        sites.sort_unstable();
        sites.dedup();
        let has = |site: &str| sites.iter().any(|known| known == site);
        if has(ALL_SITES) || has("*://*/*") || has("http://*/*") && has("https://*/*") {
            sites = vec![ALL_SITES.to_owned()];
        }
        let mut permissions: Vec<String> = list("permissions")
            .filter(|right| !is_site(right))
            .map(str::to_owned)
            .collect();
        permissions.sort_unstable();
        permissions.dedup();
        Ok(Rights { permissions, sites })
    }

    fn file(&self, path: &str) -> Option<&'a Entry> {
        let path = path_in(path);
        self.files.iter().find(|file| file.path == path)
    }

    /// A browser would stop the start of the profile with a question about a missing file.
    fn check_files(&self) -> Result<(), PackageProblem> {
        let json = Value::Object(self.json.clone());
        let mut named = Vec::new();
        for pointer in ["/background/service_worker", "/background/page"] {
            named.extend(json.pointer(pointer));
        }
        let scripts = json.pointer("/background/scripts");
        named.extend(scripts.and_then(Value::as_array).into_iter().flatten());
        let scripts = json.pointer("/content_scripts").and_then(Value::as_array);
        for script in scripts.into_iter().flatten() {
            for kind in ["js", "css"] {
                named.extend(script[kind].as_array().into_iter().flatten());
            }
        }
        let mut named = named.into_iter().filter_map(Value::as_str);
        let is_there = named.all(|path| self.file(path).is_some());
        let first = self.text("default_locale");
        let has_words = first.is_none_or(|language| self.messages(language).is_some());
        (is_there && has_words)
            .then_some(())
            .ok_or(PackageProblem::Broken)
    }

    fn messages(&self, language: &str) -> Option<Map<String, Value>> {
        let path = format!("_locales/{language}/messages.json").to_lowercase();
        let found = self
            .files
            .iter()
            .find(|file| file.path.to_lowercase() == path);
        parse(&found?.content)
    }

    /// `__MSG_name__` is looked up in the languages of the package.
    fn words(&self, field: &str) -> Option<Words> {
        let text = self.text(field)?.trim();
        let name = text
            .strip_prefix("__MSG_")
            .and_then(|text| text.strip_suffix("__"));
        let Some(name) = name else {
            return Some(Words {
                first: text.to_owned(),
                others: BTreeMap::new(),
            });
        };
        let find = |language: &str| {
            let messages = self.messages(language)?;
            let found = messages
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name));
            Some(found?.1.get("message")?.as_str()?.trim().to_owned())
        };
        let others = LANGUAGES.into_iter();
        let others = others.filter_map(|language| Some((language.to_owned(), find(language)?)));
        Some(Words {
            first: find(self.text("default_locale")?)?,
            others: others.collect(),
        })
    }

    /// The pictures of the extension, the best first: the smallest that is large enough, the larger
    /// ones, and the others from the largest on.
    pub fn icons(&self) -> Vec<&'a Entry> {
        let action = |name: &str| self.json.get(name)?.get("default_icon");
        let lists = [
            self.json.get("icons"),
            action("action"),
            action("browser_action"),
        ];
        let paths = lists.into_iter().flatten().flat_map(|icons| match icons {
            Value::String(path) => vec![path.as_str()],
            Value::Object(icons) => {
                let mut icons: Vec<(u64, &str)> = icons
                    .iter()
                    .filter_map(|(size, path)| Some((size.parse().ok()?, path.as_str()?)))
                    .collect();
                icons.sort_unstable_by_key(|(size, _)| (*size < ENOUGH, size.abs_diff(ENOUGH)));
                icons.into_iter().map(|(_, path)| path).collect()
            }
            _ => Vec::new(),
        });
        paths.filter_map(|path| self.file(path)).collect()
    }
}

/// A key as it stands in a manifest.
pub fn encoded(key: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(key)
}

/// The same back into bytes. Some authors break it into lines.
pub fn decoded(key: &str) -> Option<Vec<u8>> {
    use base64::Engine as _;
    let key: String = key.split_whitespace().collect();
    base64::engine::general_purpose::STANDARD.decode(key).ok()
}

/// The name of a file in the package, as a manifest may write it.
pub fn path_in(path: &str) -> &str {
    let path = path.trim_start_matches("./").trim_start_matches('/');
    path.split(['?', '#']).next().unwrap_or(path)
}

/// Browsers let authors write comments. For Firefox a line may end with `\r` as well.
pub fn parse(content: &[u8]) -> Option<Map<String, Value>> {
    if content.len() > LONGEST {
        return None;
    }
    let text = std::str::from_utf8(content).ok()?;
    let text = without_comments(text.trim_start_matches('\u{feff}'));
    serde_json::from_str(&text).ok()
}

fn without_comments(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut rest = text;
    let mut is_string = false;
    while let Some(character) = rest.chars().next() {
        let mut length = character.len_utf8();
        if is_string {
            if character == '\\' {
                length += rest[1..].chars().next().map_or(0, char::len_utf8);
            }
            is_string = character != '"';
        } else if rest.starts_with("//") {
            rest = rest.find(['\n', '\r']).map_or("", |end| &rest[end..]);
            continue;
        } else if rest.starts_with("/*") {
            rest = rest.find("*/").map_or("", |end| &rest[end + 2..]);
            continue;
        } else {
            is_string = character == '"';
        }
        clean.push_str(&rest[..length]);
        rest = &rest[length..];
    }
    clean
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::unzip;
    use crate::sample;

    fn files(manifest: &str, others: &[(&str, &str)]) -> Vec<Entry> {
        let all = [&[(NAME, manifest)], others].concat();
        unzip(&sample::zip(&all)).unwrap()
    }

    #[test]
    fn a_comment_ends_with_its_line() {
        let told = parse(b"{ \"a\": 1 // one\r , \"b\": \"//\" // two\n }").unwrap();
        assert_eq!(Value::Object(told), json!({ "a": 1, "b": "//" }));
    }

    #[test]
    fn a_package_tells_everything_about_itself() {
        let manifest = r#"{
            // The version of Chromium counts.
            "manifest_version": 3, "name": "__MSG_appName__", "version": "1.2.3",
            "default_locale": "de", "minimum_chrome_version": "120", /* yes */
            "permissions": ["tabs", "storage"], "optional_permissions": ["cookies"],
            "host_permissions": ["http://*/*", "https://*/*"],
            "content_scripts": [{ "matches": ["*://a.example/*"], "js": ["js/a.js"] }],
            "background": { "service_worker": "/js/b.js" },
            "icons": { "16": "i/16.png", "64": "i/64.png", "128": "i/128.png" }
        }"#;
        let files = files(
            manifest,
            &[
                ("js/a.js", ""),
                ("js/b.js", ""),
                ("i/16.png", "16"),
                ("i/64.png", "64"),
                ("i/128.png", "128"),
                (
                    "_locales/de/messages.json",
                    r#"{ "appname": { "message": "Laden" } }"#,
                ),
                (
                    "_locales/ru/messages.json",
                    r#"{ "appName": { "message": "Лавка // 1" } }"#,
                ),
            ],
        );
        let manifest = Manifest::read(&files).unwrap();
        assert_eq!(manifest.family(None), Ok(Family::Chromium));
        let told = manifest.describe(Family::Chromium, "id".into()).unwrap();
        assert_eq!(told.name.in_language("ru"), "Лавка // 1");
        assert_eq!(told.name.in_language("en"), "Laden");
        assert_eq!(told.rights.permissions, ["storage", "tabs"]);
        assert_eq!(told.rights.sites, [ALL_SITES]);
        assert_eq!(told.oldest_browser.as_deref(), Some("120"));
        let icons: Vec<_> = manifest.icons().iter().map(|icon| &icon.content).collect();
        assert_eq!(icons, [b"64".as_slice(), b"128", b"16"]);
        let with_key = manifest.with_key(b"key");
        let with_key: Value = serde_json::from_slice(&with_key).unwrap();
        assert_eq!(with_key["key"], "a2V5");
    }

    #[test]
    fn a_package_that_would_not_start_or_does_harm_is_refused() {
        let read = |manifest: &str, family| {
            let files = files(manifest, &[]);
            let manifest = Manifest::read(&files)?;
            let family = manifest.family(family)?;
            manifest.describe(family, "id".into()).map(|_| ())
        };
        let chrome = Some(Family::Chromium);
        for (manifest, problem) in [
            ("[]", PackageProblem::Broken),
            (r#"{ "name": "a" "#, PackageProblem::Broken),
            (
                r#"{ "name": "a", "manifest_version": 3 }"#,
                PackageProblem::Broken,
            ),
            (
                r#"{ "name": "a", "version": "1", "theme": {} }"#,
                PackageProblem::NotAnExtension,
            ),
            (
                r#"{ "name": "a", "version": "1", "manifest_version": 1 }"#,
                PackageProblem::OldManifest,
            ),
            (
                r#"{ "name": "a", "version": "1", "manifest_version": 3,
                    "optional_permissions": ["proxy"] }"#,
                PackageProblem::ChangesProxy,
            ),
            (
                r#"{ "name": "a", "version": "1", "manifest_version": 2,
                    "background": { "page": "x.html" } }"#,
                PackageProblem::Broken,
            ),
            (
                r#"{ "name": "__MSG_a__", "version": "1", "manifest_version": 3 }"#,
                PackageProblem::Broken,
            ),
        ] {
            assert_eq!(read(manifest, chrome), Err(problem), "{manifest}");
        }
        assert!(Manifest::read(&[]).is_err());
    }

    #[test]
    fn a_package_knows_its_browser() {
        let family = |manifest: &str| {
            let files = files(manifest, &[]);
            Manifest::read(&files).unwrap().family(None).unwrap()
        };
        assert_eq!(family(r#"{ "manifest_version": 2 }"#), Family::Firefox);
        let second = r#"{ "manifest_version": 2, "minimum_chrome_version": "93.0" }"#;
        assert_eq!(family(second), Family::Chromium);
        let scripts = r#"{ "manifest_version": 3, "background": { "scripts": ["a.js"] } }"#;
        assert_eq!(family(scripts), Family::Firefox);
        assert_eq!(family(r#"{ "manifest_version": 3 }"#), Family::Chromium);
    }
}
