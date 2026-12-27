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

/// Making a key of a password takes a second or two.
const WITH_PASSWORD: CommandMeta = CommandMeta {
    ui_only: true,
    ..CommandMeta::immediate(false).slow()
};

/// Gives the profiles a password. Those that have one already and those that keep nothing are
/// left alone. Without profiles it only tells whether the password is good enough.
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileUnlockOutput {
    /// Those that are open now. None of the wanted ones: the password is wrong.
    pub profiles: Vec<ProfileCard>,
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
