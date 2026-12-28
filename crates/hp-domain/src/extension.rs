//! Extensions of browsers (05 §3): the library of a person, sets of them, and what a profile
//! gets.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet};
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::{ExtensionId, ExtensionSetId};
use crate::profile::{EngineId, GroupName};

/// A package is made for the browsers of one family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Family {
    Chromium,
    Firefox,
}

impl Family {
    #[must_use]
    pub fn of(engine: &EngineId) -> Self {
        if *engine == EngineId::ALIASMODE {
            Self::Chromium
        } else {
            Self::Firefox
        }
    }
}

/// Where an extension comes from, and where its next version is looked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "origin", rename_all = "snake_case")]
pub enum Origin {
    ChromeStore,
    /// addons.mozilla.org.
    Mozilla {
        slug: String,
    },
    /// The list of ready extensions inside the program. A newer program knows newer versions.
    Catalogue {
        /// What the list calls it.
        entry: String,
    },
    /// A file or a folder of this computer. Nobody looks for its next version.
    File,
}

/// A text in the languages of the program, and in the one its author thinks of first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Words {
    pub first: String,
    /// By the language: `ru`, `en`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub others: BTreeMap<String, String>,
}

impl Words {
    #[must_use]
    pub fn in_language(&self, language: &str) -> &str {
        self.others.get(language).unwrap_or(&self.first)
    }
}

/// What an extension may do.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Rights {
    /// Of the browser: `tabs`, `cookies`.
    pub permissions: Vec<String>,
    /// Patterns such as `*://*.example.com/*`. [`ALL_SITES`] stands for every way to say it.
    pub sites: Vec<String>,
}

pub const ALL_SITES: &str = "<all_urls>";

impl Rights {
    /// What is here and not in `old`. An extension that already sees every site gets nothing
    /// new with one more.
    #[must_use]
    pub fn beyond(&self, old: &Self) -> Self {
        let has_all = old.sites.iter().any(|site| site == ALL_SITES);
        let new = |all: &[String], known: &[String]| {
            let new = all.iter().filter(|right| !known.contains(right));
            new.cloned().collect()
        };
        Self {
            permissions: new(&self.permissions, &old.permissions),
            sites: if has_all {
                Vec::new()
            } else {
                new(&self.sites, &old.sites)
            },
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.permissions.is_empty() && self.sites.is_empty()
    }
}

/// What its author says about a package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Description {
    pub family: Family,
    /// What the browser calls it: 32 letters in Chromium, `name@example.com` or a UUID in
    /// Firefox. The data of the extension belongs to it.
    pub browser_id: String,
    pub name: Words,
    #[serde(default)]
    pub about: Words,
    pub version: String,
    pub rights: Rights,
    /// The versions of the browser it works in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oldest_browser: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub newest_browser: Option<String>,
}

impl Description {
    /// Why a browser does not take it.
    #[must_use]
    pub fn misfit(&self, engine: &EngineId, browser_version: &str) -> Option<Misfit> {
        if Family::of(engine) != self.family {
            return Some(Misfit::OtherBrowser);
        }
        let compare = |bound: &String| compare_versions(browser_version, bound);
        if self.oldest_browser.as_ref().map(compare) == Some(Ordering::Less) {
            return Some(Misfit::OldBrowser);
        }
        let newest = self.newest_browser.as_ref();
        (newest.map(compare) == Some(Ordering::Greater)).then_some(Misfit::NewBrowser)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Misfit {
    /// It is for the browsers of another family.
    OtherBrowser,
    /// It needs a newer browser.
    OldBrowser,
    /// It works only in older browsers.
    NewBrowser,
}

/// Number by number. `*` is above everything; what is no number counts as zero.
#[must_use]
pub fn compare_versions(one: &str, other: &str) -> Ordering {
    let number = |part: &str| match part {
        "*" => u64::MAX,
        part => {
            let digits = part.find(|c: char| !c.is_ascii_digit());
            part[..digits.unwrap_or(part.len())].parse().unwrap_or(0)
        }
    };
    let (mut one, mut other) = (one.split('.'), other.split('.'));
    loop {
        match (one.next(), other.next()) {
            (None, None) => return Ordering::Equal,
            (one, other) => {
                let order = number(one.unwrap_or("0")).cmp(&number(other.unwrap_or("0")));
                if order.is_ne() {
                    return order;
                }
            }
        }
    }
}

/// A version that waits for a word of the person: it wants more than the present one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Waiting {
    pub version: String,
    pub wants: Rights,
}

/// An extension of the library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExtensionCard {
    pub id: ExtensionId,
    #[serde(flatten)]
    pub description: Description,
    #[serde(flatten)]
    pub origin: Origin,
    pub added_at: i64,
    pub updated_at: i64,
    /// Of its files, in bytes.
    pub size: u64,
    /// The file with its picture, as the program finds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<Waiting>,
    /// Why the last search for a newer version came to nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<PackageProblem>,
}

impl ExtensionCard {
    /// The one that waits for the person, or else its own.
    #[must_use]
    pub fn newest_version(&self) -> &str {
        let waiting = self.waiting.as_ref().map(|waiting| &waiting.version);
        waiting.unwrap_or(&self.description.version)
    }
}

/// Extensions that go together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExtensionSet {
    pub id: ExtensionSetId,
    pub name: GroupName,
    pub extensions: Vec<ExtensionId>,
}

/// What a profile has chosen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Chosen {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sets: Vec<ExtensionSetId>,
    /// Besides the sets.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<ExtensionId>,
    /// In spite of the sets.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<ExtensionId>,
}

impl Chosen {
    /// The extensions of the profile, each once: those of the sets and its own.
    #[must_use]
    pub fn all(&self, sets: &[ExtensionSet]) -> Vec<ExtensionId> {
        let of_sets = self.sets.iter().filter_map(|id| {
            let set = sets.iter().find(|set| set.id == *id)?;
            Some(&set.extensions)
        });
        let mut seen: HashSet<ExtensionId> = self.removed.iter().copied().collect();
        let all = of_sets.flatten().chain(&self.added).copied();
        all.filter(|id| seen.insert(*id)).collect()
    }

    /// The person wants the extension, or does not want it any more. Whether it comes from a
    /// set is not their worry.
    pub fn want(&mut self, id: ExtensionId, is_wanted: bool, sets: &[ExtensionSet]) {
        self.added.retain(|added| *added != id);
        self.removed.retain(|removed| *removed != id);
        let is_there = self.all(sets).contains(&id);
        match (is_wanted, is_there) {
            (true, false) => self.added.push(id),
            (false, true) => self.removed.push(id),
            _ => {}
        }
    }
}

/// Why a package does not get into the library.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, thiserror::Error,
)]
#[serde(rename_all = "snake_case")]
pub enum PackageProblem {
    #[error("nobody knows what this text means")]
    Unclear,
    #[error("the store does not have it")]
    NotFound,
    #[error("no connection to the store")]
    Network,
    #[error("the program goes online through a proxy, and nothing comes through it")]
    Proxy,
    #[error("the file cannot be read")]
    Unreadable,
    #[error("this is not an extension")]
    NotAnExtension,
    #[error("the package is of a format browsers do not take any more")]
    OldFormat,
    #[error("the signature does not fit: the package was changed on its way")]
    Signature,
    #[error("this is not the extension that was asked for")]
    AnotherOne,
    #[error("the package is too large")]
    TooLarge,
    #[error("the archive is made to do harm")]
    Unsafe,
    #[error("the manifest cannot be read, or a file it names is missing")]
    Broken,
    #[error("the first version of the manifest, or none at all")]
    OldManifest,
    #[error("it may change the proxy of the browser")]
    ChangesProxy,
    #[error("the files of the program cannot be written")]
    Disk,
    /// Anybody can write the name of another extension into a file.
    #[error("the library has this extension, and a file does not take its place: delete it first")]
    Known,
}

impl fmt::Display for Family {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Chromium => "chromium",
            Self::Firefox => "firefox",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_by_numbers() {
        for (one, other, order) in [
            ("1.10", "1.9", Ordering::Greater),
            ("1.0", "1", Ordering::Equal),
            ("159.0.8154.34", "159", Ordering::Greater),
            ("159.0", "158.*", Ordering::Greater),
            ("158.5", "158.*", Ordering::Less),
            ("140.0a1", "140.0", Ordering::Equal),
        ] {
            assert_eq!(compare_versions(one, other), order, "{one} {other}");
        }
    }

    #[test]
    fn a_tick_is_all_a_person_has_to_know_of() {
        let [one, two, three] = [(); 3].map(|()| ExtensionId::new());
        let set = ExtensionSet {
            id: ExtensionSetId::new(),
            name: GroupName::new("Wallets").unwrap(),
            extensions: vec![one, two],
        };
        let sets = [set];
        let mut chosen = Chosen {
            sets: vec![sets[0].id],
            ..Chosen::default()
        };
        assert_eq!(chosen.all(&sets), [one, two]);
        chosen.want(three, true, &sets);
        chosen.want(one, false, &sets);
        assert_eq!(chosen.all(&sets), [two, three]);
        assert_eq!((&chosen.added, &chosen.removed), (&vec![three], &vec![one]));
        // Back to the set as it is: nothing special is remembered.
        chosen.want(three, false, &sets);
        chosen.want(one, true, &sets);
        chosen.want(two, true, &sets);
        assert_eq!((chosen.added.len(), chosen.removed.len()), (0, 0));
        assert_eq!(chosen.all(&sets), [one, two]);
    }

    #[test]
    fn only_new_rights_are_new() {
        let rights = |permissions: &[&str], sites: &[&str]| Rights {
            permissions: permissions.iter().copied().map(str::to_owned).collect(),
            sites: sites.iter().copied().map(str::to_owned).collect(),
        };
        let old = rights(&["tabs"], &["*://a.example/*"]);
        assert!(old.beyond(&old).is_empty());
        let new = rights(&["tabs", "cookies"], &["*://a.example/*", ALL_SITES]);
        assert_eq!(new.beyond(&old), rights(&["cookies"], &[ALL_SITES]));
        let everywhere = rights(&["tabs"], &[ALL_SITES]);
        assert!(old.beyond(&everywhere).is_empty());
    }

    #[test]
    fn a_browser_that_is_too_old_or_another_one_is_told_about() {
        let words = Words::default();
        let made_for = |family, oldest: Option<&str>, newest: Option<&str>| Description {
            family,
            browser_id: "a".into(),
            name: words.clone(),
            about: words.clone(),
            version: "1".into(),
            rights: Rights::default(),
            oldest_browser: oldest.map(Into::into),
            newest_browser: newest.map(Into::into),
        };
        let (alias, camou) = (EngineId::ALIASMODE, EngineId::CAMOUCAT);
        let chromium = made_for(Family::Chromium, Some("160"), None);
        assert_eq!(
            chromium.misfit(&alias, "159.0.8154.34"),
            Some(Misfit::OldBrowser)
        );
        assert_eq!(chromium.misfit(&alias, "160.0.1.2"), None);
        assert_eq!(chromium.misfit(&camou, "160.0"), Some(Misfit::OtherBrowser));
        let firefox = made_for(Family::Firefox, Some("115.0"), Some("158.*"));
        assert_eq!(firefox.misfit(&camou, "159.0"), Some(Misfit::NewBrowser));
        assert_eq!(firefox.misfit(&camou, "158.0"), None);
    }
}
