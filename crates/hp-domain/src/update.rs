//! Newer versions of the program itself (08 §7).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A version somebody can have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Release {
    pub version: String,
    /// The page that tells what is new.
    pub notes: String,
    /// Of its package, in bytes.
    pub size: u64,
}

/// How the program is doing with its own age.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum UpdateState {
    /// This copy does not look for newer ones: it was built from the sources, or nobody has
    /// signed anything for it yet.
    #[default]
    Off,
    /// Nobody has asked yet.
    Unknown,
    Checking,
    /// There is nothing newer.
    Fresh {
        checked_at: i64,
    },
    Available {
        release: Release,
    },
    Downloading {
        release: Release,
    },
    /// It takes its place as soon as nobody needs this one.
    Waiting {
        release: Release,
        /// `None`: its turn has come.
        needed_by: Option<NeededBy>,
    },
    Failed {
        problem: UpdateProblem,
        /// What was being brought. `None`: the question itself has failed.
        release: Option<Release>,
    },
}

/// Whom a newer version waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NeededBy {
    /// The person: browsers are open.
    Browsers,
    /// Something long that the program does with the data.
    Work,
    /// Those who go from one profile to the next.
    Agents,
    /// Another start of the program from the same folder, with other data.
    Another,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, thiserror::Error,
)]
#[serde(rename_all = "snake_case")]
pub enum UpdateProblem {
    #[error("no connection to the place where versions are")]
    Network,
    #[error("the program goes online through a proxy, and nothing comes through it")]
    Proxy,
    /// Somebody else has written it, or it was changed on the way.
    #[error("the signature is wrong")]
    Signature,
    #[error("the package is not what was promised")]
    Damaged,
    #[error("there is no package for this computer")]
    NoPackage,
    #[error("the package cannot be written")]
    Disk,
}
