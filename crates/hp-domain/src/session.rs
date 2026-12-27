//! Open profiles: from the press of the button to the end of the browser (01 §5).

use std::net::IpAddr;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::engine::InstallProblem;
use crate::id::{ProfileId, RouteId};
use crate::identity::ComputerChange;
use crate::profile::RunState;
use crate::route::{HopProblem, NetProblem, Place};

/// Why a profile did not open, or what ended it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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
    /// The browser has opened for a check and does not answer.
    Silent,
    /// The files of the profile cannot be written.
    Disk,
    /// The network process does not start.
    NoNetwork,
    /// The program that speaks to the server of the way did not come.
    NoProgram { reason: InstallProblem },
    /// The password of the proxy is gone or cannot be read.
    PasswordLost,
    /// The proxy does not let through, so sites cannot be reached.
    Proxy {
        /// The place of the proxy in its chain, from zero.
        hop: usize,
        reason: NetProblem,
    },
    /// The way works, but the services that tell its address do not answer.
    ExitUnknown,
    /// The proxy changes its address between places with different time zones.
    ExitChanging,
    /// The base that tells the country of an address is not here yet.
    NoGeoBase,
    /// The base does not know the address.
    PlaceUnknown { ip: IpAddr },
    /// Without a proxy sites see the address of this computer, and the person has not said yes.
    DirectAsks,
    /// The settings do not let profiles go online without a proxy.
    DirectForbidden,
    /// The fingerprint tells of another place than the address does. The person decides.
    Geo(Box<GeoQuestion>),
    /// The person has put extensions into the browser that may lead it past its proxy.
    ForeignExtensions { names: Vec<String> },
    /// The computer is not what the fingerprint promises. The person decides.
    Computer { changes: Vec<ComputerChange> },
    /// Another program has taken the port of the profile while its network was down.
    PortTaken,
    /// The network process fell over again and again.
    NetworkLost,
    /// The browser ended by itself, and not as it should.
    Crashed { code: u32 },
    /// Its proxy has been deleted while the profile was locked.
    NoRoute,
    /// It has a password, and nobody has given it.
    Locked,
    /// Its data could not be decrypted.
    NotOpened(SealProblem),
    /// Its data could not be encrypted again and lie in the open.
    NotSealed(SealProblem),
    /// Something nobody has foreseen; the log knows more.
    Internal,
}

impl LaunchProblem {
    /// Only the browser of the profile is not in order.
    #[must_use]
    pub fn is_about_browser(&self) -> bool {
        matches!(self, Self::NotInstalled | Self::Damaged)
    }
}

/// Why the data of a profile with a password stay as they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SealProblem {
    Locked,
    NoRoom,
    /// The archive is cut or changed.
    Damaged,
    Missing,
    /// It was written by a newer version of the program.
    Newer,
    /// Another program holds a file.
    Busy,
    /// A file has a name that cannot be written down.
    Name,
    Disk,
    /// The person has changed their mind.
    Stopped,
}

impl From<HopProblem> for LaunchProblem {
    fn from(HopProblem { hop, problem }: HopProblem) -> Self {
        Self::Proxy {
            hop,
            reason: problem,
        }
    }
}

/// What to do when the fingerprint tells of another place than the address.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OnMismatch {
    /// Do not open and tell what differs. A new profile is fitted without a question.
    #[default]
    #[serde(rename = "fail")]
    Ask,
    /// Change the languages and the time zone of the fingerprint, then open.
    #[serde(rename = "align")]
    Fit,
    /// Open, and do not ask about this place again.
    AsIs,
}

/// Where the exit is and what in the fingerprint tells otherwise.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GeoQuestion {
    /// `None`: without a proxy, sites see where this computer is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<Difference>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<Difference>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Difference {
    /// `None`: the fingerprint does not tell yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<String>,
    pub wanted: String,
}

/// A profile that is not in the list of sessions is closed, and nothing is wrong with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SessionState {
    /// Opens as soon as its browser is downloaded and in order: `engine_list` tells how far
    /// that is.
    AwaitsBrowser,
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
    /// Its data are being decrypted, in bytes.
    Unsealing {
        done: u64,
        whole: u64,
    },
    /// Its data are being encrypted, in bytes. Nothing can be done with the profile meanwhile.
    Sealing {
        done: u64,
        whole: u64,
    },
    /// Its data are being read into a file, in bytes. Nobody can open it meanwhile.
    Moving {
        done: u64,
        whole: u64,
    },
    Failed(LaunchProblem),
}

impl SessionState {
    /// The browser runs or is about to.
    #[must_use]
    pub fn is_active(&self) -> bool {
        !matches!(self, Self::Failed(_))
    }

    /// It is not open yet, but will be soon.
    #[must_use]
    pub fn is_opening(&self) -> bool {
        matches!(
            self,
            Self::AwaitsBrowser | Self::Queued | Self::Starting | Self::Unsealing { .. }
        )
    }

    /// What the search calls it.
    #[must_use]
    pub fn run_state(&self) -> RunState {
        match self {
            Self::AwaitsBrowser | Self::Queued | Self::Starting | Self::Unsealing { .. } => {
                RunState::Starting
            }
            Self::Running { .. }
            | Self::Closing { .. }
            | Self::Sealing { .. }
            | Self::Moving { .. } => RunState::Running,
            Self::Failed(_) => RunState::Error,
        }
    }
}

/// How the network of an open profile is doing.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct NetworkState {
    /// Bytes from the browser to sites since the profile was opened.
    pub up: u64,
    pub down: u64,
    /// What is wrong with a proxy now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trouble: Option<HopProblem>,
    /// The network process has fallen over and is being started again.
    #[serde(default)]
    pub is_down: bool,
}

/// Nothing goes out of an open profile any more: until its way is as it was, or until the
/// person says how to go on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Cut {
    pub since: i64,
    pub route_id: RouteId,
    #[serde(flatten)]
    pub why: CutReason,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum CutReason {
    /// The proxy does not let through any more.
    Proxy {
        /// The place of the proxy in its chain, from zero.
        hop: usize,
        problem: NetProblem,
    },
    /// The way comes out in another country or, without a proxy, in another network.
    Moved { place: Place },
    /// It goes past the proxy, and sites would see the address of this computer. Programs that are
    /// switched off often let everything through past their server.
    Bare,
    /// Nobody can tell where it comes out.
    Unclear,
}

/// An address sites have seen, and where it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Address {
    pub ip: IpAddr,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
}

/// The proxy of an open profile shows another address of the same country now. Pages go on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NewAddress {
    pub since: i64,
    pub route_id: RouteId,
    /// The one right before.
    pub was: Address,
    pub now: Address,
    /// What the browser tells since it opened is still true: its time zone, and the address it
    /// names in calls. Otherwise it has to open again to fit.
    pub fits: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Session {
    pub profile_id: ProfileId,
    #[serde(flatten)]
    pub state: SessionState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<NetworkState>,
    /// The network is shut: the proxy has broken off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut: Option<Cut>,
    /// `None`: sites see the address they have seen at the start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_address: Option<NewAddress>,
    /// The way an open profile goes. It may be another one than the profile has got for its next
    /// start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route_id: Option<RouteId>,
    /// `None`: opened in the usual mode, where agents cannot reach the pages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<Hold>,
}

/// Who works with the pages of an open profile now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "who", rename_all = "snake_case")]
pub enum Hold {
    /// Whoever comes first.
    Nobody,
    Agent {
        name: String,
    },
    /// Agents wait until the person gives it back.
    Person {
        /// What an agent has asked them to do.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
}
