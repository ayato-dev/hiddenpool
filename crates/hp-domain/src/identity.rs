//! What sites see of the computer behind a profile (04 §3), and what the generator has to know
//! about the real one (04 §4.1).
//!
//! Whatever the engine shows truthfully by itself is not stored: the graphics card, the voices
//! and the sound of this computer never pass through here.

mod device;
mod parts;

use std::collections::BTreeSet;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};
use uuid::Uuid;

use crate::id::HistoryId;
use crate::profile::EngineId;
use crate::route::Point;

pub use device::{
    AgentProblem, Device, DeviceKind, Gpu, Model, PhoneView, device_of_agent, phone_of_agent,
    user_agent, without_phone,
};
pub use parts::{DeviceParts, Preset};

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
    Blocked,
    /// The browser asks the person, and tells the place the profile goes online from. So does every
    /// browser that nobody has set up otherwise.
    #[default]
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

impl Geo {
    /// Whether nothing of it can be more than a language and a time zone. They go into the command
    /// line of a browser, next to what keeps it on its proxy.
    fn is_sane(&self) -> bool {
        const LONGEST: usize = 64;
        const MOST_LANGUAGES: usize = 32;
        let is_name = |text: &str, marks: &[u8]| {
            let is_good = |byte: u8| byte.is_ascii_alphanumeric() || marks.contains(&byte);
            (1..=LONGEST).contains(&text.len()) && text.bytes().all(is_good)
        };
        (1..=MOST_LANGUAGES).contains(&self.languages.len())
            && self.languages.iter().all(|tag| is_name(tag, b"-_"))
            && is_name(&self.time_zone, b"/_+-")
    }
}

/// A place that makes no sense is as good as none: the next start looks where the profile goes
/// online from.
fn sane_place<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Geo>, D::Error> {
    let geo = Option::<Geo>::deserialize(from)?;
    Ok(geo.filter(Geo::is_sane))
}

/// So are words that are no User-Agent: every request of the browser carries them.
fn sane_agent<'de, D: Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    let agent = Option::<String>::deserialize(from)?;
    Ok(agent.filter(|agent| device::is_agent(agent)))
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
    AliasMode {
        /// `None`: as many as this computer has.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cores: Option<u16>,
        /// In gigabytes. `None`: as much as this computer has.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        memory: Option<u16>,
        /// The only font families pages can find. Empty for a profile of this computer from version
        /// 0.2.2 or older: the engine draws all of it from the seed but for what is told here.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        fonts: Vec<String>,
    },
}

impl Machine {
    /// Everything as the engine draws it from the seed.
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
    #[serde(default, deserialize_with = "sane_place")]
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
    #[serde(
        default,
        deserialize_with = "sane_agent",
        skip_serializing_if = "Option::is_none"
    )]
    pub user_agent: Option<String>,
    /// Pictures and sound that pages make come out a little different in every profile, so
    /// that nobody finds two of them by it. Only `AliasMode`: Firefox draws differently at every
    /// start by itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub noise: bool,
}

impl Identity {
    /// The only browser that understands it.
    #[must_use]
    pub fn engine(&self) -> EngineId {
        match self.machine {
            Machine::Camoucat { .. } => EngineId::CAMOUCAT,
            Machine::AliasMode { .. } => EngineId::ALIASMODE,
        }
    }

    #[must_use]
    pub fn kind(&self) -> DeviceKind {
        self.device
            .as_ref()
            .map_or(DeviceKind::This, |device| device.kind)
    }

    /// Whether `AliasMode` draws the machine around the graphics card of this computer from the seed. It
    /// did so up to version 0.2.2, and sites that know such a profile go on seeing the same one.
    #[must_use]
    pub fn is_drawn(&self) -> bool {
        let is_told = self.device.is_some() || self.user_agent.is_some();
        !is_told && matches!(&self.machine, Machine::AliasMode { fonts, .. } if fonts.is_empty())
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
    #[serde(flatten)]
    pub parts: DeviceParts,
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

impl From<DeviceParts> for IdentityEdit {
    fn from(parts: DeviceParts) -> Self {
        Self {
            parts,
            ..Self::default()
        }
    }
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

/// What an identity may be changed to on this computer: values that go with the others it has. What
/// is empty cannot be chosen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Choices {
    pub devices: Vec<DeviceKind>,
    pub models: Vec<Model>,
    pub systems: Vec<String>,
    /// Those sold with the present processor.
    pub gpus: Vec<Gpu>,
    /// Those sold with others: the processor changes together with the card.
    pub other_gpus: Vec<Gpu>,
    pub densities: Vec<u16>,
    pub screens: Vec<ScreenSize>,
    /// The real one, in CSS pixels. A window that fills it is larger than a smaller screen, and sites
    /// see both.
    pub monitor: Option<ScreenSize>,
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
    #[error("the preset is for another browser")]
    Browser,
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
    /// What it passed for, for whoever chooses among them. `None`: this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<Device>,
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
    /// What the bars of the system leave of the screen.
    Available,
    /// The points of the screen in one CSS pixel.
    Density,
    Battery,
    /// The headers of a page tell the same scale as the page itself.
    Headers,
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

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    const AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) Chrome/159.0.0.0 Safari/537.36";

    fn read(languages: &[&str], time_zone: &str, agent: &str) -> Identity {
        let identity: Value = json!({
            "seed": "07070707070707070707070707070707", "data_version": "test", "created_at": 0,
            "os": { "family": "linux", "version": "" }, "screen": null,
            "geo": {
                "languages": languages, "time_zone": time_zone, "geolocation": "blocked"
            },
            "machine": { "engine": "aliasmode" }, "user_agent": agent,
        });
        serde_json::from_value(identity).unwrap()
    }

    #[test]
    fn a_place_out_of_a_file_is_a_place_or_nothing() {
        for zone in ["Europe/Berlin", "America/Port-au-Prince", "Etc/GMT+5"] {
            assert!(read(&["de-DE", "de"], zone, AGENT).geo.is_some(), "{zone}");
        }
        let long = "a".repeat(65);
        for (language, zone) in [
            ("de", "Europe/Berlin\0"),
            ("de", "Europe/Berlin\" --no-proxy-server"),
            ("de", ""),
            ("de", long.as_str()),
            ("de\0", "Europe/Berlin"),
            ("de,en --lang=x", "Europe/Berlin"),
        ] {
            let identity = read(&[language], zone, AGENT);
            assert_eq!(identity.geo, None, "{language:?} {zone:?}");
        }
        assert_eq!(read(&[], "Europe/Berlin", AGENT).geo, None);
    }

    #[test]
    fn a_browser_keeps_its_own_words_when_others_make_no_sense() {
        let agent = |agent: &str| read(&["de"], "Europe/Berlin", agent).user_agent;
        assert_eq!(agent(AGENT).as_deref(), Some(AGENT));
        assert_eq!(agent(&format!("{AGENT}\r\nX-Any: 1")), None);
        assert_eq!(agent(""), None);
    }
}
