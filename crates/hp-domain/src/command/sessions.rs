//! Opening and closing profiles (06 §7.3). The work goes on after the answer: `session_list`
//! tells how far it is, and `CoreEvent::SessionsChanged` when to look.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Ack, CommandMeta, Request};
use crate::id::{ProfileId, RouteId};
use crate::profile::LaunchMode;
use crate::session::{OnMismatch, Session};

/// Lists the profiles that are open, are opening or did not open, and why. A profile that is not in
/// the list is closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionList {}

request!(
    SessionList,
    "session_list",
    CommandMeta::immediate(true),
    Vec<Session>
);

/// Opens profiles in browsers of their own, each through its proxy. Those that are open stay as
/// they are. Set `wait_s` to get the answer when they are ready. When one has failed with
/// `direct_asks`, it has no proxy: give it one, or call again with `allow_direct`. With `geo`,
/// its fingerprint tells of another country than its proxy: call again with `on_geo_mismatch`
/// set to `align`. With `bare`, its proxy lets everything through past its server, or may do so:
/// have it switched on, or call again with `allow_bare`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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
    /// The person knows that the proxy lets everything through past its server, or may do so, and
    /// that sites see the address of this computer then.
    #[serde(default)]
    pub allow_bare: bool,
    /// `managed`: agents can work with the pages. Without it an agent gets `managed`, and a
    /// person what is set in the profile.
    #[serde(default)]
    pub launch_mode: Option<LaunchMode>,
    /// Wait so many seconds until every profile is open or has failed, 60 at most. Without it
    /// the answer comes at once, and `session_list` tells how far they are.
    #[serde(default)]
    pub wait_s: Option<u16>,
}

// How they are now. One that is not there is closed.
request!(
    ProfileLaunch,
    "profile_launch",
    CommandMeta::immediate(false).slow(),
    Vec<Session>
);

/// Closes profiles as the cross of their windows does. A profile that did not open is forgotten.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileStop {
    pub profile_ids: Vec<ProfileId>,
    /// Do not wait for the browser: what it has not saved is lost.
    #[serde(default)]
    pub force: bool,
}

request!(
    ProfileStop,
    "profile_stop",
    CommandMeta::immediate(false),
    Ack
);

/// Open profiles go on by another way: through another proxy, or without one. Each browser closes
/// and opens again with the pages it had, and its fingerprint is fitted to the new place. For
/// profiles whose proxy has broken off: `session_list` tells of them in `cut`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileReroute {
    pub profile_ids: Vec<ProfileId>,
    pub route_id: RouteId,
    /// Only until the browser closes: the profile keeps the proxy it has.
    #[serde(default)]
    pub only_now: bool,
    /// The same as in `profile_launch`.
    #[serde(default)]
    pub allow_bare: bool,
}

request!(
    ProfileReroute,
    "profile_reroute",
    CommandMeta::immediate(false).slow(),
    Ack
);
