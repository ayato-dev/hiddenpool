//! What sites see of the computer behind a profile (04 §3), and what the generator has to know
//! about the real one (04 §4.1).
//!
//! Whatever the engine shows truthfully by itself is not stored: the graphics card, the voices
//! and the sound of this computer never pass through here.

use std::collections::BTreeSet;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::id::HistoryId;

/// The version of the JSON of [`Identity`].
pub const IDENTITY_SCHEMA: u32 = 1;
/// Replaced identities a profile can go back to.
pub const MAX_HISTORY: u32 = 5;

/// Everything about an identity that is drawn by chance follows from its seed. `AliasMode` gets
/// the same 32 hexadecimal digits. Never written to the log.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct IdentitySeed(
    #[serde(with = "uuid::serde::simple")]
    #[schemars(with = "String")]
    Uuid,
);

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum OsFamily {
    Windows,
    Macos,
    Linux,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Os {
    pub family: OsFamily,
    /// As people say it: `10` or `11` of Windows.
    pub version: String,
}

/// In CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ScreenSize {
    pub width: u32,
    pub height: u32,
}

/// What a site hears when it asks where the person is. Never the real place.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Geolocation {
    /// Sites are refused without a question.
    #[default]
    Blocked,
    /// The browser asks the person, and tells the place the profile goes online from.
    Exit,
}

/// How sites may talk to other computers past their own server.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum WebRtc {
    /// As the proxy allows: datagrams when it carries them.
    #[default]
    Auto,
    /// Connections only, even when the proxy carries datagrams.
    Connections,
    /// Not at all. Only Camoucat can do it, and few browsers are like that.
    Off,
}

/// What must agree with the place a profile goes online from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Geo {
    /// BCP 47 tags, the preferred one first; never empty.
    pub languages: Vec<String>,
    /// An IANA name such as `Europe/Berlin`.
    pub time_zone: String,
    pub geolocation: Geolocation,
}

/// What only one of the engines understands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "engine", rename_all = "lowercase")]
pub enum Machine {
    Camoucat {
        cores: u16,
        /// The only font families pages can find. Empty for a system whose fonts are not known.
        fonts: Vec<String>,
    },
    /// The engine derives its machine from the seed by itself, except for what is told here.
    AliasMode {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cores: Option<u16>,
        /// In gigabytes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        memory: Option<u16>,
    },
}

impl Machine {
    /// Everything as the engine draws it.
    pub const ALIASMODE: Self = Self::AliasMode {
        cores: None,
        memory: None,
    };
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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
    /// The person has chosen the language or the time zone. A start does not change them
    /// without a question.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_own_place: bool,
    #[serde(default)]
    pub webrtc: WebRtc,
    pub machine: Machine,
}

/// Changes to an identity by hand; a missing one stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IdentityEdit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<ScreenSize>,
    /// 0: as the browser decides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cores: Option<u16>,
    /// 0: as the browser decides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<u16>,
    /// The main language: `de-DE`. The rest of the list follows from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    /// `false`: the language and the time zone follow the proxy again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_own_place: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geolocation: Option<Geolocation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webrtc: Option<WebRtc>,
}

/// What an identity may be changed to on this computer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Choices {
    pub screens: Vec<ScreenSize>,
    pub cores: Vec<u16>,
    /// Empty for a browser that does not tell it.
    pub memory: Vec<u16>,
    pub languages: Vec<String>,
    pub time_zones: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EditProblem {
    #[error("the screen does not fit the monitor")]
    Screen,
    #[error("this computer does not have so many cores")]
    Cores,
    #[error("this browser does not tell so much memory")]
    Memory,
    #[error("there is no such language")]
    Language,
    #[error("there is no such time zone")]
    TimeZone,
    #[error("this browser cannot switch WebRTC off")]
    WebRtc,
}

/// What a fingerprint promises and the computer does not have any more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum ComputerChange {
    Cores {
        own: u16,
        real: u16,
    },
    /// In gigabytes.
    Memory {
        own: u16,
        real: u16,
    },
    Screen {
        own: ScreenSize,
        real: ScreenSize,
    },
    System {
        own: Os,
        real: Os,
    },
}

/// Why an identity was replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReplaceReason {
    Regenerate,
    /// An older identity came back in its place.
    Restore,
    /// The languages and the time zone follow the place of the proxy.
    Fit,
    /// Changed by hand.
    Edit,
    /// The computer has less than the fingerprint has promised.
    Computer,
}

/// A replaced identity the profile can go back to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReplacedIdentity {
    pub id: HistoryId,
    pub reason: ReplaceReason,
    pub replaced_at: i64,
}

/// One thing a page finds out about the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Aspect {
    Browser,
    System,
    Cores,
    Memory,
    Screen,
    Language,
    TimeZone,
    Location,
    /// A frame inside the page tells the same as the page.
    Frame,
    /// A script beside the page tells the same as the page.
    Worker,
    /// The addresses a call shows.
    Calls,
    /// Whether the browser admits that a program drives it.
    Driven,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Outcome {
    Fine,
    Wrong {
        expected: String,
        actual: String,
    },
    /// The page could not find it out.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Finding {
    pub aspect: Aspect,
    #[serde(flatten)]
    pub outcome: Outcome,
}

/// What a page saw when the fingerprint checked itself (04 §11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SelfCheck {
    pub checked_at: i64,
    pub findings: Vec<Finding>,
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
    /// In gigabytes, rounded.
    pub memory_gb: Option<u16>,
    pub monitor: Option<Monitor>,
    /// Families by their English names.
    pub fonts: BTreeSet<String>,
    /// The language of the interface of the system, such as `de-DE`.
    pub language: Option<String>,
    pub time_zone: Option<String>,
}
