//! Passwords of profiles (09 §10). A password comes only from the window: neither the command
//! line nor an agent can give one. The work with the data goes on after the answer:
//! `session_list` tells how far it is.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::profiles::{ProfileCreate, ProfilesOutput};
use super::{Ack, CommandMeta, Request};
use crate::id::ProfileId;
use crate::profile::ProfileCard;
use crate::route::Password;
use crate::session::SealProblem;

/// Making a key of a password takes a second or two.
const WITH_PASSWORD: CommandMeta = CommandMeta {
    ui_only: true,
    ..CommandMeta::immediate(false).slow()
};

/// Whether the password is good enough for these profiles, or for ones that are not there yet.
/// Refuses one that is not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PasswordCheck {
    pub profile_ids: Vec<ProfileId>,
    pub password: Password,
}

request!(
    PasswordCheck,
    "password_check",
    CommandMeta {
        ui_only: true,
        ..CommandMeta::immediate(true)
    },
    Ack
);

/// Gives the profiles a password. Those that have one already and those that keep nothing are
/// left alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileSeal {
    pub profile_ids: Vec<ProfileId>,
    pub password: Password,
}

request!(ProfileSeal, "profile_seal", WITH_PASSWORD, Ack);

/// Creates profiles that have a password from the beginning. When the password is not good enough
/// for them, none is created.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileCreateSealed {
    pub create: ProfileCreate,
    pub password: Password,
}

request!(
    ProfileCreateSealed,
    "profile_create_sealed",
    WITH_PASSWORD,
    ProfilesOutput
);

/// Opens what the password opens until the end of the program or the next `profile_lock`.
/// Profiles that have got this password together open together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileUnlock {
    pub profile_ids: Vec<ProfileId>,
    pub password: Password,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileUnlockOutput {
    /// Those that are open now.
    pub profiles: Vec<ProfileCard>,
    /// The password is right, and they stay locked all the same. For every other profile that is
    /// not open it is wrong.
    pub failed: Vec<StillLocked>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StillLocked {
    pub profile_id: ProfileId,
    pub problem: SealProblem,
}

request!(
    ProfileUnlock,
    "profile_unlock",
    WITH_PASSWORD,
    ProfileUnlockOutput
);

/// Another password for profiles with the same one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfilePassword {
    pub profile_ids: Vec<ProfileId>,
    pub old: Password,
    pub new: Password,
}

request!(ProfilePassword, "profile_password", WITH_PASSWORD, Ack);

/// Takes the password away: the data lie in the open from then on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileUnseal {
    pub profile_ids: Vec<ProfileId>,
    pub password: Password,
}

request!(ProfileUnseal, "profile_unseal", WITH_PASSWORD, Ack);

/// Forgets the passwords. A profile that is open is locked when it closes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileLock {
    /// Empty: all of them.
    #[serde(default)]
    pub profile_ids: Vec<ProfileId>,
}

request!(
    ProfileLock,
    "profile_lock",
    CommandMeta::immediate(false),
    Ack
);
