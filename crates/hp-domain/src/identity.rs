//! What sites see of the computer behind a profile (04 §3), and what the generator has to know
//! about the real one (04 §4.1).
//!
//! Whatever the engine shows truthfully by itself is not stored: the graphics card, the voices
//! and the sound of this computer never pass through here.

use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::id::HistoryId;

/// The version of the JSON of [`Identity`].
pub const IDENTITY_SCHEMA: u32 = 1;
/// Replaced identities a profile can go back to.
pub const MAX_HISTORY: u32 = 5;

/// Everything about an identity that is drawn by chance follows from its seed. `AliasMode` gets
/// the same 32 hexadecimal digits. Never written to the log.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct IdentitySeed(#[serde(with = "uuid::serde::simple")] Uuid);

impl IdentitySeed {
    #[must_use]
    pub fn random() -> Self {
        Self(Uuid::new_v4())
    }

    #[must_use]
    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(Uuid::from_bytes(bytes))
    }

    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 16] {
        self.0.as_bytes()
    }

    #[must_use]
    pub fn to_hex(self) -> String {
        self.0.simple().to_string()
    }
}

impl fmt::Debug for IdentitySeed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("IdentitySeed(..)")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OsFamily {
    Windows,
    Macos,
    Linux,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Os {
    pub family: OsFamily,
    /// As people say it: `10` or `11` of Windows.
    pub version: String,
}

/// In CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenSize {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Geolocation {
    /// Sites are refused without a question, so the real place is never told.
    Blocked,
}

/// What must agree with the place a profile goes online from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Geo {
    /// BCP 47 tags, the preferred one first; never empty.
    pub languages: Vec<String>,
    /// An IANA name such as `Europe/Berlin`.
    pub time_zone: String,
    pub geolocation: Geolocation,
}

/// What only one of the engines understands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "engine", rename_all = "lowercase")]
pub enum Machine {
    Camoucat {
        cores: u16,
        /// The only font families pages can find. Empty for a system whose fonts are not known.
        fonts: Vec<String>,
    },
    /// The engine derives its machine from the seed by itself.
    AliasMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub seed: IdentitySeed,
    /// The generator that drew it.
    pub data_version: String,
    pub created_at: i64,
    pub os: Os,
    /// `None`: as the monitor.
    pub screen: Option<ScreenSize>,
    /// `None`: the browser takes the language and the time zone of the computer.
    pub geo: Option<Geo>,
    pub machine: Machine,
}

/// Why an identity was replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplaceReason {
    Regenerate,
    /// An older identity came back in its place.
    Restore,
    /// The languages and the time zone follow the place of the proxy.
    Fit,
}

/// A replaced identity the profile can go back to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplacedIdentity {
    pub id: HistoryId,
    pub reason: ReplaceReason,
    pub replaced_at: i64,
}

/// The main monitor in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Monitor {
    pub width: u32,
    pub height: u32,
    /// 100, 125, 150…
    pub scale_percent: u32,
}

impl Monitor {
    #[must_use]
    pub fn css_size(self) -> ScreenSize {
        let scale = self.scale_percent.max(1);
        let css = |pixels: u32| (pixels * 100 + scale / 2) / scale;
        ScreenSize {
            width: css(self.width),
            height: css(self.height),
        }
    }
}

/// This computer. What could not be read is `None` or empty: that is no reason to fail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Computer {
    pub os: Os,
    /// Logical ones.
    pub cores: u16,
    pub monitor: Option<Monitor>,
    /// Families by their English names.
    pub fonts: BTreeSet<String>,
    /// The language of the interface of the system, such as `de-DE`.
    pub language: Option<String>,
    pub time_zone: Option<String>,
}
