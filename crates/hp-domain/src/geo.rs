//! The base that tells where an address is.

use serde::{Deserialize, Serialize};

use crate::engine::InstallProblem;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum GeoBaseState {
    Missing,
    /// Bytes; `total` is 0 until the server has told it.
    Downloading {
        done: u64,
        total: u64,
    },
    /// `month` such as `2026-12`.
    Ready {
        month: String,
    },
    Failed {
        problem: InstallProblem,
    },
}
