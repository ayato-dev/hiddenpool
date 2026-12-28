//! Changing a fingerprint by hand (04 §10.2), and what no longer fits after the computer has
//! changed (04 §4.3).

use std::sync::LazyLock;

use hp_domain::identity::{
    Computer, ComputerChange, Device, DeviceKind, DeviceParts, EditProblem, Geo, Geolocation,
    Identity, IdentityEdit, IdentitySeed, MAX_INPUTS, Machine, Os, OsFamily, ScreenSize, WebRtc,
    device_of_agent, phone_of_agent,
};
use hp_domain::profile::EngineId;
use icu_locale::LanguageIdentifier;
use tzf_rs::DefaultFinder;

use crate::offer::{choices, fitting_memory, known_phone, limits};
use crate::place::is_same_zone;
use crate::settle::settle;
use crate::{Draw, devices, fonts, languages, stock_fonts};

/// Every time zone there is, in the order of the alphabet.
pub(crate) static TIME_ZONES: LazyLock<Vec<String>> = LazyLock::new(|| {
    let mut time_zones: Vec<String> = DefaultFinder::new()
        .timezonenames()
        .into_iter()
        .filter(|name| !name.starts_with("Etc/"))
        .map(str::to_owned)
        .collect();
    time_zones.sort_unstable();
    time_zones.dedup();
    time_zones
});

pub(crate) fn is_time_zone(name: &str) -> bool {
    TIME_ZONES.iter().any(|zone| is_same_zone(zone, name))
}

/// `None`: the browser decides.
pub(crate) fn cores_of(identity: &Identity) -> Option<u16> {
    match identity.machine {
        Machine::Camoucat { cores, .. } => Some(cores),
        Machine::AliasMode { cores, .. } => cores,
    }
}

/// A device without a profile, put together step by step. The same steps give the same device. What
/// there is `so_far` may come from a stronger computer; this one goes on from what it can show of it.
pub fn built(
    engine: &EngineId,
    so_far: &DeviceParts,
    change: &DeviceParts,
    computer: &Computer,
) -> Result<Identity, EditProblem> {
    let kind = so_far.device.unwrap_or_default();
    if !kind.fits(engine) {
        return Err(EditProblem::Device);
    }
    let nobody = IdentitySeed::from_bytes([0; 16]);
    let blank = crate::generate(engine, kind, computer, nobody, 0);
    let begun = crate::taken_over(so_far, &blank, computer);
    edited(&begun, &change.clone().into(), computer)
}

/// The identity with the changes, if they fit this computer. The parts of the device they do not name
/// move to the nearest that go with those they do.
pub fn edited(
    identity: &Identity,
    edit: &IdentityEdit,
    computer: &Computer,
) -> Result<Identity, EditProblem> {
    let mut new = covered(identity.clone(), computer, false);
    let engine = identity.engine();
    let parts = &edit.parts;
    if let Some(kind) = parts.device {
        if !kind.fits(&engine) {
            return Err(EditProblem::Device);
        }
        // The same device again is no change; another one of its kind takes another seed.
        if kind != identity.kind() {
            crate::become_device(&mut new, &engine, kind, computer);
        }
    }
    if let Some(code) = &parts.model {
        let mut draw = Draw::new(&new.seed, code);
        let drawn = devices::model(new.kind(), code, &engine, computer, &mut draw);
        crate::take_drawn(&mut new, drawn.ok_or(EditProblem::Model)?, computer);
    }
    let whole = new.clone();
    edit_outside(&mut new, parts, computer)?;
    if let Some(version) = &parts.system {
        let device = new.device.as_ref().ok_or(EditProblem::System)?;
        if !devices::systems(device, &engine, computer).contains(version) {
            return Err(EditProblem::System);
        }
        take_version(&mut new, version, computer);
    }
    // Those of the phone it was are not its own.
    let agent = new.user_agent.take();
    new.user_agent = agent.filter(|agent| !names_another(agent, &new));
    let limits = limits(&new, computer);
    if let Some(screen) = parts.screen {
        if !limits.screens.contains(&screen) && !is_likely(screen, &new, computer) {
            return Err(EditProblem::Screen);
        }
        new.screen = Some(screen);
    }
    if let Some(wanted) = parts.cores {
        if wanted != 0 && !limits.cores.contains(&wanted) {
            return Err(EditProblem::Cores);
        }
        // It has something that would draw them instead only as this computer.
        let is_told = new.device.is_some();
        match &mut new.machine {
            Machine::Camoucat { cores, .. } if wanted != 0 => *cores = wanted,
            Machine::AliasMode { cores, .. } if wanted != 0 || !is_told => {
                *cores = (wanted != 0).then_some(wanted);
            }
            _ => return Err(EditProblem::Cores),
        }
    }
    if let Some(wanted) = parts.memory {
        let is_told = new.device.is_some();
        let Machine::AliasMode { memory, .. } = &mut new.machine else {
            return Err(EditProblem::Memory);
        };
        let is_known = if wanted == 0 {
            !is_told
        } else {
            limits.memory.contains(&wanted)
        };
        if !is_known {
            return Err(EditProblem::Memory);
        }
        *memory = (wanted != 0).then_some(wanted);
    }
    if let Some(webrtc) = edit.webrtc {
        if webrtc == WebRtc::Off && matches!(new.machine, Machine::AliasMode { .. }) {
            return Err(EditProblem::WebRtc);
        }
        new.webrtc = webrtc;
    }
    if let Some(noise) = parts.noise {
        // Firefox draws differently at every start by itself.
        if matches!(new.machine, Machine::Camoucat { .. }) {
            return Err(EditProblem::Noise);
        }
        new.noise = noise;
    }
    if let Some(agent) = parts.user_agent.as_deref().map(str::trim) {
        if agent.is_empty() {
            new.user_agent = None;
        } else {
            if device_of_agent(agent, &engine)? != new.os.family || names_another(agent, &new) {
                return Err(EditProblem::AgentDevice);
            }
            new.user_agent = Some(agent.to_owned());
        }
    }
    edit_place(&mut new, edit, computer)?;
    settle(&mut new, parts, &whole, computer);
    // With another card or processor it is not that model any more.
    let cores = cores_of(&new);
    if let Some(device) = &mut new.device
        && !device.kind.is_phone()
        && !devices::is_ready(device, cores, &engine, computer)
    {
        device.model.clear();
    }
    Ok(covered(new, computer, false))
}

/// A profile of this computer from version 0.2.2 or older with the whole of it told to the browser, if
/// sites do not know the machine the engine draws around it instead: it `is_new`, or has words of the
/// person. With those the engine drew nothing, and pages found all fonts that are installed.
#[must_use]
pub fn covered(mut identity: Identity, computer: &Computer, is_new: bool) -> Identity {
    let is_told = identity.device.is_none() && (is_new || identity.user_agent.is_some());
    if let Machine::AliasMode { fonts, .. } = &mut identity.machine
        && is_told
        && fonts.is_empty()
    {
        *fonts = stock_fonts(&computer.os, &computer.fonts);
    }
    identity
}

/// Another version of the system.
pub(crate) fn take_version(new: &mut Identity, version: &str, computer: &Computer) {
    version.clone_into(&mut new.os.version);
    let (kind, engine) = (new.kind(), new.engine());
    if kind == DeviceKind::Windows {
        // Another version of Windows comes with other fonts.
        let (Machine::Camoucat { fonts, .. } | Machine::AliasMode { fonts, .. }) = &mut new.machine;
        *fonts = fonts::device_fonts(kind, version, &engine, computer);
    }
}

/// Whether the words name another phone, or another version of its system. The headers beside them
/// tell those of the identity.
pub(crate) fn names_another(agent: &str, identity: &Identity) -> bool {
    let model = identity.device.as_ref().map(|device| device.model.as_str());
    phone_of_agent(agent).is_some_and(|(version, named)| {
        let is_named = named.is_empty() || Some(named) == model;
        version != identity.os.version || !is_named
    })
}

/// What only a device that is not this computer has.
fn edit_outside(
    new: &mut Identity,
    parts: &DeviceParts,
    computer: &Computer,
) -> Result<(), EditProblem> {
    let engine = new.engine();
    let Some(device) = &mut new.device else {
        // This computer shows its own.
        let has_inputs = [parts.battery, parts.cameras, parts.microphones];
        return match parts {
            DeviceParts { gpu: Some(_), .. } => Err(EditProblem::Gpu),
            DeviceParts {
                density: Some(_), ..
            } => Err(EditProblem::Density),
            _ if has_inputs.iter().any(Option::is_some) => Err(EditProblem::Inputs),
            _ => Ok(()),
        };
    };
    let phone = known_phone(device, computer);
    if let Some(gpu) = &parts.gpu {
        let own = |phone| devices::ready_gpu(phone, device.kind, &engine, computer);
        let own = phone.and_then(own);
        if !gpu.is_sane() || own.is_some_and(|own| own != *gpu) {
            return Err(EditProblem::Gpu);
        }
        device.gpu.clone_from(gpu);
    }
    if let Some(density) = parts.density {
        let is_told = matches!(new.machine, Machine::AliasMode { .. });
        let is_likely = phone.map_or((10_000..=40_000).contains(&density), |phone| {
            phone.shown.density == density
        });
        if !is_told || !is_likely {
            return Err(EditProblem::Density);
        }
        device.density = density;
    }
    for (count, own) in [
        (parts.cameras, &mut device.cameras),
        (parts.microphones, &mut device.microphones),
    ] {
        *own = match count {
            Some(count) if count > MAX_INPUTS => return Err(EditProblem::Inputs),
            count => count.unwrap_or(*own),
        };
    }
    if let Some(charge) = parts.battery {
        if charge > Device::FULL {
            return Err(EditProblem::Inputs);
        }
        device.battery = (charge != 0).then_some(charge);
    }
    Ok(())
}

/// A screen that is not in the list may still be somebody's, unless it is known whose.
fn is_likely(screen: ScreenSize, identity: &Identity, computer: &Computer) -> bool {
    if identity.kind().is_phone() {
        let device = identity.device.as_ref();
        let is_known = device.is_some_and(|device| known_phone(device, computer).is_some());
        let is_of_phones =
            (320..=480).contains(&screen.width) && (560..=1100).contains(&screen.height);
        return !is_known && is_of_phones;
    }
    let fits = devices::is_within(screen, computer);
    fits && (1024..=7680).contains(&screen.width) && (600..=4320).contains(&screen.height)
}

fn edit_place(
    new: &mut Identity,
    edit: &IdentityEdit,
    computer: &Computer,
) -> Result<(), EditProblem> {
    if edit.language.is_some() || edit.time_zone.is_some() {
        new.has_own_place = true;
    }
    // The next start fits it to the place of the proxy again.
    if let Some(own) = edit.has_own_place {
        new.has_own_place = own;
    }
    if edit.language.is_none() && edit.time_zone.is_none() && edit.geolocation.is_none() {
        return Ok(());
    }
    let mut geo = match new.geo.take() {
        Some(geo) => geo,
        None => Geo {
            languages: languages(
                computer.language.as_deref().unwrap_or("en-US"),
                &new.engine(),
            ),
            time_zone: computer
                .time_zone
                .clone()
                .unwrap_or_else(|| "UTC".to_owned()),
            geolocation: Geolocation::default(),
        },
    };
    if let Some(language) = &edit.language {
        // Any language may be written, not only those in the list.
        let known = language.parse::<LanguageIdentifier>();
        if language.len() > 20 || known.map_or(true, |id| id.language.is_unknown()) {
            return Err(EditProblem::Language);
        }
        geo.languages = languages(language, &new.engine());
    }
    if let Some(zone) = &edit.time_zone {
        if !is_time_zone(zone) {
            return Err(EditProblem::TimeZone);
        }
        geo.time_zone.clone_from(zone);
    }
    if let Some(geolocation) = edit.geolocation {
        if geolocation != Geolocation::Blocked && !new.can_name_places(computer.os.family) {
            return Err(EditProblem::Geolocation);
        }
        geo.geolocation = geolocation;
    }
    new.geo = Some(geo);
    Ok(())
}

/// What the fingerprint promises and this computer does not have any more.
#[must_use]
pub fn outgrown(identity: &Identity, computer: &Computer) -> Vec<ComputerChange> {
    if shows_another_computer(identity, computer) {
        return vec![ComputerChange::System {
            own: identity.os.clone(),
            real: computer.os.clone(),
        }];
    }
    let mut changes = Vec::new();
    // Sites measure how many of them really work.
    if let Some(own) = cores_of(identity).filter(|own| *own > computer.cores) {
        let real = computer.cores;
        changes.push(ComputerChange::Cores { own, real });
    }
    // A phone has little else in common with a computer.
    if identity.kind().is_phone() {
        return changes;
    }
    if let (
        Machine::AliasMode {
            memory: Some(own), ..
        },
        Some(real),
    ) = (&identity.machine, computer.memory_gb)
        && fitting_memory(identity.kind(), computer)
            .last()
            .is_none_or(|most| own > most)
    {
        changes.push(ComputerChange::Memory { own: *own, real });
    }
    let monitor = computer.monitor.map(hp_domain::identity::Monitor::css_size);
    if let (Some(own), Some(real)) = (identity.screen, monitor)
        && (own.width > real.width || own.height > real.height)
    {
        changes.push(ComputerChange::Screen { own, real });
    }
    // Versions of macOS come often and change nothing sites see.
    let is_known = |os: &Os| os.family == OsFamily::Windows && !os.version.is_empty();
    let is_this = identity.device.is_none();
    if is_this && identity.os != computer.os && is_known(&computer.os) {
        changes.push(ComputerChange::System {
            own: identity.os.clone(),
            real: computer.os.clone(),
        });
    }
    changes
}

/// A profile that shows its computer as it is came from one with another system.
fn shows_another_computer(identity: &Identity, computer: &Computer) -> bool {
    identity.device.is_none() && identity.os.family != computer.os.family
}

/// The same fingerprint within what this computer has: the most of everything that goes with the
/// rest, as if a person had chosen it.
#[must_use]
pub fn grown_into(identity: &Identity, computer: &Computer) -> Identity {
    let mut new = identity.clone();
    if shows_another_computer(identity, computer) {
        crate::become_device(&mut new, &identity.engine(), DeviceKind::This, computer);
        return new;
    }
    for change in outgrown(identity, computer) {
        let offered = choices(&new, computer);
        let mut parts = DeviceParts::default();
        match change {
            ComputerChange::Cores { .. } => parts.cores = offered.cores.into_iter().max(),
            // Without any that fits, the browser decides.
            ComputerChange::Memory { .. } => {
                parts.memory = Some(offered.memory.into_iter().max().unwrap_or_default());
            }
            ComputerChange::Screen { .. } => parts.screen = offered.screens.last().copied(),
            ComputerChange::System { real, .. } => {
                // Another version of Windows comes with other fonts.
                let (Machine::Camoucat { fonts, .. } | Machine::AliasMode { fonts, .. }) =
                    &mut new.machine;
                *fonts = stock_fonts(&real, &computer.fonts);
                new.os = real;
                continue;
            }
        }
        // What is offered is never refused.
        new = edited(&new, &parts.into(), computer).unwrap_or(new);
    }
    new
}

#[cfg(test)]
mod tests {
    use hp_domain::identity::{IdentitySeed, Monitor};
    use hp_domain::profile::EngineId;

    use super::*;

    fn computer(cores: u16, width: u32, height: u32) -> Computer {
        Computer {
            os: Os {
                family: OsFamily::Windows,
                version: "11".into(),
            },
            cores,
            memory_gb: Some(16),
            monitor: Some(Monitor {
                width,
                height,
                scale_percent: 100,
            }),
            fonts: ["Arial", "Segoe UI"].map(String::from).into(),
            language: Some("de-DE".into()),
            time_zone: Some("Europe/Berlin".into()),
        }
    }

    fn identity(engine: &EngineId, computer: &Computer) -> Identity {
        let seed = IdentitySeed::from_bytes([7; 16]);
        crate::generate(engine, DeviceKind::This, computer, seed, 0)
    }

    #[test]
    fn only_what_fits_the_computer_is_offered_and_taken() {
        let computer = computer(12, 1920, 1080);
        let alias = identity(&EngineId::ALIASMODE, &computer);
        let offered = choices(&alias, &computer);
        assert_eq!(offered.cores, [4, 6, 8, 12]);
        assert_eq!(offered.memory, [2, 4, 8]);
        assert!(offered.time_zones.iter().any(|zone| zone == "Asia/Tokyo"));
        let largest = offered.screens.last().unwrap();
        assert_eq!((largest.width, largest.height), (1920, 1080));

        let parts = DeviceParts {
            cores: Some(8),
            memory: Some(4),
            screen: Some(ScreenSize {
                width: 1366,
                height: 768,
            }),
            ..DeviceParts::default()
        };
        let new = edited(&alias, &parts.clone().into(), &computer).unwrap();
        let machine = Machine::AliasMode {
            cores: Some(8),
            memory: Some(4),
            fonts: stock_fonts(&computer.os, &computer.fonts),
        };
        assert_eq!((new.machine, new.screen), (machine, parts.screen));
        assert_eq!((new.seed, new.geo), (alias.seed, alias.geo.clone()));

        let bad = |edit: IdentityEdit| edited(&alias, &edit, &computer).unwrap_err();
        let nothing = IdentityEdit::default;
        let screen = Some(ScreenSize {
            width: 2560,
            height: 1440,
        });
        let none = DeviceParts::default;
        for (parts, problem) in [
            (
                DeviceParts {
                    cores: Some(16),
                    ..none()
                },
                EditProblem::Cores,
            ),
            (
                DeviceParts {
                    memory: Some(3),
                    ..none()
                },
                EditProblem::Memory,
            ),
            (DeviceParts { screen, ..none() }, EditProblem::Screen),
        ] {
            assert_eq!(bad(parts.into()), problem);
        }
        let webrtc = Some(WebRtc::Off);
        assert_eq!(
            bad(IdentityEdit {
                webrtc,
                ..nothing()
            }),
            EditProblem::WebRtc
        );
        for language in ["", "x", "klingon!", "de-DE; rm"] {
            let language = Some(language.to_owned());
            assert_eq!(
                bad(IdentityEdit {
                    language,
                    ..nothing()
                }),
                EditProblem::Language
            );
        }
        let time_zone = Some("Mars/Olympus".to_owned());
        assert_eq!(
            bad(IdentityEdit {
                time_zone,
                ..nothing()
            }),
            EditProblem::TimeZone
        );
        // Other programs and the browsers themselves go on using the names of old.
        for zone in ["Asia/Calcutta", "Europe/Kiev"] {
            let edit = IdentityEdit {
                time_zone: Some(zone.to_owned()),
                ..nothing()
            };
            let own = edited(&alias, &edit, &computer).unwrap();
            assert_eq!(own.geo.unwrap().time_zone, zone);
        }
    }

    #[test]
    fn a_place_of_the_person_stays_until_it_is_given_back() {
        let computer = computer(12, 1920, 1080);
        let first = identity(&EngineId::CAMOUCAT, &computer);
        let edit = IdentityEdit {
            language: Some("fr-FR".into()),
            geolocation: Some(Geolocation::Exit),
            ..IdentityEdit::default()
        };
        let own = edited(&first, &edit, &computer).unwrap();
        let geo = own.geo.as_ref().unwrap();
        assert_eq!(
            (geo.languages[0].as_str(), geo.time_zone.as_str()),
            ("fr", "Europe/Berlin")
        );
        assert_eq!(geo.geolocation, Geolocation::Exit);
        assert!(own.has_own_place);
        let back = IdentityEdit {
            has_own_place: Some(false),
            ..IdentityEdit::default()
        };
        assert!(!edited(&own, &back, &computer).unwrap().has_own_place);
    }

    #[test]
    fn a_smaller_computer_is_noticed_and_fitted() {
        let large = computer(24, 2560, 1440);
        let edit = DeviceParts {
            cores: Some(24),
            ..DeviceParts::default()
        }
        .into();
        let promised = edited(&identity(&EngineId::CAMOUCAT, &large), &edit, &large).unwrap();
        assert_eq!(outgrown(&promised, &large), []);

        let mut small = computer(10, 1920, 1080);
        small.os.version = "10".into();
        let changes = outgrown(&promised, &small);
        assert_eq!(changes.len(), 3);
        assert!(changes.contains(&ComputerChange::Cores { own: 24, real: 10 }));
        let fitted = grown_into(&promised, &small);
        assert_eq!(outgrown(&fitted, &small), []);
        assert!(matches!(fitted.machine, Machine::Camoucat { cores: 8, .. }));
        assert_eq!(fitted.seed, promised.seed);
        // More than was promised is no news.
        assert_eq!(outgrown(&fitted, &computer(32, 3840, 2160)).len(), 1);
    }

    #[test]
    fn memory_the_computer_does_not_have_is_given_back() {
        let small = computer(12, 1920, 1080);
        let large = Computer {
            memory_gb: Some(64),
            ..small.clone()
        };
        let edit = DeviceParts {
            memory: Some(32),
            ..DeviceParts::default()
        }
        .into();
        let promised = edited(&identity(&EngineId::ALIASMODE, &large), &edit, &large).unwrap();
        assert_eq!(outgrown(&promised, &large), []);
        let change = ComputerChange::Memory { own: 32, real: 16 };
        assert_eq!(outgrown(&promised, &small), [change]);
        let fitted = grown_into(&promised, &small);
        let memory = Some(8);
        assert!(matches!(fitted.machine, Machine::AliasMode { memory: own, .. } if own == memory));
        assert_eq!(outgrown(&fitted, &small), []);
    }
}
