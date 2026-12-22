//! Opening and closing profiles (06 §7.3). The work goes on after the answer: `session_list`
//! tells how far it is, and `CoreEvent::SessionsChanged` when to look.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Ack, CommandMeta, Request};
use crate::id::ProfileId;
use crate::profile::LaunchMode;
use crate::session::{OnMismatch, Session};

/// The profiles that are open, are opening or did not open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionList {}

impl Request for SessionList {
    const NAME: &'static str = "session_list";
    const META: CommandMeta = CommandMeta::immediate(true);
    type Output = Vec<Session>;
}

/// Opens the profiles; those that are open stay as they are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileLaunch {
    pub profile_ids: Vec<ProfileId>,
    #[serde(default)]
    pub on_geo_mismatch: OnMismatch,
    /// What to do when the computer has less than the fingerprint promises. `as_is` is the
    /// same as to ask.
    #[serde(default)]
    pub on_computer_change: OnMismatch,
    /// Take the extensions out of the browser that may change its proxy.
    #[serde(default)]
    pub remove_foreign: bool,
    /// The person knows that sites will see the address of this computer.
    #[serde(default)]
    pub allow_direct: bool,
    /// `managed`: agents can work with the pages. Without it an agent gets `managed`, and a
    /// person what is set in the profile.
    #[serde(default)]
    pub launch_mode: Option<LaunchMode>,
    /// Wait so many seconds until every profile is open or has failed, 60 at most. Without it
    /// the answer comes at once, and `session_list` tells how far they are.
    #[serde(default)]
    pub wait_s: Option<u16>,
}

impl Request for ProfileLaunch {
    const NAME: &'static str = "profile_launch";
    const META: CommandMeta = CommandMeta::immediate(false).slow();
    /// How they are now. One that is not there is closed.
    type Output = Vec<Session>;
}

/// Closes the profiles as the cross of their windows does. A profile that did not open is
/// forgotten.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileStop {
    pub profile_ids: Vec<ProfileId>,
    /// Do not wait for the browser: what it has not saved is lost.
    #[serde(default)]
    pub force: bool,
}

impl Request for ProfileStop {
    const NAME: &'static str = "profile_stop";
    const META: CommandMeta = CommandMeta::immediate(false);
    type Output = Ack;
}
