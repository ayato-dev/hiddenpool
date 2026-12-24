//! Changing a fingerprint by hand (04 §10.2), and what no longer fits after the computer has
//! changed (04 §4.3). Only values that ordinary computers have and this one can carry are
//! offered, so nobody has to know the rules between them.

use std::sync::LazyLock;

use hp_domain::identity::{
    Choices, Computer, ComputerChange, DeviceKind, EditProblem, Geo, Geolocation, Identity,
    IdentityEdit, MAX_INPUTS, Machine, Os, OsFamily, ScreenSize, WebRtc, device_of_agent,
};
use hp_domain::profile::EngineId;
use icu_locale::LanguageIdentifier;
use tzf_rs::DefaultFinder;

use crate::place::current_name;
use crate::{COMMON_CORES, Draw, devices, fonts, languages, stock_fonts};

/// Every time zone there is, in the order of the alphabet.
static TIME_ZONES: LazyLock<Vec<String>> = LazyLock::new(|| {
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
    let name = current_name(name);
    TIME_ZONES.iter().any(|zone| current_name(zone) == name)
}

/// Screens people have, in CSS pixels, the largest last.
pub(crate) const SCREENS: [(u32, u32); 14] = [
    (1280, 720),
    (1280, 800),
    (1366, 768),
    (1440, 900),
    (1536, 864),
    (1600, 900),
    (1680, 1050),
    (1920, 1080),
    (1920, 1200),
    (2048, 1152),
    (2560, 1080),
    (2560, 1440),
    (3440, 1440),
    (3840, 2160),
];
/// What Chromium tells of the memory, in gigabytes. More is told as the last one.
const MEMORY: [u16; 5] = [2, 4, 8, 16, 32];
/// The languages browsers are used in most, by what a site sees.
const LANGUAGES: [&str; 62] = [
    "ar-AE", "ar-EG", "ar-SA", "az-AZ", "be-BY", "bg-BG", "ca-ES", "cs-CZ", "da-DK", "de-AT",
    "de-CH", "de-DE", "el-GR", "en-AU", "en-CA", "en-GB", "en-IE", "en-IN", "en-US", "es-AR",
    "es-CL", "es-CO", "es-ES", "es-MX", "et-EE", "fa-IR", "fi-FI", "fr-BE", "fr-CA", "fr-CH",
    "fr-FR", "he-IL", "hi-IN", "hr-HR", "hu-HU", "hy-AM", "id-ID", "it-IT", "ja-JP", "ka-GE",
    "kk-KZ", "ko-KR", "lt-LT", "lv-LV", "ms-MY", "nb-NO", "nl-BE", "nl-NL", "pl-PL", "pt-BR",
    "pt-PT", "ro-RO", "ru-RU", "sk-SK", "sr-RS", "sv-SE", "th-TH", "tr-TR", "uk-UA", "vi-VN",
    "zh-CN", "zh-TW",
];

/// What may be told of a computer with `real` gigabytes. Chromium itself tells the nearest power
/// of two, so 8 is the truth on a laptop whose graphics card keeps one of them. But a browser
/// that shows this computer refuses to name a byte more than the system sees, and Windows sees a
/// little less than 16 GB of 16.
pub(crate) fn fitting_memory(kind: DeviceKind, real: u16) -> impl Iterator<Item = u16> {
    let fits = move |memory: &u16| match kind {
        DeviceKind::This => *memory < real,
        // The smaller one from the middle between two of them.
        _ => u32::from(*memory) * 3 < u32::from(real) * 4,
    };
    MEMORY.into_iter().filter(fits)
}

/// The browser the identity belongs to.
pub(crate) fn engine_of(identity: &Identity) -> EngineId {
    match identity.machine {
        Machine::Camoucat { .. } => EngineId::CAMOUCAT,
        Machine::AliasMode { .. } => EngineId::ALIASMODE,
    }
}

/// What the fingerprint may be changed to on this computer.
#[must_use]
pub fn choices(identity: &Identity, computer: &Computer) -> Choices {
    let (kind, engine) = (identity.kind(), engine_of(identity));
    let mut screens = devices::screens(kind, &engine, computer);
    if kind == DeviceKind::This {
        let monitor = computer.monitor.map(hp_domain::identity::Monitor::css_size);
        screens.extend(monitor.filter(|real| !screens.contains(real)));
    }
    let model = identity.device.as_ref().map(|device| device.model.as_str());
    let common: &[u16] = match kind {
        DeviceKind::Android => &[8, 9],
        DeviceKind::Iphone => &[4],
        _ => &COMMON_CORES,
    };
    let real = |cores: &u16| *cores <= computer.cores;
    let mut cores: Vec<u16> = common.iter().copied().filter(real).collect();
    let mut gpus = devices::gpus(kind, &engine, computer);
    // The processor and the card of a Mac come with the model, as those of a phone do.
    if let Some(device) = identity.device.as_ref().filter(|_| kind == DeviceKind::Mac)
        && let Some(own) = devices::cores_of_model(kind, &device.model, computer)
    {
        cores = vec![own];
        gpus = vec![device.gpu.clone()];
    }
    if cores.is_empty() {
        cores.push(computer.cores);
    }
    let memory = match identity.machine {
        // Firefox does not tell it.
        Machine::Camoucat { .. } => Vec::new(),
        Machine::AliasMode { .. } if kind == DeviceKind::Iphone => Vec::new(),
        Machine::AliasMode { .. } if kind == DeviceKind::Android => vec![2, 4, 8],
        Machine::AliasMode { .. } => {
            let real = computer.memory_gb.unwrap_or_default();
            fitting_memory(kind, real).collect()
        }
    };
    Choices {
        devices: DeviceKind::ALL
            .into_iter()
            .filter(|kind| kind.fits(&engine))
            .collect(),
        models: devices::models(kind, &engine, computer),
        systems: devices::systems(kind, model.unwrap_or_default(), computer),
        gpus,
        densities: devices::densities(kind, &engine),
        screens,
        cores,
        memory,
        languages: LANGUAGES.map(str::to_owned).to_vec(),
        time_zones: TIME_ZONES.clone(),
        geolocation: identity.can_name_places(computer.os.family),
    }
}

/// The identity with the changes, if they fit this computer and each other.
pub fn edited(
    identity: &Identity,
    edit: &IdentityEdit,
    computer: &Computer,
) -> Result<Identity, EditProblem> {
    let mut new = identity.clone();
    let engine = engine_of(identity);
    if let Some(kind) = edit.device {
        if !kind.fits(&engine) {
            return Err(EditProblem::Device);
        }
        // The same device again is no change; another one of its kind takes another seed.
        if kind != identity.kind() {
            crate::become_device(&mut new, &engine, kind, computer);
        }
    }
    edit_device(&mut new, edit, computer)?;
    let choices = choices(&new, computer);
    if let Some(screen) = edit.screen {
        if !choices.screens.contains(&screen) && !is_likely(screen, new.kind(), computer) {
            return Err(EditProblem::Screen);
        }
        new.screen = Some(screen);
    }
    if let Some(wanted) = edit.cores {
        if wanted != 0 && !choices.cores.contains(&wanted) {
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
    if let Some(wanted) = edit.memory {
        let is_told = new.device.is_some();
        let Machine::AliasMode { memory, .. } = &mut new.machine else {
            return Err(EditProblem::Memory);
        };
        let is_known = if wanted == 0 {
            !is_told
        } else {
            choices.memory.contains(&wanted)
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
    if let Some(noise) = edit.noise {
        // Firefox draws differently at every start by itself.
        if matches!(new.machine, Machine::Camoucat { .. }) {
            return Err(EditProblem::Noise);
        }
        new.noise = noise;
    }
    if let Some(agent) = edit.user_agent.as_deref().map(str::trim) {
        if agent.is_empty() {
            new.user_agent = None;
        } else {
            if device_of_agent(agent, &engine)? != new.os.family {
                return Err(EditProblem::AgentDevice);
            }
            new.user_agent = Some(agent.to_owned());
        }
    }
    edit_place(&mut new, edit, &choices, computer)?;
    // With another card or processor it is not that model any more.
    let cores = match new.machine {
        Machine::Camoucat { cores, .. } => Some(cores),
        Machine::AliasMode { cores, .. } => cores,
    };
    if let Some(device) = &mut new.device
        && !device.kind.is_phone()
        && !devices::is_ready(device, cores, &engine, computer)
    {
        device.model.clear();
    }
    Ok(new)
}

/// What only a device that is not this computer has.
fn edit_device(
    new: &mut Identity,
    edit: &IdentityEdit,
    computer: &Computer,
) -> Result<(), EditProblem> {
    if let Some(code) = &edit.model {
        let engine = engine_of(new);
        let device = new.device.as_ref().ok_or(EditProblem::Model)?;
        let drawn = if device.kind.is_phone() {
            devices::phone(
                device.kind,
                code,
                Some(new.os.version.as_str()),
                device.battery,
            )
        } else {
            let mut draw = Draw::new(&new.seed, code);
            devices::model(device.kind, code, &engine, computer, &mut draw)
        };
        crate::take_drawn(new, drawn.ok_or(EditProblem::Model)?, computer);
    }
    if let Some(version) = &edit.system {
        let engine = engine_of(new);
        let device = new.device.as_ref().ok_or(EditProblem::System)?;
        if !devices::systems(device.kind, &device.model, computer).contains(version) {
            return Err(EditProblem::System);
        }
        new.os.version.clone_from(version);
        if device.kind == DeviceKind::Windows {
            // Another version of Windows comes with other fonts.
            let (Machine::Camoucat { fonts, .. } | Machine::AliasMode { fonts, .. }) =
                &mut new.machine;
            *fonts = fonts::device_fonts(device.kind, version, &engine, computer);
        }
    }
    let Some(device) = &mut new.device else {
        // This computer shows its own.
        let has_inputs = [edit.battery, edit.cameras, edit.microphones];
        return match edit {
            IdentityEdit { gpu: Some(_), .. } => Err(EditProblem::Gpu),
            IdentityEdit {
                density: Some(_), ..
            } => Err(EditProblem::Density),
            _ if has_inputs.iter().any(Option::is_some) => Err(EditProblem::Inputs),
            _ => Ok(()),
        };
    };
    if let Some(gpu) = &edit.gpu {
        if !gpu.is_sane() {
            return Err(EditProblem::Gpu);
        }
        device.gpu.clone_from(gpu);
    }
    if let Some(density) = edit.density {
        let is_told = matches!(new.machine, Machine::AliasMode { .. });
        if !is_told || !(10_000..=40_000).contains(&density) {
            return Err(EditProblem::Density);
        }
        device.density = density;
    }
    for (count, own) in [
        (edit.cameras, &mut device.cameras),
        (edit.microphones, &mut device.microphones),
    ] {
        *own = match count {
            Some(count) if count > MAX_INPUTS => return Err(EditProblem::Inputs),
            count => count.unwrap_or(*own),
        };
    }
    if let Some(charge) = edit.battery {
        if charge > 100 {
            return Err(EditProblem::Inputs);
        }
        device.battery = (charge != 0).then_some(charge);
    }
    Ok(())
}

/// A screen that is not in the list may still be somebody's.
fn is_likely(screen: ScreenSize, kind: DeviceKind, computer: &Computer) -> bool {
    if kind.is_phone() {
        return (320..=480).contains(&screen.width) && (560..=1100).contains(&screen.height);
    }
    let monitor = computer.monitor.map(hp_domain::identity::Monitor::css_size);
    let fits =
        monitor.is_none_or(|real| screen.width <= real.width && screen.height <= real.height);
    fits && (1024..=7680).contains(&screen.width) && (600..=4320).contains(&screen.height)
}

fn edit_place(
    new: &mut Identity,
    edit: &IdentityEdit,
    choices: &Choices,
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
            languages: languages(computer.language.as_deref().unwrap_or("en-US"), &new.seed),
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
        geo.languages = languages(language, &new.seed);
    }
    if let Some(zone) = &edit.time_zone {
        if !choices.time_zones.contains(zone) {
            return Err(EditProblem::TimeZone);
        }
        geo.time_zone.clone_from(zone);
    }
    if let Some(geolocation) = edit.geolocation {
        if geolocation != Geolocation::Blocked && !choices.geolocation {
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
    let cores = match identity.machine {
        Machine::Camoucat { cores, .. } => Some(cores),
        Machine::AliasMode { cores, .. } => cores,
    };
    // Sites measure how many of them really work.
    if let Some(own) = cores.filter(|own| *own > computer.cores) {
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
        && fitting_memory(identity.kind(), real)
            .last()
            .is_none_or(|most| *own > most)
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

/// The same fingerprint within what this computer has.
#[must_use]
pub fn grown_into(identity: &Identity, computer: &Computer) -> Identity {
    let mut new = identity.clone();
    if shows_another_computer(identity, computer) {
        crate::become_device(&mut new, &engine_of(identity), DeviceKind::This, computer);
        return new;
    }
    for change in outgrown(identity, computer) {
        match change {
            ComputerChange::Cores { real, .. } => {
                let fitting = COMMON_CORES.into_iter().rev().find(|cores| *cores <= real);
                let fitting = fitting.unwrap_or(real);
                match &mut new.machine {
                    Machine::Camoucat { cores, .. } => *cores = fitting,
                    Machine::AliasMode { cores, .. } => *cores = Some(fitting),
                }
            }
            ComputerChange::Memory { real, .. } => {
                if let Machine::AliasMode { memory, .. } = &mut new.machine {
                    *memory = fitting_memory(identity.kind(), real).last();
                }
            }
            ComputerChange::Screen { real, .. } => {
                let kind = identity.kind();
                let others = devices::screens(kind, &engine_of(identity), computer);
                let other = others.last().copied().filter(|_| kind != DeviceKind::This);
                new.screen = Some(other.unwrap_or(real));
            }
            ComputerChange::System { real, .. } => {
                // Another version of Windows comes with other fonts.
                if let Machine::Camoucat { fonts, .. } = &mut new.machine {
                    *fonts = stock_fonts(&real, &computer.fonts);
                }
                new.os = real;
            }
        }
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

        let edit = IdentityEdit {
            cores: Some(8),
            memory: Some(4),
            screen: Some(ScreenSize {
                width: 1366,
                height: 768,
            }),
            ..IdentityEdit::default()
        };
        let new = edited(&alias, &edit, &computer).unwrap();
        let machine = Machine::AliasMode {
            cores: Some(8),
            memory: Some(4),
            fonts: Vec::new(),
        };
        assert_eq!((new.machine, new.screen), (machine, edit.screen));
        assert_eq!((new.seed, new.geo), (alias.seed, alias.geo.clone()));

        let bad = |edit: IdentityEdit| edited(&alias, &edit, &computer).unwrap_err();
        let nothing = IdentityEdit::default;
        assert_eq!(
            bad(IdentityEdit {
                cores: Some(16),
                ..nothing()
            }),
            EditProblem::Cores
        );
        assert_eq!(
            bad(IdentityEdit {
                memory: Some(3),
                ..nothing()
            }),
            EditProblem::Memory
        );
        let screen = Some(ScreenSize {
            width: 2560,
            height: 1440,
        });
        assert_eq!(
            bad(IdentityEdit {
                screen,
                ..nothing()
            }),
            EditProblem::Screen
        );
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
            ("fr-FR", "Europe/Berlin")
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
        let edit = IdentityEdit {
            cores: Some(24),
            ..IdentityEdit::default()
        };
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
        let edit = IdentityEdit {
            memory: Some(32),
            ..IdentityEdit::default()
        };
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
