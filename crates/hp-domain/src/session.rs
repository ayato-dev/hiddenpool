//! Open profiles: from the press of the button to the end of the browser (01 §5).

use serde::{Deserialize, Serialize};

use crate::id::ProfileId;
use crate::profile::RunState;

/// Why a profile did not open, or what ended it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "problem", rename_all = "snake_case")]
pub enum LaunchProblem {
    /// The browser of the profile has not been downloaded.
    NotInstalled,
    /// Files of the browser are not what was installed.
    Damaged,
    /// Smart App Control or an antivirus.
    Blocked,
    /// Another browser works with the data of this profile.
    InUse,
    /// The browser does not accept the fingerprint, in its own words.
    Refused { reason: String },
    /// No window appeared in time.
    NoWindow,
    /// The files of the profile cannot be written.
    Disk,
    /// The browser ended by itself, and not as it should.
    Crashed { code: u32 },
    /// Something nobody has foreseen; the log knows more.
    Internal,
}

/// A profile that is not in the list of sessions is closed, and nothing is wrong with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SessionState {
    /// Waits until fewer browsers are starting.
    Queued,
    Starting,
    Running {
        since: i64,
    },
    /// `stuck`: the browser was asked to close and has not for a while; it may be asking the
    /// person something.
    Closing {
        stuck: bool,
    },
    Failed(LaunchProblem),
}

impl SessionState {
    /// The browser runs or is about to.
    #[must_use]
    pub fn is_active(&self) -> bool {
        !matches!(self, Self::Failed(_))
    }

    /// What the search calls it.
    #[must_use]
    pub fn run_state(&self) -> RunState {
        match self {
            Self::Queued | Self::Starting => RunState::Starting,
            Self::Running { .. } | Self::Closing { .. } => RunState::Running,
            Self::Failed(_) => RunState::Error,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub profile_id: ProfileId,
    #[serde(flatten)]
    pub state: SessionState,
}
