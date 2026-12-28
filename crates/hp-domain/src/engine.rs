//! Versions of the browsers and what is happening to them (02 §5.5).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::profile::{EngineId, ProfileCard, VersionId};

/// Why a version is not installed, or not fit for use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "problem", rename_all = "snake_case")]
pub enum InstallProblem {
    /// The server cannot be reached or stopped answering. What has arrived is kept.
    Network,
    /// The program goes online through a proxy, and nothing comes through it.
    Proxy,
    /// The server no longer has the file.
    Refused,
    /// What arrived is not the file the list of versions means. It has been deleted.
    WrongFile,
    NoSpace {
        needed: u64,
    },
    /// Windows did not let a file be written: a full disk, an antivirus, a lack of rights.
    Disk,
    /// Files have changed or gone since the installation.
    Damaged,
    /// A damaged version cannot be replaced while a browser runs from it.
    InUse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum EngineState {
    /// Can be downloaded.
    Available,
    /// Waits until fewer downloads run.
    Queued,
    Downloading {
        done: u64,
    },
    /// Stopped halfway, by the person or with the program.
    Paused {
        done: u64,
    },
    /// The files are compared with what they should be.
    Checking,
    Unpacking {
        done: u64,
    },
    Installed,
    Failed(InstallProblem),
}

impl EngineState {
    /// Something is going on, so there is nothing to start.
    #[must_use]
    pub fn is_busy(self) -> bool {
        matches!(
            self,
            Self::Queued | Self::Downloading { .. } | Self::Checking | Self::Unpacking { .. }
        )
    }

    /// The version is not here, and nobody brings it: whoever needs it has to ask for it.
    #[must_use]
    pub fn is_missing(self) -> bool {
        match self {
            Self::Available | Self::Paused { .. } => true,
            Self::Failed(problem) => {
                !matches!(problem, InstallProblem::Damaged | InstallProblem::InUse)
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EngineVersion {
    pub engine: EngineId,
    pub name: String,
    /// The browser it is made from: Chromium or Firefox.
    pub based_on: String,
    pub version: VersionId,
    /// Of Chromium or Firefox inside.
    pub browser_version: String,
    /// New profiles get it.
    pub recommended: bool,
    /// What `profile_update_browser` gives the profiles of this version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub newer: Option<VersionId>,
    pub source_url: String,
    pub license: String,
    pub download_size: u64,
    pub installed_size: u64,
    /// How many profiles outside and inside the bin are pinned to it.
    pub profiles: usize,
    #[serde(flatten)]
    pub state: EngineState,
}

impl EngineVersion {
    /// Whether the profile opens in this version.
    #[must_use]
    pub fn is_of(&self, card: &ProfileCard) -> bool {
        self.engine == card.engine && Some(&self.version) == card.engine_version.as_ref()
    }
}
