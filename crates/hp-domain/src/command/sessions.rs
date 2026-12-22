//! Opening and closing profiles (06 §7.3). The work goes on after the answer: `session_list`
//! tells how far it is, and `CoreEvent::SessionsChanged` when to look.

use serde::{Deserialize, Serialize};

use super::{Ack, CommandMeta, Request};
use crate::id::ProfileId;
use crate::session::Session;

/// The profiles that are open, are opening or did not open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionList {}

impl Request for SessionList {
    const NAME: &'static str = "session_list";
    const META: CommandMeta = CommandMeta::immediate(true);
    type Output = Vec<Session>;
}

/// Opens the profiles; those that are open stay as they are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileLaunch {
    pub profile_ids: Vec<ProfileId>,
}

impl Request for ProfileLaunch {
    const NAME: &'static str = "profile_launch";
    const META: CommandMeta = CommandMeta::immediate(false);
    type Output = Ack;
}

/// Closes the profiles as the cross of their windows does. A profile that did not open is
/// forgotten.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
