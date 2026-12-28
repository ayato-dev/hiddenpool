//! A device in its parts: what a person changes in a fingerprint, puts together by hand, or puts
//! aside for other profiles.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{DeviceKind, Gpu, Identity, Machine, ScreenSize};
use crate::id::PresetId;
use crate::profile::{EngineId, PresetName};

/// The device of a fingerprint without the profile: neither its seed nor its place, its calls and
/// its proxy. The fonts follow from the system. A missing part stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceParts {
    /// Another device. The other parts are changed in it then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<DeviceKind>,
    /// The code of a ready device from `device_models`. Its system, graphics card, processor,
    /// memory and screen come with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The version of the system.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    /// Not of this computer: it shows its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu: Option<Gpu>,
    /// Logical ones. 0: as many as this computer has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cores: Option<u16>,
    /// In gigabytes. 0: as much as this computer has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<u16>,
    /// As pages see it: 1920 by 1080 at 125 % is 1536 by 864.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<ScreenSize>,
    /// The scale in ten-thousandths: 12500 is 125 %.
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
    /// Pictures and sound that pages make come out a little different in every profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noise: Option<bool>,
}

/// A device the person has put aside, to give it to profiles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Preset {
    pub id: PresetId,
    pub name: PresetName,
    /// The browser it is for: each of them has words of its own for the same graphics card.
    pub engine: EngineId,
    pub parts: DeviceParts,
}

impl Identity {
    /// Every part of its device, so that another fingerprint of the same browser becomes the same
    /// device with them.
    #[must_use]
    pub fn parts(&self) -> DeviceParts {
        let is_alias = matches!(self.machine, Machine::AliasMode { .. });
        let (cores, memory) = match self.machine {
            Machine::Camoucat { cores, .. } => (Some(cores), None),
            // As this computer, the browser decides about what is not told.
            Machine::AliasMode { cores, memory, .. } => {
                let unless_told = self.device.is_none().then_some(0);
                (cores.or(unless_told), memory.or(unless_told))
            }
        };
        let parts = DeviceParts {
            device: Some(self.kind()),
            cores,
            memory,
            screen: self.screen,
            user_agent: Some(self.user_agent.clone().unwrap_or_default()),
            // Firefox has neither a scale of its own nor this noise.
            noise: is_alias.then_some(self.noise),
            ..DeviceParts::default()
        };
        let Some(device) = &self.device else {
            return parts;
        };
        let told = |text: &String| Some(text.clone()).filter(|text| !text.is_empty());
        DeviceParts {
            model: told(&device.model),
            system: told(&self.os.version),
            gpu: Some(device.gpu.clone()),
            density: is_alias.then_some(device.density),
            battery: Some(device.battery.unwrap_or(0)),
            cameras: Some(device.cameras),
            microphones: Some(device.microphones),
            ..parts
        }
    }
}
