//! Devices put together by hand and put aside under a name (04 §10.2).

use hp_domain::command::fingerprints::{DeviceBuild, DeviceBuildOutput, PresetApply, PresetCreate};
use hp_domain::command::profiles::Changed;
use hp_domain::identity::{DeviceParts, EditProblem, Preset, ReplaceReason};
use hp_domain::profile::EngineId;
use hp_domain::{PresetId, ProfileId};

use super::ProfilesService;
use crate::error::CoreError;

impl ProfilesService {
    /// Takes a device one step further.
    pub async fn build_device(&self, request: DeviceBuild) -> Result<DeviceBuildOutput, CoreError> {
        let DeviceBuild {
            engine,
            so_far,
            change,
        } = request;
        let computer = self.read_computer().await?;
        let identity = hp_fingerprint::built(&engine, &so_far, &change, &computer)?;
        Ok(DeviceBuildOutput {
            parts: identity.parts(),
            choices: hp_fingerprint::choices(&identity, &computer),
            identity,
        })
    }

    pub async fn create_preset(&self, request: PresetCreate) -> Result<Preset, CoreError> {
        let PresetCreate {
            name,
            profile_id,
            engine,
            parts,
        } = request;
        let (engine, parts) = match (profile_id, engine) {
            (Some(id), _) => self.device_of(id, parts).await?,
            (None, Some(engine)) => {
                let computer = self.read_computer().await?;
                let blank = DeviceParts {
                    device: parts.device,
                    ..DeviceParts::default()
                };
                let device = hp_fingerprint::built(&engine, &blank, &parts, &computer)?;
                (engine, device.parts())
            }
            (None, None) => {
                return Err(CoreError::Invalid {
                    field: "engine",
                    reason: "engine_unknown",
                });
            }
        };
        let preset = Preset {
            id: PresetId::new(),
            name,
            engine,
            parts,
        };
        Ok(self.store.presets().add(preset).await?)
    }

    /// The browser and the device of a profile, with `changes` to it.
    async fn device_of(
        &self,
        id: ProfileId,
        changes: DeviceParts,
    ) -> Result<(EngineId, DeviceParts), CoreError> {
        let (identity, _) = self.store.identities().get(id).await?;
        let engine = self.store.profiles().get(id).await?.engine;
        let computer = self.read_computer().await?;
        let device = hp_fingerprint::edited(&identity, &changes.into(), &computer)?;
        Ok((engine, device.parts()))
    }

    /// The preset, if it is for this browser.
    pub(super) async fn preset_for(
        &self,
        id: PresetId,
        engine: &EngineId,
    ) -> Result<Preset, CoreError> {
        let preset = self.store.presets().get(id).await?;
        if preset.engine != *engine {
            return Err(EditProblem::Browser.into());
        }
        Ok(preset)
    }

    pub async fn apply_preset(&self, request: PresetApply) -> Result<Changed, CoreError> {
        let preset = self.store.presets().get(request.preset_id).await?;
        let computer = self.read_computer().await?;
        let mut identities = Vec::with_capacity(request.profile_ids.len());
        for id in request.profile_ids {
            if self.store.profiles().get(id).await?.engine != preset.engine {
                return Err(EditProblem::Browser.into());
            }
            let (old, _) = self.store.identities().get(id).await?;
            let new = hp_fingerprint::taken_over(&preset.parts, &old, &computer);
            identities.push((id, new));
        }
        let rows = self.store.identities();
        let count = rows.replace_all(identities, ReplaceReason::Edit).await?;
        Ok(Changed { count })
    }
}
