//! What a fingerprint may be changed to (04 §10.2): only values that ordinary devices have, that
//! this computer can carry and that go with the rest of the device. So nobody has to know the
//! rules between them.

use hp_domain::identity::{
    Choices, Computer, Device, DeviceKind, Gpu, Identity, Machine, Monitor, ScreenSize,
};
use hp_domain::profile::EngineId;

use crate::catalogue::{Form, Ready, Shown};
use crate::edit::{TIME_ZONES, cores_of};
use crate::languages::speaks;
use crate::{COMMON_CORES, devices, fits};

/// What Chromium tells of the memory, in gigabytes. More is told as the last one.
const MEMORY: [u16; 5] = [2, 4, 8, 16, 32];
/// Where the system does not say.
const USUAL_MEMORY: u16 = 16;
/// On a phone never more than this.
const MEMORY_OF_PHONES: [u16; 3] = [2, 4, 8];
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

/// What may be told of the memory of this computer. Chromium itself tells the nearest power of two,
/// so 8 is the truth on a laptop whose graphics card keeps one of them. But a browser that shows
/// this computer refuses to name a byte more than the system sees, and Windows sees a little less
/// than 16 GB of 16. Another device always has something to tell.
pub(crate) fn fitting_memory(kind: DeviceKind, computer: &Computer) -> Vec<u16> {
    if kind == DeviceKind::This {
        let real = computer.memory_gb.unwrap_or_default();
        return MEMORY.into_iter().filter(|size| *size < real).collect();
    }
    let real = u32::from(computer.memory_gb.unwrap_or(USUAL_MEMORY));
    // The smaller one from the middle between two of them.
    let fits = |size: &u16| u32::from(*size) * 3 < real * 4;
    let mut fitting: Vec<u16> = MEMORY.into_iter().filter(fits).collect();
    if fitting.is_empty() {
        fitting.push(MEMORY[0]);
    }
    fitting
}

/// The Mac or the phone it is: their parts are not sold apart.
fn whole(device: &Device, computer: &Computer) -> Option<&'static Ready> {
    let is_whole = device.kind == DeviceKind::Mac || device.kind.is_phone();
    is_whole
        .then(|| devices::known(device.kind, &device.model, computer))
        .flatten()
}

/// The phone it is. Its model tells sites what it has, so nothing of it can be another.
pub(crate) fn known_phone(device: &Device, computer: &Computer) -> Option<&'static Ready> {
    whole(device, computer).filter(|_| device.kind.is_phone())
}

/// What this computer can carry in such a device, whatever goes with the rest of it. A fingerprint
/// from elsewhere may be anything within this.
#[derive(Clone)]
pub(crate) struct Limits {
    /// Never empty.
    pub cores: Vec<u16>,
    /// Empty for a browser that does not tell it.
    pub memory: Vec<u16>,
    pub screens: Vec<ScreenSize>,
}

pub(crate) fn limits(identity: &Identity, computer: &Computer) -> Limits {
    let (kind, engine) = (identity.kind(), identity.engine());
    let device = identity.device.as_ref();
    let ready = device.and_then(|device| whole(device, computer));
    let phone = ready.filter(|_| kind.is_phone());
    let mut screens = match phone {
        Some(phone) => vec![phone.shown.size()],
        None => devices::screens(kind, &engine, computer),
    };
    if kind == DeviceKind::This {
        let monitor = computer.monitor.map(Monitor::css_size);
        screens.extend(monitor.filter(|real| !screens.contains(real)));
    }
    let mut cores = ready.map_or_else(
        || {
            let common = COMMON_CORES.into_iter();
            common.filter(|cores| *cores <= computer.cores).collect()
        },
        |ready| devices::cores_of(ready, computer),
    );
    if cores.is_empty() {
        cores.push(computer.cores);
    }
    let memory = match identity.machine {
        // Firefox does not tell it, and neither does Safari.
        Machine::Camoucat { .. } => Vec::new(),
        Machine::AliasMode { .. } => match kind {
            DeviceKind::Iphone => Vec::new(),
            DeviceKind::Android => phone
                .map_or(&MEMORY_OF_PHONES[..], |phone| phone.memory)
                .to_vec(),
            _ => fitting_memory(kind, computer),
        },
    };
    Limits {
        cores,
        memory,
        screens,
    }
}

/// The parts that go with the rest of the device.
struct Offer {
    limits: Limits,
    gpus: Vec<Gpu>,
    other_gpus: Vec<Gpu>,
    densities: Vec<u16>,
}

/// Keeps what `goes_with` the rest, unless nothing does.
pub(crate) fn narrow<T: Copy>(values: &mut Vec<T>, goes_with: impl Fn(T) -> bool) {
    if values.iter().any(|value| goes_with(*value)) {
        values.retain(|value| goes_with(*value));
    }
}

impl Offer {
    /// Of a Mac or a phone: what this very model is sold with.
    fn of_whole(
        mut self,
        ready: &Ready,
        kind: DeviceKind,
        engine: &EngineId,
        computer: &Computer,
    ) -> Self {
        self.gpus
            .extend(devices::ready_gpu(ready, kind, engine, computer));
        narrow(&mut self.limits.memory, |size| ready.memory.contains(&size));
        if *engine != EngineId::ALIASMODE {
            // It stands beside a monitor of this computer.
            return self;
        }
        if ready.form == Form::Desktop {
            let monitors: Vec<_> = fits::screens(false).map(Shown::size).collect();
            narrow(&mut self.limits.screens, |screen| {
                monitors.contains(&screen)
            });
        } else {
            let own = ready.shown.size();
            narrow(&mut self.limits.screens, |screen| screen == own);
            self.densities.clear();
        }
        self
    }

    /// Of a computer with Windows or Linux in Chrome: what is sold together with its graphics card.
    fn of_parts(mut self, device: &Device, cores: u16, computer: &Computer) -> Self {
        let kind = device.kind;
        let own = fits::card_of(&device.gpu, kind);
        let is_in_laptops = own.map(|card| card.is_in_laptops);
        let carried = fits::cards(kind).filter(|(card, _)| card.fits(computer.cores));
        let mut carried: Vec<_> = carried.collect();
        // Of the cards with one name only the first is shown: its own, then one for such a computer.
        carried.sort_by_key(|(card, gpu)| {
            let is_of_other_form = Some(card.is_in_laptops) != is_in_laptops;
            (*gpu != device.gpu, is_of_other_form)
        });
        let (with, without): (Vec<_>, Vec<_>) = carried
            .into_iter()
            .partition(|(card, _)| card.goes_with(cores));
        self.gpus = with.into_iter().map(|(_, gpu)| gpu).collect();
        devices::without_repetitions(&mut self.gpus);
        self.other_gpus = without.into_iter().map(|(_, gpu)| gpu).collect();
        devices::without_repetitions(&mut self.other_gpus);
        let is_new = |gpu: &Gpu| self.gpus.iter().all(|known| known.name() != gpu.name());
        self.other_gpus.retain(is_new);
        let least = fits::least_memory(cores);
        narrow(&mut self.limits.memory, |size| size >= least);
        // Whatever was brought from elsewhere may stay as it is.
        let Some(card) = own else {
            return self;
        };
        narrow(&mut self.limits.cores, |cores| card.goes_with(cores));
        let shown: Vec<_> = fits::screens(card.is_in_laptops).map(Shown::size).collect();
        narrow(&mut self.limits.screens, |screen| shown.contains(&screen));
        self
    }
}

/// The scales of the same screen that this computer can show.
fn densities(identity: &Identity, computer: &Computer) -> Vec<u16> {
    let (Some(device), Some(screen)) = (&identity.device, identity.screen) else {
        return Vec::new();
    };
    // The styles of Firefox would go on telling the real one, and a phone has only its own.
    if identity.engine() != EngineId::ALIASMODE || device.kind.is_phone() {
        return Vec::new();
    }
    let is_mac = device.kind == DeviceKind::Mac;
    let card = fits::card_of(&device.gpu, device.kind);
    let is_in_laptops = card.is_some_and(|card| card.is_in_laptops);
    let shown = fits::rescaled(is_in_laptops, screen, device.density).into_iter();
    let shown = shown.filter(|shown| devices::is_within(shown.size(), computer));
    let shown = shown.map(|shown| shown.density);
    shown
        .filter(|density| !is_mac || devices::MAC_SCALES.contains(density))
        .collect()
}

/// What the fingerprint may be changed to on this computer.
#[must_use]
pub fn choices(identity: &Identity, computer: &Computer) -> Choices {
    let (kind, engine) = (identity.kind(), identity.engine());
    let offer = Offer {
        limits: limits(identity, computer),
        gpus: Vec::new(),
        other_gpus: Vec::new(),
        densities: densities(identity, computer),
    };
    let device = identity.device.as_ref();
    let ready = device.and_then(|device| whole(device, computer));
    let is_of_parts = matches!(kind, DeviceKind::Windows | DeviceKind::Linux);
    let offer = match (device, ready, cores_of(identity)) {
        (_, Some(ready), _) => offer.of_whole(ready, kind, &engine, computer),
        (Some(device), None, Some(cores)) if is_of_parts && engine == EngineId::ALIASMODE => {
            offer.of_parts(device, cores, computer)
        }
        _ => Offer {
            gpus: devices::gpus(kind, &engine, computer),
            ..offer
        },
    };
    let Limits {
        cores,
        memory,
        screens,
    } = offer.limits;
    Choices {
        devices: DeviceKind::ALL
            .into_iter()
            .filter(|kind| kind.fits(&engine))
            .collect(),
        models: devices::models(kind, &engine, computer),
        systems: device.map_or_else(Vec::new, |device| {
            devices::systems(device, &engine, computer)
        }),
        gpus: offer.gpus,
        other_gpus: offer.other_gpus,
        densities: offer.densities,
        screens,
        monitor: computer.monitor.map(Monitor::css_size),
        cores,
        memory,
        languages: LANGUAGES
            .into_iter()
            .filter(|tag| speaks(&engine, tag.split('-').next().unwrap_or_default()))
            .map(str::to_owned)
            .collect(),
        time_zones: TIME_ZONES.clone(),
        geolocation: identity.can_name_places(computer.os.family),
    }
}
