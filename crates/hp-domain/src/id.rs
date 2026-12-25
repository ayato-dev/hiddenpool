//! Identifier types. Ids are lowercase hyphenated UUID strings in text and JSON.

use std::fmt;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

const UUID_TEXT_LEN: usize = 36;
const BASE32_ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// A string was not a hyphenated UUID.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid id: {0}")]
pub struct ParseIdError(String);

fn parse_uuid(s: &str) -> Result<Uuid, ParseIdError> {
    // `Uuid::parse_str` also accepts the simple and braced forms; ids are always hyphenated.
    if s.len() != UUID_TEXT_LEN {
        return Err(ParseIdError(format!("expected {UUID_TEXT_LEN} characters")));
    }
    Uuid::parse_str(s).map_err(|e| ParseIdError(e.to_string()))
}

macro_rules! uuid_id {
    ($(#[$meta:meta])* $name:ident, $generator:expr) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
        #[serde(into = "String", try_from = "String")]
        pub struct $name(pub Uuid);

        impl $name {
            #[must_use]
            pub fn new() -> Self {
                Self($generator)
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0.hyphenated())
            }
        }

        impl FromStr for $name {
            type Err = ParseIdError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                parse_uuid(s).map(Self)
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> Self {
                id.to_string()
            }
        }

        impl TryFrom<String> for $name {
            type Error = ParseIdError;

            fn try_from(s: String) -> Result<Self, Self::Error> {
                s.parse()
            }
        }
    };
}

uuid_id!(
    /// Identifies a browser profile (random, v4).
    ProfileId,
    Uuid::new_v4()
);
uuid_id!(
    /// Identifies a group of profiles (random, v4).
    GroupId,
    Uuid::new_v4()
);
uuid_id!(
    /// Identifies a stage in the life of an account (random, v4).
    StageId,
    Uuid::new_v4()
);
uuid_id!(
    /// Identifies a replaced identity in the history of a profile (random, v4).
    HistoryId,
    Uuid::new_v4()
);
uuid_id!(
    /// Identifies a preset of a device (random, v4).
    PresetId,
    Uuid::new_v4()
);
uuid_id!(
    /// Identifies a route (random, v4), the built-in [`RouteId::DIRECT`] aside.
    RouteId,
    Uuid::new_v4()
);
uuid_id!(
    /// Identifies a subscription (random, v4).
    SubscriptionId,
    Uuid::new_v4()
);
uuid_id!(
    /// Identifies an extension of the library (random, v4).
    ExtensionId,
    Uuid::new_v4()
);
uuid_id!(
    /// Identifies a set of extensions (random, v4).
    ExtensionSetId,
    Uuid::new_v4()
);
uuid_id!(
    /// Identifies one command call; time-ordered (v7) so logs sort by arrival.
    RequestId,
    Uuid::now_v7()
);
uuid_id!(
    /// Identifies an agent (random, v4).
    AgentId,
    Uuid::new_v4()
);

uuid_id!(
    /// Identifies a question of an agent to the person (random, v4).
    AskId,
    Uuid::new_v4()
);

uuid_id!(
    /// Identifies a long-running operation; time-ordered (v7).
    OperationId,
    Uuid::now_v7()
);

impl RouteId {
    /// The built-in route without a proxy. Its row is created together with the table.
    pub const DIRECT: Self = Self(Uuid::from_u128(1));
}

/// Short id shown to the user next to an error and written to the log next to its cause.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct ErrorId(pub String);

impl ErrorId {
    /// 8 base32 characters (RFC 4648 alphabet, no padding) from the first 5 bytes of a v4 UUID.
    #[must_use]
    pub fn random() -> Self {
        let bytes = Uuid::new_v4();
        let bytes = bytes.as_bytes();
        let bits = bytes[..5]
            .iter()
            .fold(0u64, |acc, b| (acc << 8) | u64::from(*b));
        let text = (0..8)
            .rev()
            .map(|group| {
                let index = usize::try_from((bits >> (group * 5)) & 0x1f).unwrap_or(0);
                char::from(BASE32_ALPHABET[index])
            })
            .collect();
        Self(text)
    }
}

impl fmt::Display for ErrorId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
