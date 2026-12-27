//! A device sites see instead of this computer, and how its browser introduces itself.

use std::ops::Range;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Os, OsFamily, ScreenSize};
use crate::profile::EngineId;

/// The longest text a browser may call itself.
const LONGEST_AGENT: usize = 400;
const LONGEST_GPU: usize = 200;

/// Which device sites see.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum DeviceKind {
    /// This computer with its real graphics card: the least conspicuous one.
    #[default]
    This,
    /// Another computer with Windows.
    Windows,
    Mac,
    Linux,
    /// A phone.
    Android,
    /// Only Safari runs there. Chrome takes its name, its screen and its headers, and whoever
    /// looks deeper finds the difference.
    Iphone,
}

impl DeviceKind {
    pub const ALL: [Self; 6] = [
        Self::This,
        Self::Windows,
        Self::Mac,
        Self::Linux,
        Self::Android,
        Self::Iphone,
    ];

    #[must_use]
    pub fn is_phone(self) -> bool {
        matches!(self, Self::Android | Self::Iphone)
    }

    /// Whether a profile of this browser can pass for the device.
    #[must_use]
    pub fn fits(self, engine: &EngineId) -> bool {
        // Few people have Firefox on a phone, so there a phone would only stand out.
        !self.is_phone() || *engine == EngineId::ALIASMODE
    }

    /// The device itself, or this computer when the browser cannot pass for it.
    #[must_use]
    pub fn nearest(self, engine: &EngineId) -> Self {
        if self.fits(engine) { self } else { Self::This }
    }

    /// `None`: that of this computer.
    #[must_use]
    pub fn family(self) -> Option<OsFamily> {
        match self {
            Self::This => None,
            Self::Windows => Some(OsFamily::Windows),
            Self::Mac => Some(OsFamily::Macos),
            Self::Linux => Some(OsFamily::Linux),
            Self::Android => Some(OsFamily::Android),
            Self::Iphone => Some(OsFamily::Ios),
        }
    }
}

/// A graphics card, in the words of `WebGL`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Gpu {
    pub vendor: String,
    pub renderer: String,
}

impl Gpu {
    /// What a person calls it: `NVIDIA GeForce RTX 3060` out of the many words of the renderer.
    #[must_use]
    pub fn name(&self) -> &str {
        let renderer = self.renderer.as_str();
        let Some(inside) = renderer.strip_prefix("ANGLE (") else {
            return renderer.trim_end_matches(", or similar");
        };
        // `ANGLE (NVIDIA, Vulkan 1.4 (NVIDIA NVIDIA GeForce RTX 3060 (0x2504)), NVIDIA)`
        let card = inside.split_once(", ").map_or(inside, |(_, card)| card);
        let card = match card.split_once(" (") {
            Some((api, card)) if api.starts_with("Vulkan") => card,
            _ => card,
        };
        let card = card.strip_prefix("ANGLE Metal Renderer: ").unwrap_or(card);
        let card = card
            .strip_prefix("NVIDIA NVIDIA")
            .map_or(card, |_| &card[7..]);
        let end = [" (0x", " Direct3D", ", "]
            .iter()
            .filter_map(|mark| card.find(mark))
            .min();
        end.map_or(card, |end| &card[..end])
    }

    #[must_use]
    pub fn is_sane(&self) -> bool {
        let is_sane = |text: &str| {
            (1..=LONGEST_GPU).contains(&text.len()) && !text.chars().any(char::is_control)
        };
        is_sane(&self.vendor) && is_sane(&self.renderer)
    }
}

/// A device people can buy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Model {
    /// Of a phone with Android, what its browser tells sites: `SM-S911B`.
    pub code: String,
    /// Those of one maker, or of one family of Macs, stand together: `Samsung`, `MacBook Air`.
    pub maker: String,
    /// `Samsung Galaxy S23`.
    pub name: String,
}

/// A device that is not this computer. Its processor, memory and fonts are in
/// [`Machine`](super::Machine).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Device {
    pub kind: DeviceKind,
    /// The code of a [`Model`]. Empty for a computer: browsers do not tell it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    pub gpu: Gpu,
    /// Points of the screen in one CSS pixel, in ten-thousandths: 10000, 12500, 26250.
    pub density: u16,
    /// The charge in percent. `None`: it has no battery.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battery: Option<u8>,
    #[serde(default)]
    pub cameras: u8,
    #[serde(default)]
    pub microphones: u8,
}

impl Device {
    /// The charge of a battery on the mains. Pages see the same as on a computer without one.
    pub const FULL: u8 = 100;
}

/// How a page lies in the window when the browser passes for a phone. Chromium has no window as
/// narrow as that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhoneView {
    /// What is left for the page between the bars of the phone.
    pub page: ScreenSize,
    pub screen: ScreenSize,
    /// See [`Device::density`].
    pub density: u16,
    /// How much larger the person sees it, in percent. The page does not know.
    pub zoom: u16,
    /// How an iPhone introduces itself: what only Chrome has goes away then. `None`: any other
    /// phone, where Chrome is at home.
    pub iphone: Option<String>,
}

/// Why a browser cannot introduce itself in these words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AgentProblem {
    #[error("this is not a User-Agent")]
    Nonsense,
    /// Only Chrome has a way to pass for one.
    #[error("this browser cannot pass for an iPhone")]
    Iphone,
    #[error("another browser: it would contradict everything else a site sees")]
    OtherBrowser,
}

/// Whether the text looks like a User-Agent at all.
pub(super) fn is_agent(text: &str) -> bool {
    (20..=LONGEST_AGENT).contains(&text.len())
        && text.chars().all(|c| c == ' ' || c.is_ascii_graphic())
        && text.starts_with("Mozilla/5.0 (")
}

/// What a User-Agent tells: the device.
pub fn device_of_agent(agent: &str, engine: &EngineId) -> Result<OsFamily, AgentProblem> {
    if !is_agent(agent) {
        return Err(AgentProblem::Nonsense);
    }
    if agent.contains("iPhone") {
        // Every browser there is Safari inside, whatever it is called.
        let is_chrome = *engine == EngineId::ALIASMODE;
        let ours = is_chrome.then_some(OsFamily::Ios);
        return ours.ok_or(AgentProblem::Iphone);
    }
    let own = version_mark(engine);
    let foreign = ["Edg", "OPR/", "Vivaldi/", "YaBrowser/", "SamsungBrowser/"];
    if !agent.contains(own) || foreign.iter().any(|name| agent.contains(name)) {
        return Err(AgentProblem::OtherBrowser);
    }
    // Android calls itself Linux as well.
    let systems = [
        ("Android", OsFamily::Android),
        ("Windows NT", OsFamily::Windows),
        ("Macintosh", OsFamily::Macos),
        ("Linux", OsFamily::Linux),
    ];
    let system = systems.iter().find(|(name, _)| agent.contains(name));
    system
        .map(|(_, family)| *family)
        .ok_or(AgentProblem::Nonsense)
}

fn version_mark(engine: &EngineId) -> &'static str {
    if *engine == EngineId::ALIASMODE {
        "Chrome/"
    } else {
        "Firefox/"
    }
}

/// How the browser introduces itself. `version` is its real one: headers and scripts tell it
/// too, so `own` words get it in the place of whatever version they name.
#[must_use]
pub fn user_agent(own: Option<&str>, os: &Os, engine: &EngineId, version: &str) -> String {
    let major = version.split('.').next().unwrap_or(version);
    let is_chrome = *engine == EngineId::ALIASMODE;
    if let Some(own) = own {
        return with_version(own, engine, major);
    }
    if is_chrome {
        // The same words in every version of a system for years now.
        let (system, phone) = match os.family {
            OsFamily::Windows => ("Windows NT 10.0; Win64; x64", ""),
            OsFamily::Macos => ("Macintosh; Intel Mac OS X 10_15_7", ""),
            OsFamily::Linux => ("X11; Linux x86_64", ""),
            OsFamily::Android => ("Linux; Android 10; K", "Mobile "),
            // The version of the system has stood still since 26, that of Safari goes on.
            OsFamily::Ios => {
                return format!(
                    "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) \
                     AppleWebKit/605.1.15 (KHTML, like Gecko) Version/{} Mobile/15E148 \
                     Safari/604.1",
                    os.version
                );
            }
        };
        return format!(
            "Mozilla/5.0 ({system}) AppleWebKit/537.36 (KHTML, like Gecko) \
             Chrome/{major}.0.0.0 {phone}Safari/537.36"
        );
    }
    let system = match os.family {
        OsFamily::Windows => "Windows NT 10.0; Win64; x64",
        OsFamily::Macos => "Macintosh; Intel Mac OS X 10.15",
        OsFamily::Linux => "X11; Linux x86_64",
        OsFamily::Android | OsFamily::Ios => "Android 15; Mobile",
    };
    format!("Mozilla/5.0 ({system}; rv:{major}.0) Gecko/20100101 Firefox/{major}.0")
}

/// Puts the `major` version in the place of the one the words name. More than that no browser tells.
fn with_version(agent: &str, engine: &EngineId, major: &str) -> String {
    let rest = if *engine == EngineId::ALIASMODE {
        ".0.0.0"
    } else {
        ".0"
    };
    let mut agent = agent.to_owned();
    for mark in [version_mark(engine), "rv:"] {
        let Some(at) = agent.find(mark).map(|at| at + mark.len()) else {
            continue;
        };
        let is_of_version = |byte: &u8| byte.is_ascii_digit() || *byte == b'.';
        let length = agent[at..].bytes().take_while(is_of_version).count();
        agent.replace_range(at..at + length, &format!("{major}{rest}"));
    }
    agent
}

/// What every Chrome on Android has said for years in the place of the version and the model.
const ANY_PHONE: &str = "10; K";

/// Where words of old name a phone: `13; SM-S911B`.
fn phone_in(agent: &str) -> Option<Range<usize>> {
    const MARK: &str = "Android ";
    let start = agent.find(MARK)? + MARK.len();
    let end = start + agent[start..].find(')')?;
    (agent[start..end] != *ANY_PHONE).then_some(start..end)
}

/// The version of Android and the model in words of old: the headers beside them tell both too. The
/// model may be missing. `None`: they name no phone.
#[must_use]
pub fn phone_of_agent(agent: &str) -> Option<(&str, &str)> {
    let named = &agent[phone_in(agent)?];
    let (version, model) = named.split_once("; ").unwrap_or((named, ""));
    let version = version.split('.').next().unwrap_or(version);
    let model = model.split(" Build/").next().unwrap_or(model);
    Some((version, model))
}

/// The words as a Chrome of today says them of the same phone.
#[must_use]
pub fn without_phone(agent: &str) -> String {
    let mut agent = agent.to_owned();
    if let Some(named) = phone_in(&agent) {
        agent.replace_range(named, ANY_PHONE);
    }
    agent
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gpu(renderer: &str) -> Gpu {
        Gpu {
            vendor: "x".into(),
            renderer: renderer.into(),
        }
    }

    #[test]
    fn a_card_is_called_as_people_call_it() {
        for (renderer, name) in [
            (
                "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 (0x00002504) Direct3D11 vs_5_0 ps_5_0, D3D11)",
                "NVIDIA GeForce RTX 3060",
            ),
            (
                "ANGLE (Intel, Intel(R) UHD Graphics 630 (0x00003E92) Direct3D11 vs_5_0 ps_5_0, D3D11)",
                "Intel(R) UHD Graphics 630",
            ),
            (
                "ANGLE (NVIDIA, NVIDIA GeForce GTX 980 Direct3D11 vs_5_0 ps_5_0), or similar",
                "NVIDIA GeForce GTX 980",
            ),
            (
                "ANGLE (Apple, ANGLE Metal Renderer: Apple M3, Unspecified Version)",
                "Apple M3",
            ),
            (
                "ANGLE (NVIDIA, Vulkan 1.4.312 (NVIDIA NVIDIA GeForce RTX 3060 (0x00002504)), NVIDIA)",
                "NVIDIA GeForce RTX 3060",
            ),
            ("Mali-G715", "Mali-G715"),
            ("Apple M1, or similar", "Apple M1"),
        ] {
            assert_eq!(gpu(renderer).name(), name);
        }
    }

    #[test]
    fn a_browser_introduces_itself_with_its_real_version() {
        let phone = Os {
            family: OsFamily::Android,
            version: "15".into(),
        };
        let agent = user_agent(None, &phone, &EngineId::ALIASMODE, "159.0.8154.34");
        assert_eq!(
            agent,
            "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) \
             Chrome/159.0.0.0 Mobile Safari/537.36"
        );
        assert_eq!(
            device_of_agent(&agent, &EngineId::ALIASMODE),
            Ok(OsFamily::Android)
        );
        let own = "Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0";
        assert_eq!(
            user_agent(Some(own), &phone, &EngineId::CAMOUCAT, "159.0"),
            "Mozilla/5.0 (X11; Linux x86_64; rv:159.0) Gecko/20100101 Firefox/159.0"
        );
        // The rest of a version that has never been together with this one goes with it.
        let own = agent.replace("159.0.0.0", "112.0.5615.135");
        let told = user_agent(Some(&own), &phone, &EngineId::ALIASMODE, "159.0.8154.34");
        assert_eq!(told, agent);
    }

    #[test]
    fn words_of_old_name_a_phone() {
        let usual = "Mozilla/5.0 (Linux; Android 10; K) Chrome/112.0.0.0 Mobile Safari/537.36";
        assert_eq!(phone_of_agent(usual), None);
        assert_eq!(without_phone(usual), usual);
        for (words, version, model) in [
            ("13; SM-S911B", "13", "SM-S911B"),
            (
                "8.1.0; Redmi Note 5 Build/OPM1.171019.011",
                "8",
                "Redmi Note 5",
            ),
            ("13", "13", ""),
        ] {
            let own = usual.replace(ANY_PHONE, words);
            assert_eq!(phone_of_agent(&own), Some((version, model)));
            assert_eq!(without_phone(&own), usual);
        }
        let computer = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/112.0.0.0";
        assert_eq!(phone_of_agent(computer), None);
    }

    #[test]
    fn words_that_would_give_the_browser_away_are_refused() {
        let chrome = &EngineId::ALIASMODE;
        let asked = |agent: &str| device_of_agent(agent, chrome).unwrap_err();
        assert_eq!(asked("Chrome"), AgentProblem::Nonsense);
        let iphone = Os {
            family: OsFamily::Ios,
            version: "26.2".into(),
        };
        let iphone = user_agent(None, &iphone, chrome, "159.0");
        assert!(iphone.contains("Version/26.2 Mobile") && !iphone.contains("Chrome"));
        assert_eq!(device_of_agent(&iphone, chrome), Ok(OsFamily::Ios));
        let fox = device_of_agent(&iphone, &EngineId::CAMOUCAT);
        assert_eq!(fox, Err(AgentProblem::Iphone));
        assert_eq!(
            asked("Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0"),
            AgentProblem::OtherBrowser
        );
    }
}
