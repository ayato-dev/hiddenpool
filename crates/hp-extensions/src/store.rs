//! The two stores (05 §5): what a person may paste, the addresses to ask and the answers.

use std::path::{Path, PathBuf};

use hp_domain::extension::PackageProblem;
use serde_json::Value;
use url::Url;

use crate::crx::ChromeId;

/// Where the two stores are.
#[derive(Debug, Clone)]
pub struct Stores {
    pub chrome: String,
    pub mozilla: String,
}

impl Default for Stores {
    fn default() -> Self {
        Self {
            chrome: "https://clients2.google.com/service/update2/crx".to_owned(),
            mozilla: "https://addons.mozilla.org/api/v5/addons/addon/".to_owned(),
        }
    }
}

/// What a person has asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wanted {
    Chrome(ChromeId),
    /// By the word in its address, its number or its identifier in Firefox.
    Mozilla(String),
    /// A file or a folder of this computer.
    Path(PathBuf),
}

impl Wanted {
    /// An address of a page, an identifier, or a path.
    #[must_use]
    pub fn read(text: &str) -> Option<Self> {
        let text = text.trim().trim_matches('"');
        if let Some(id) = ChromeId::parse(text) {
            return Some(Self::Chrome(id));
        }
        let path = Path::new(text);
        if path.is_absolute() && path.exists() {
            return Some(Self::Path(path.to_path_buf()));
        }
        let page = text
            .strip_prefix("https://")
            .or(text.strip_prefix("http://"));
        let page = Url::parse(&format!("https://{}", page?)).ok()?;
        let mut parts = page.path_segments()?.filter(|part| !part.is_empty());
        match page.host_str()? {
            "chromewebstore.google.com" | "chrome.google.com" => {
                parts.find_map(ChromeId::parse).map(Self::Chrome)
            }
            "addons.mozilla.org" => {
                parts.find(|part| *part == "addon")?;
                Some(Self::Mozilla(parts.next()?.to_owned()))
            }
            _ => None,
        }
    }
}

impl Stores {
    /// Whether they may send a package from there.
    #[must_use]
    pub fn send_from(&self, address: &Url) -> bool {
        const HOSTS: [&str; 4] = [
            "google.com",
            "googleusercontent.com",
            "mozilla.org",
            "mozilla.net",
        ];
        let host = address.host_str().unwrap_or_default();
        let is_below = |known: &str| {
            host.strip_suffix(known)
                .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
        };
        let is_own = [&self.chrome, &self.mozilla]
            .into_iter()
            .any(|store| Url::parse(store).is_ok_and(|store| store.origin() == address.origin()));
        is_own || address.scheme() == "https" && HOSTS.into_iter().any(is_below)
    }

    /// Where the Chrome Web Store gives the package for this version of Chromium.
    #[must_use]
    pub fn chrome_package(&self, id: ChromeId, browser: &str) -> String {
        format!(
            "{}?response=redirect&acceptformat=crx3&prodversion={browser}\
         &x=id%3D{id}%26installsource%3Dondemand%26uc",
            self.chrome
        )
    }

    /// Where it tells of the newest versions. Twenty at once are no trouble for it.
    #[must_use]
    pub fn chrome_versions<'a>(
        &self,
        known: impl Iterator<Item = (&'a str, &'a str)>,
        browser: &str,
    ) -> String {
        let mut address = format!(
            "{}?response=updatecheck&acceptformat=crx3&prodversion={browser}",
            self.chrome
        );
        for (id, version) in known {
            address.extend(["&x=id%3D", id, "%26v%3D", version, "%26uc"]);
        }
        address
    }

    #[must_use]
    pub fn mozilla_page(&self, name: &str) -> String {
        let name: String = url::form_urlencoded::byte_serialize(name.as_bytes()).collect();
        format!("{}{name}/", self.mozilla)
    }
}

/// A version that is newer than ours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Newer {
    pub version: String,
    pub address: String,
    pub sha256: String,
}

/// What the Chrome Web Store says of one extension: a newer version, or that there is none.
pub fn read_chrome_versions(answer: &str, id: &str) -> Result<Option<Newer>, PackageProblem> {
    if !answer.contains("<gupdate") {
        // Something on the way has answered in the place of the store.
        return Err(PackageProblem::Network);
    }
    let mut apps = answer.split("<app ").skip(1);
    let app = apps.find(|app| attribute(app, "appid").as_deref() == Some(id));
    let app = app.ok_or(PackageProblem::NotFound)?;
    let check = app
        .split("<updatecheck ")
        .nth(1)
        .ok_or(PackageProblem::NotFound)?;
    let part = |name: &str| attribute(check, name).ok_or(PackageProblem::NotFound);
    match part("status")?.as_str() {
        "ok" => Ok(Some(Newer {
            version: part("version")?,
            address: part("codebase")?,
            sha256: part("hash_sha256")?,
        })),
        "noupdate" => Ok(None),
        _ => Err(PackageProblem::NotFound),
    }
}

/// Of the tag the text begins inside of.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let tag = tag.split('>').next()?;
    let start = tag.find(&format!("{name}=\""))? + name.len() + 2;
    let value = tag[start..].split('"').next()?;
    Some(value.replace("&amp;", "&"))
}

/// An extension of addons.mozilla.org in its newest version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Addon {
    pub slug: String,
    pub gecko_id: String,
    pub newest: Newer,
}

pub fn read_mozilla(answer: &str) -> Result<Addon, PackageProblem> {
    let addon: Value = serde_json::from_str(answer).map_err(|_| PackageProblem::Network)?;
    if addon["type"] != "extension" {
        return Err(PackageProblem::NotAnExtension);
    }
    let text = |pointer: &str| {
        let value = addon.pointer(pointer).and_then(Value::as_str);
        value.map(str::to_owned).ok_or(PackageProblem::NotFound)
    };
    let hash = text("/current_version/file/hash")?;
    Ok(Addon {
        slug: text("/slug")?,
        gecko_id: text("/guid")?,
        newest: Newer {
            version: text("/current_version/version")?,
            address: text("/current_version/file/url")?,
            sha256: hash
                .strip_prefix("sha256:")
                .ok_or(PackageProblem::NotFound)?
                .to_owned(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "ddkjiahejlhfcafbddmgiahcphecmpfh";

    #[test]
    fn a_person_may_paste_whatever_they_have() {
        let chrome = Some(Wanted::Chrome(ChromeId::parse(ID).unwrap()));
        for text in [
            ID.to_owned(),
            format!("https://chromewebstore.google.com/detail/ublock-origin-lite/{ID}"),
            format!(" http://chromewebstore.google.com/detail/{ID}?hl=ru "),
            format!("https://chrome.google.com/webstore/detail/x/{ID}/related"),
        ] {
            assert_eq!(Wanted::read(&text), chrome, "{text}");
        }
        let mozilla = Some(Wanted::Mozilla("ublock-origin".into()));
        for text in [
            "https://addons.mozilla.org/ru/firefox/addon/ublock-origin/",
            "https://addons.mozilla.org/firefox/addon/ublock-origin/?utm_source=x",
        ] {
            assert_eq!(Wanted::read(text), mozilla, "{text}");
        }
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().display().to_string();
        let quoted = format!("\"{path}\"");
        assert_eq!(
            Wanted::read(&quoted),
            Some(Wanted::Path(folder.path().into()))
        );
        for text in [
            "",
            "hello",
            "https://example.com/a.crx",
            "C:\\nowhere\\at\\all.crx",
        ] {
            assert_eq!(Wanted::read(text), None, "{text}");
        }
    }

    #[test]
    fn a_package_comes_only_from_a_store() {
        let stores = Stores::default();
        let is_good = |address: &str| stores.send_from(&address.parse().unwrap());
        assert!(is_good(
            "https://clients2.googleusercontent.com/crx/blobs/a.crx"
        ));
        assert!(is_good(
            "https://addons.mozilla.org/firefox/downloads/file/1/a.xpi"
        ));
        for bad in [
            "http://clients2.google.com/a",
            "https://evilgoogle.com/a",
            "https://google.com.evil.net/a",
            "https://127.0.0.1/a",
        ] {
            assert!(!is_good(bad), "{bad}");
        }
    }

    #[test]
    fn answers_of_the_stores_are_read() {
        let other = "b".repeat(32);
        let answer = format!(
            r#"<?xml version="1.0"?><gupdate protocol="2.0"><daystart elapsed_seconds="1"/>
            <app appid="{ID}" status="ok"><updatecheck codebase="https://x.google.com/a?b=1&amp;c=2"
            hash_sha256="ab" size="5" status="ok" version="2.0"/></app>
            <app appid="{other}" status="ok"><updatecheck status="noupdate"/></app></gupdate>"#
        );
        let newer = read_chrome_versions(&answer, ID).unwrap().unwrap();
        assert_eq!(
            (newer.version.as_str(), newer.sha256.as_str()),
            ("2.0", "ab")
        );
        assert_eq!(newer.address, "https://x.google.com/a?b=1&c=2");
        assert_eq!(read_chrome_versions(&answer, &other), Ok(None));
        let unknown = read_chrome_versions(&answer, "c");
        assert_eq!(unknown, Err(PackageProblem::NotFound));

        let addon = serde_json::json!({ "type": "extension", "slug": "a", "guid": "a@b.c",
            "current_version": { "version": "1.2", "file": { "url": "https://addons.mozilla.org/x",
            "hash": "sha256:cd" } } });
        let read = read_mozilla(&addon.to_string()).unwrap();
        assert_eq!(
            (read.gecko_id.as_str(), read.newest.sha256.as_str()),
            ("a@b.c", "cd")
        );
        let theme = read_mozilla(r#"{ "type": "statictheme" }"#);
        assert_eq!(theme, Err(PackageProblem::NotAnExtension));
        // Neither store has answered this.
        assert_eq!(read_mozilla("oh"), Err(PackageProblem::Network));
        assert_eq!(read_chrome_versions("oh", ID), Err(PackageProblem::Network));
    }
}
