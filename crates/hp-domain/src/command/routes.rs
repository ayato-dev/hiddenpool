//! Commands of proxies (06 §7.5). Passwords only go in: no answer has one.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::profiles::{Changed, ProfilesOutput};
use super::{Ack, CommandMeta, Request};
use crate::engine::EngineVersion;
use crate::geo::GeoBaseState;
use crate::host::Host;
use crate::id::{ProfileId, RouteId};
use crate::profile::RouteName;
use crate::route::{ConfProblem, LineProblem, Password, Protocol, RouteCard, SiteAnswer, Way};

/// Lines one list may have.
pub const MAX_LINES: usize = 10_000;

const READ: CommandMeta = CommandMeta::immediate(true);
const WRITE: CommandMeta = CommandMeta::immediate(false);
const DANGER: CommandMeta = CommandMeta {
    dangerous: true,
    ..WRITE
};

/// Lists the proxies, chains and VPNs profiles can go through, and what their last checks told:
/// address, country, speed. Passwords are not shown.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RouteList {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RouteListOutput {
    pub items: Vec<RouteCard>,
    /// Whether the passwords can be read.
    pub key: KeyState,
    /// The routes that are being checked now.
    pub checking: Vec<RouteId>,
    /// The base that tells the countries.
    pub places: GeoBaseState,
    /// The programs some of the routes need.
    #[serde(default)]
    pub programs: Vec<EngineVersion>,
}

request!(RouteList, "route_list", READ, RouteListOutput);

/// How it stands with the key to the passwords, which the system keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KeyState {
    /// It is there, or there is no password it would be needed for.
    Known,
    /// It is gone for good, and `vault_reset` is the only way on.
    Lost,
    /// The system does not give it: its keychain is locked, or the person has said no. Nobody is
    /// asked again before `vault_open`.
    Refused,
}

/// One proxy, chain or VPN without its password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RouteGet {
    pub route_id: RouteId,
}

request!(RouteGet, "route_get", READ, RouteCard);

/// Adds a proxy, a VPN, Tor or a chain of saved ones. The password of a VPN is all its keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RouteCreate {
    /// Without it a proxy is called after its address.
    #[serde(default)]
    pub name: Option<RouteName>,
    #[serde(flatten)]
    pub way: Way,
    #[serde(default)]
    pub password: Password,
}

request!(RouteCreate, "route_create", WRITE, RouteCard);

/// Changes a proxy, a chain or a VPN; a missing field stays as it is. An open profile keeps the old
/// one until it is opened again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RouteUpdate {
    pub route_id: RouteId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<RouteName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub way: Option<Way>,
    /// An empty text takes the password away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<Password>,
    /// Tell nobody when it shows another address of the same country.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ignores_new_address: Option<bool>,
}

// An open profile keeps the old proxy until it is opened again.
request!(RouteUpdate, "route_update", DANGER, RouteCard);

/// Removes proxies, chains or VPNs. Those that profiles use need `reassign_to`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RouteDelete {
    pub route_ids: Vec<RouteId>,
    /// Where the profiles of these routes go. Without it a route in use is not removed.
    #[serde(default)]
    pub reassign_to: Option<RouteId>,
}

request!(RouteDelete, "route_delete", DANGER, Changed);

/// Adds the proxies and the servers of a list, one a line, or the VPN of a `.conf` file. With `dry_run` only
/// tells what is in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RouteImport {
    pub text: Password,
    /// The protocol of the lines without one. Missing: the first check finds it out.
    #[serde(default)]
    pub protocol: Option<Protocol>,
    /// Proxies without a name are called `prefix 1`, `prefix 2` and so on. The VPN of a file is
    /// called so itself.
    #[serde(default)]
    pub name_prefix: Option<RouteName>,
    /// What `1.1.1.1:80:2.2.2.2:90` is. Missing: such lines are left out.
    #[serde(default)]
    pub unclear: Option<Reading>,
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Reading {
    /// `host:port:login:password`.
    AddressFirst,
    /// `login:password:host:port`.
    LoginFirst,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RouteImportOutput {
    /// Every line that is not empty and not a comment.
    pub lines: Vec<ImportedLine>,
}

impl RouteImportOutput {
    /// The routes that were there and have other settings now.
    #[must_use]
    pub fn renewed(&self) -> Vec<RouteId> {
        let lines = self.lines.iter();
        let renewed = lines.filter_map(|line| match &line.result {
            LineResult::Renewed { route_id, .. } => Some(*route_id),
            _ => None,
        });
        renewed.collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ImportedLine {
    /// The number of the line in the list, from one.
    pub line: usize,
    #[serde(flatten)]
    pub result: LineResult,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum LineResult {
    /// `route_id` is there after the import.
    New {
        #[serde(flatten)]
        way: Way,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        has_password: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        route_id: Option<RouteId>,
    },
    /// The same proxy as in an earlier line.
    Repeated {
        of_line: usize,
    },
    /// The proxy has been saved before.
    Known {
        route_id: RouteId,
        name: RouteName,
    },
    /// The VPN has been saved before, but its file has other settings now. They take the place of
    /// those there were.
    Renewed {
        route_id: RouteId,
        name: RouteName,
    },
    /// The line may be read in two ways, and nobody said in which.
    Unclear,
    Bad(LineProblem),
    /// The text is a file of a VPN, and something in it is wrong.
    BadFile(ConfProblem),
}

request!(RouteImport, "route_import", WRITE, RouteImportOutput);

/// Checks proxies: whether they work, their address and country. Answers at once; `route_list`
/// tells the results.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RouteCheck {
    pub route_ids: Vec<RouteId>,
}

request!(RouteCheck, "route_check", READ, Ack);

/// Looks which of these sites open without a proxy, and which only past the filter of the
/// provider. The sites see the address of this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SitesCheck {
    pub sites: Vec<Host>,
}

// The answers come in the order of the sites.
request!(
    SitesCheck,
    "sites_check",
    CommandMeta {
        ui_only: true,
        ..READ
    }
    .slow(),
    Vec<SiteAnswer>
);

/// Brings the base that tells the countries, or a newer one. Answers at once; `route_list` tells
/// how far it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PlacesBring {}

request!(
    PlacesBring,
    "places_bring",
    CommandMeta {
        ui_only: true,
        ..READ
    },
    Ack
);

/// Gives proxies to profiles: one to each in turn, from the beginning again when there are fewer
/// proxies. Answers with the profiles as they were before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RouteDistribute {
    pub profile_ids: Vec<ProfileId>,
    pub route_ids: Vec<RouteId>,
}

request!(RouteDistribute, "route_distribute", WRITE, ProfilesOutput);

/// A proxy as a link for another program. The password only when it is asked for, and only
/// for the interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RouteLink {
    pub route_id: RouteId,
    #[serde(default)]
    pub with_password: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Link {
    pub link: String,
}

request!(
    RouteLink,
    "route_link",
    CommandMeta {
        ui_only: true,
        ..READ
    },
    Link
);

/// Forgets all passwords, for when the key to them is gone. The proxies stay.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VaultReset {}

request!(VaultReset, "vault_reset", DANGER, Ack);

/// Asks the system for the key to the passwords once more. The person may have to answer it first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VaultOpen {}

request!(
    VaultOpen,
    "vault_open",
    CommandMeta {
        ui_only: true,
        ..WRITE.slow()
    },
    Ack
);
