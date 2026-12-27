//! Ready extensions: those the program knows by itself, each from its author.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::extension::{Family, Words};
use crate::id::ExtensionId;

/// What people look for them by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    /// Ads and trackers.
    Ads,
    Passwords,
    Cookies,
    Appearance,
    Tools,
}

impl Category {
    pub const ALL: [Self; 5] = [
        Self::Ads,
        Self::Passwords,
        Self::Cookies,
        Self::Appearance,
        Self::Tools,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ads => "ads",
            Self::Passwords => "passwords",
            Self::Cookies => "cookies",
            Self::Appearance => "appearance",
            Self::Tools => "tools",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReadyExtension {
    /// What commands call it: `dark-reader`.
    pub id: String,
    pub name: String,
    pub category: Category,
    /// What it does, in a line.
    pub about: Words,
    /// What is good to know before: that sites can notice it, for one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<Words>,
    pub license: String,
    /// The page of its author.
    pub home: String,
    /// One for each family of browsers it is made for.
    pub builds: Vec<ReadyBuild>,
}

impl ReadyExtension {
    /// Whether the library has it for every browser it is made for.
    #[must_use]
    pub fn is_added(&self) -> bool {
        self.builds.iter().all(|build| build.extension_id.is_some())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReadyBuild {
    pub family: Family,
    /// Missing: it comes from a store, and the store knows the version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// What it is in the library, if it is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extension_id: Option<ExtensionId>,
}
