//! The list of versions (02 §5.1). It comes inside the program; a signed list from the network
//! joins it once the project has a public address.

use std::collections::BTreeMap;

use hp_domain::profile::EngineId;
use serde::Deserialize;

const SCHEMA: u32 = 1;
const EMBEDDED: &str = include_str!("../../../index/engine-index.json");
/// The programs of others that ways need, in the same form. What only a browser has is empty.
pub const TOOLS: &str = include_str!("../../../index/tools-index.json");
/// The key of the files for this computer, here and in the list of our own versions.
pub const PLATFORM: &str = if cfg!(target_os = "macos") {
    "macos-arm64"
} else {
    "windows-x64"
};

#[derive(Debug, thiserror::Error)]
pub enum IndexError {
    #[error("the list of versions cannot be read: {0}")]
    Json(#[from] serde_json::Error),
    #[error("the list of versions has the schema {0}, this program reads {SCHEMA}")]
    Schema(u32),
    #[error("{engine} {version}: {problem}")]
    Entry {
        engine: EngineId,
        version: String,
        problem: &'static str,
    },
}

/// The archive with a version and what must be inside it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct IndexFile {
    pub url: String,
    pub size: u64,
    pub sha256: String,
    /// The folder of the archive that holds the browser; empty when it is not in one.
    pub archive_root: String,
    pub executable: String,
    /// Without it the hash of the archive vouches for the program alone.
    pub executable_sha256: Option<String>,
    pub unpacked_size: u64,
    pub entries: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct IndexEntry {
    pub id: EngineId,
    pub name: String,
    pub based_on: String,
    pub version: String,
    pub browser_version: String,
    /// New profiles get it; one for each engine.
    pub recommended: bool,
    pub license: String,
    pub source_url: String,
    platforms: BTreeMap<String, IndexFile>,
}

impl IndexEntry {
    #[must_use]
    pub fn file(&self) -> Option<&IndexFile> {
        self.platforms.get(PLATFORM)
    }

    /// The name of the version becomes the name of a folder, and the hash is compared as text.
    fn check(&self) -> Result<(), &'static str> {
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-');
        if self.version.is_empty()
            || self.version.starts_with('.')
            || !self.version.chars().all(plain)
        {
            return Err("the version cannot be the name of a folder");
        }
        for file in self.platforms.values() {
            let hash = |text: &str| {
                text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            };
            if !hash(&file.sha256) || !file.executable_sha256.as_deref().is_none_or(hash) {
                return Err("a hash is not 64 small hexadecimal digits");
            }
            if !file.url.starts_with("https://") && !cfg!(feature = "test-support") {
                return Err("the address is not https");
            }
        }
        Ok(())
    }
}

/// Entries of engines and platforms this program does not know are left out.
#[derive(Debug, Clone)]
pub struct EngineIndex {
    entries: Vec<IndexEntry>,
}

impl EngineIndex {
    pub fn embedded() -> Result<Self, IndexError> {
        Self::parse(EMBEDDED)
    }

    pub fn parse(json: &str) -> Result<Self, IndexError> {
        #[derive(Deserialize)]
        struct Document {
            schema: u32,
            components: Vec<IndexEntry>,
        }
        let Document { schema, components } = serde_json::from_str(json)?;
        if schema != SCHEMA {
            return Err(IndexError::Schema(schema));
        }
        let mut entries: Vec<IndexEntry> = Vec::new();
        for entry in components {
            let clash = entries.iter().any(|other| {
                other.id == entry.id
                    && (other.version == entry.version || (other.recommended && entry.recommended))
            });
            let checked = if clash {
                Err("the version, or the recommended one, is there twice")
            } else {
                entry.check()
            };
            checked.map_err(|problem| IndexError::Entry {
                engine: entry.id.clone(),
                version: entry.version.clone(),
                problem,
            })?;
            if entry.file().is_some() {
                entries.push(entry);
            }
        }
        Ok(Self { entries })
    }

    #[must_use]
    pub fn entries(&self) -> &[IndexEntry] {
        &self.entries
    }

    #[must_use]
    pub fn find(&self, engine: &EngineId, version: &str) -> Option<&IndexEntry> {
        self.entries
            .iter()
            .find(|entry| entry.id == *engine && entry.version == version)
    }

    /// The version new profiles are pinned to.
    #[must_use]
    pub fn recommended(&self, engine: &EngineId) -> Option<&IndexEntry> {
        self.entries
            .iter()
            .find(|entry| entry.id == *engine && entry.recommended)
    }

    /// Both engines with versions that exist nowhere: `AliasMode` 159.0 and Camoucat 158.0.
    /// Nobody answers where they are to be downloaded from.
    #[cfg(feature = "test-support")]
    pub fn sample() -> Result<Self, IndexError> {
        let entry = |id: &str, name: &str, version: &str| {
            serde_json::json!({
                "id": id, "name": name, "based_on": "Chromium", "version": version,
                "browser_version": version, "recommended": true, "license": "MIT",
                "source_url": "https://example.invalid/source",
                "platforms": { PLATFORM: {
                    "url": "http://127.0.0.1:1/browser.zip", "size": 1000,
                    "sha256": "0".repeat(64), "archive_root": "", "executable": "browser.exe",
                    "unpacked_size": 2000, "entries": 1,
                } },
            })
        };
        let document = serde_json::json!({
            "schema": SCHEMA,
            "components": [
                entry("aliasmode", "AliasMode", "159.0"),
                entry("camoucat", "Camoucat", "158.0"),
            ],
        });
        Self::parse(&document.to_string())
    }
}
