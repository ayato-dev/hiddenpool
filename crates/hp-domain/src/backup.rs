//! Copies of the database (08 §2.11).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What a copy was made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum CopyKind {
    Daily,
    /// A newer version of the program was about to change the database.
    PreMigrate,
    /// The program was about to be replaced by a newer one.
    PreUpdate,
    /// Another copy was about to take its place.
    PreRestore,
}

impl CopyKind {
    pub const ALL: [Self; 4] = [
        Self::Daily,
        Self::PreMigrate,
        Self::PreUpdate,
        Self::PreRestore,
    ];

    /// The name of its folder.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::PreMigrate => "pre-migrate",
            Self::PreUpdate => "pre-update",
            Self::PreRestore => "pre-restore",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Copy {
    /// Tells it from the others.
    pub name: String,
    pub kind: CopyKind,
    pub created_at: i64,
    /// How many profiles there are in it, if that is known.
    pub profiles: Option<u32>,
    pub size: u64,
}
