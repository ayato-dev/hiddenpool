//! What sites see of the computer behind a profile (04 §3), and what the generator has to know
//! about the real one (04 §4.1).
//!
//! Whatever the engine shows truthfully by itself is not stored: the graphics card, the voices
//! and the sound of this computer never pass through here.

mod device;

use std::collections::BTreeSet;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::id::HistoryId;
use crate::route::Point;

pub use device::{
    AgentProblem, Device, DeviceKind, Gpu, Model, PhoneView, device_of_agent, user_agent,
};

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
    Android,
    Ios,
}

impl OsFamily {
    /// That of the computer the program runs on.
    pub const HERE: Self = if cfg!(target_os = "macos") {
        Self::Macos
    } else {
        Self::Windows
    };

    /// `navigator.platform`: the same in all versions for years.
    #[must_use]
    pub fn platform(self) -> &'static str {
        match self {
            Self::Windows => "Win32",
            Self::Macos => "MacIntel",
            Self::Linux => "Linux x86_64",
            Self::Android => "Linux armv81",
            Self::Ios => "iPhone",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Os {
    pub family: OsFamily,
    /// As people say it: `10` or `11` of Windows, `26.2` of a Mac. Empty when nobody tells it.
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
    /// The browser asks the person, and tells this very place.
    At(Point),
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
        /// The only font families pages can find. Empty: as the engine draws them.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        fonts: Vec<String>,
    },
}

impl Machine {
    /// Everything as the engine draws it.
    pub const ALIASMODE: Self = Self::AliasMode {
        cores: None,
        memory: None,
        fonts: Vec::new(),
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
    /// `None`: this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<Device>,
    /// The words of the person; the version of the browser in them is replaced by the real one.
    /// `None`: what such a browser says by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    /// Pictures and sound that pages make come out a little different in every profile, so
    /// that nobody finds two of them by it. Only `AliasMode`: Firefox draws differently at every
    /// start by itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub noise: bool,
}

impl Identity {
    #[must_use]
    pub fn kind(&self) -> DeviceKind {
        self.device
            .as_ref()
            .map_or(DeviceKind::This, |device| device.kind)
    }

    /// The graphics card sites see on a computer with the system `here`. `None`: the real one.
    #[must_use]
    pub fn gpu(&self, here: OsFamily) -> Option<Gpu> {
        let gpu = &self.device.as_ref()?.gpu;
        let is_alias = matches!(self.machine, Machine::AliasMode { .. });
        if here != OsFamily::Macos || !is_alias || gpu.renderer.starts_with("ANGLE (") {
            return Some(gpu.clone());
        }
        // `AliasMode` for a Mac has no `WebGL` for a card with a bare name. Phones that draw
        // through ANGLE tell theirs this way.
        let Gpu { vendor, renderer } = gpu;
        Some(Gpu {
            vendor: format!("Google Inc. ({vendor})"),
            renderer: format!("ANGLE ({vendor}, {renderer}, OpenGL ES 3.2)"),
        })
    }

    /// Whether the browser can name another place than the real one on a computer with the
    /// system `here`. `AliasMode` for a Mac cannot: once allowed to answer, it would tell the
    /// real one.
    #[must_use]
    pub fn can_name_places(&self, here: OsFamily) -> bool {
        here != OsFamily::Macos || !matches!(self.machine, Machine::AliasMode { .. })
    }

    /// What sites really hear there when they ask where the person is.
    #[must_use]
    pub fn geolocation(&self, here: OsFamily) -> Geolocation {
        let geo = self.geo.as_ref().filter(|_| self.can_name_places(here));
        geo.map_or(Geolocation::Blocked, |geo| geo.geolocation)
    }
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
    /// Another device. The other changes are made to it then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<DeviceKind>,
    /// Of a phone. Its screen, graphics card, processor and memory come with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The version of the system.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    /// Not of this computer: it shows its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu: Option<Gpu>,
    /// In ten-thousandths: 12500 is 125 %.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density: Option<u16>,
    /// The charge in percent; 0: it has no battery.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battery: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cameras: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub microphones: Option<u8>,
    /// Empty: what such a browser says by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noise: Option<bool>,
}

/// The parts of an [`IdentityEdit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EditField {
    Device,
    Model,
    System,
    UserAgent,
    Gpu,
    Cores,
    Memory,
    Screen,
    Density,
    Battery,
    Cameras,
    Microphones,
    Language,
    TimeZone,
    Geolocation,
    WebRtc,
}

/// What an identity may be changed to on this computer. What is empty cannot be chosen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Choices {
    pub devices: Vec<DeviceKind>,
    pub models: Vec<Model>,
    pub systems: Vec<String>,
    pub gpus: Vec<Gpu>,
    pub densities: Vec<u16>,
    pub screens: Vec<ScreenSize>,
    pub cores: Vec<u16>,
    /// Empty for a browser that does not tell it.
    pub memory: Vec<u16>,
    pub languages: Vec<String>,
    pub time_zones: Vec<String>,
    /// A site that asks where the person is may be told another place.
    pub geolocation: bool,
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
    #[error("this browser would tell sites the real place: it may only refuse them")]
    Geolocation,
    #[error("this browser cannot switch WebRTC off")]
    WebRtc,
    #[error("this browser cannot pass for such a device")]
    Device,
    #[error("there is no such model")]
    Model,
    #[error("such a device does not have this system")]
    System,
    #[error("this computer shows its own graphics card: choose another device first")]
    Gpu,
    #[error("such a device does not have a screen like that")]
    Density,
    #[error("a battery has 1 to 100 percent, and a device has at most {MAX_INPUTS} cameras")]
    Inputs,
    #[error(transparent)]
    Agent(#[from] AgentProblem),
    #[error("the User-Agent tells of another device: choose that device first")]
    AgentDevice,
    #[error("this browser draws differently at every start by itself")]
    Noise,
}

/// Why no fingerprint could be read out of a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ReadProblem {
    #[error("there is no fingerprint in this text")]
    Nothing,
    #[error("this browser cannot pass for an iPhone")]
    Iphone,
}

/// Cameras or microphones of one device.
pub const MAX_INPUTS: u8 = 4;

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
    /// The graphics card.
    Gpu,
    /// Whether it answers to fingers as a phone does.
    Touch,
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
