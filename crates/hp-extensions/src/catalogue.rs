//! Ready extensions (05 §5.7): a list inside the program with the hash of every package. Whatever
//! comes from the address of a package, only the one in the list gets any further.

use std::collections::BTreeMap;

use hp_domain::ExtensionId;
use hp_domain::catalogue::{Category, ReadyBuild, ReadyExtension};
use hp_domain::extension::{Family, Words};
use serde::Deserialize;

use crate::crx::ChromeId;
use crate::manifest;
use crate::store::Wanted;

/// It changes only together with the program.
pub const CATALOGUE: &str = include_str!("../../../index/extensions.json");

/// The language every text is there in.
const FIRST: &str = "en";

/// A text by its language.
type Texts = BTreeMap<String, String>;

fn words(texts: &Texts) -> Words {
    Words {
        first: texts.get(FIRST).cloned().unwrap_or_default(),
        others: texts.clone(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    category: Category,
    about: Texts,
    notice: Option<Texts>,
    license: String,
    home: String,
    chromium: Option<Source>,
    firefox: Option<Source>,
}

/// Where an extension for one family comes from.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Its author gives it out.
    Package(Package),
    /// Its identifier in the Chrome Web Store, or the word in its address at addons.mozilla.org.
    Store(String),
}

/// A file its author has released.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Package {
    pub version: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
    /// For a package of Chromium that brings none: the one the Chrome Web Store gives the same
    /// extension. Sites can see the identifier that comes of it, and it must be the one everybody
    /// else has.
    key: Option<String>,
    pub browser_id: String,
    /// What the Chrome Web Store calls the same extension, when that is something else.
    pub store_id: Option<String>,
}

impl Package {
    #[must_use]
    pub fn key(&self) -> Option<Vec<u8>> {
        manifest::decoded(self.key.as_ref()?)
    }
}

impl Entry {
    #[must_use]
    pub fn source(&self, family: Family) -> Option<&Source> {
        match family {
            Family::Chromium => self.chromium.as_ref(),
            Family::Firefox => self.firefox.as_ref(),
        }
    }

    pub fn sources(&self) -> impl Iterator<Item = (Family, &Source)> {
        let families = [Family::Chromium, Family::Firefox].into_iter();
        families.filter_map(|family| Some((family, self.source(family)?)))
    }

    /// As a person sees it. `known` tells what a build is in the library.
    pub fn shown(&self, known: impl Fn(Family, &Source) -> Option<ExtensionId>) -> ReadyExtension {
        let build = |(family, source): (Family, &Source)| ReadyBuild {
            family,
            version: match source {
                Source::Package(package) => Some(package.version.clone()),
                Source::Store(_) => None,
            },
            extension_id: known(family, source),
        };
        ReadyExtension {
            id: self.id.clone(),
            name: self.name.clone(),
            category: self.category,
            about: words(&self.about),
            notice: self.notice.as_ref().map(words),
            license: self.license.clone(),
            home: self.home.clone(),
            builds: self.sources().map(build).collect(),
        }
    }
}

impl Source {
    /// What to ask a store of this family for.
    #[must_use]
    pub fn in_store(name: &str, family: Family) -> Option<Wanted> {
        match family {
            Family::Chromium => ChromeId::parse(name).map(Wanted::Chrome),
            Family::Firefox => Some(Wanted::Mozilla(name.to_owned())),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Catalogue {
    #[serde(rename = "extensions")]
    entries: Vec<Entry>,
}

impl Catalogue {
    pub fn parse(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    #[must_use]
    pub fn find(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    /// The package of an entry for this family.
    #[must_use]
    pub fn package(&self, id: &str, family: Family) -> Option<&Package> {
        match self.find(id)?.source(family)? {
            Source::Package(package) => Some(package),
            Source::Store(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use url::Url;

    use super::*;
    use crate::package::is_gecko_id;

    /// Of the Open Source Initiative, by their names in SPDX.
    const LICENSES: [&str; 6] = [
        "AGPL-3.0-or-later",
        "GPL-3.0-only",
        "GPL-3.0-or-later",
        "LGPL-3.0-or-later",
        "MIT",
        "MPL-2.0",
    ];
    /// The names are short enough for a line of the window.
    const LONGEST_LINE: usize = 60;

    fn is_told(texts: &Texts) -> bool {
        let languages: Vec<&str> = texts.keys().map(String::as_str).collect();
        languages == ["en", "ru"]
            && texts
                .values()
                .all(|text| text.trim() == text && !text.is_empty())
    }

    /// Nobody can put another file in its place, and everybody can see where it comes from.
    fn check_package(package: &Package, family: Family) {
        let Package {
            version,
            url,
            size,
            sha256,
            browser_id,
            ..
        } = package;
        let address = Url::parse(url).unwrap();
        assert_eq!(
            (address.scheme(), address.host_str()),
            ("https", Some("github.com"))
        );
        assert!(
            url.contains("/releases/download/") && url.contains(version),
            "{url}"
        );
        assert!((1..128 << 20).contains(size), "{url}");
        let is_digit = |letter: u8| matches!(letter, b'0'..=b'9' | b'a'..=b'f');
        assert!(sha256.len() == 64 && sha256.bytes().all(is_digit), "{url}");
        match family {
            Family::Chromium => {
                assert!(ChromeId::parse(browser_id).is_some(), "{url}");
                if package.key.is_some() {
                    let key = package.key().unwrap();
                    assert_eq!(ChromeId::of_key(&key).to_string(), *browser_id, "{url}");
                }
                let store = package.store_id.as_deref();
                assert!(
                    store.is_none_or(|id| ChromeId::parse(id).is_some()),
                    "{url}"
                );
            }
            Family::Firefox => {
                assert!(is_gecko_id(browser_id), "{url}");
                assert_eq!((&package.key, &package.store_id), (&None, &None), "{url}");
            }
        }
    }

    #[test]
    fn the_list_keeps_its_rules() {
        let catalogue = Catalogue::parse(CATALOGUE).unwrap();
        let mut seen = HashSet::new();
        for entry in catalogue.entries() {
            let id = &entry.id;
            let is_plain = |letter: u8| letter.is_ascii_lowercase() || letter == b'-';
            assert!(id.bytes().all(is_plain) && seen.insert(id), "{id}");
            assert!(is_told(&entry.about), "{id}");
            assert!(entry.notice.as_ref().is_none_or(is_told), "{id}");
            for line in entry.about.values() {
                let is_line = line.chars().count() <= LONGEST_LINE && !line.ends_with('.');
                assert!(is_line, "{line}");
            }
            assert!(LICENSES.contains(&entry.license.as_str()), "{id}");
            assert!(entry.home.starts_with("https://"), "{id}");
            assert!(entry.sources().next().is_some(), "{id}");
            for (family, source) in entry.sources() {
                match source {
                    Source::Package(package) => check_package(package, family),
                    Source::Store(name) => {
                        assert!(Source::in_store(name, family).is_some(), "{id}");
                    }
                }
            }
        }
        let packages = catalogue.entries().iter().flat_map(Entry::sources);
        let packages: Vec<&Package> = packages
            .filter_map(|(_, source)| match source {
                Source::Package(package) => Some(package),
                Source::Store(_) => None,
            })
            .collect();
        let hashes: HashSet<&String> = packages.iter().map(|package| &package.sha256).collect();
        assert_eq!(hashes.len(), packages.len());
    }

    #[test]
    fn an_entry_is_shown_with_its_builds_in_the_language_of_the_person() {
        let catalogue = Catalogue::parse(CATALOGUE).unwrap();
        let shown = catalogue.find("clearurls").unwrap().shown(|_, _| None);
        let versions: Vec<_> = shown
            .builds
            .iter()
            .map(|build| build.version.is_some())
            .collect();
        assert_eq!(versions, [true, false]);
        assert_eq!(
            shown.about.in_language("ru"),
            "Убирает из ссылок метки для слежки"
        );
        assert!(catalogue.find("nothing").is_none());
    }
}
