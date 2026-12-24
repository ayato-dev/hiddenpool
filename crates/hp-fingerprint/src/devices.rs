//! The devices a profile can pass for, out of the data sheets of their makers. A site compares
//! what it is told, so everything about a device comes from one line here.

use std::collections::BTreeSet;

use hp_domain::identity::{
    Computer, Device, DeviceKind, Gpu, Model, Monitor, Os, OsFamily, ScreenSize,
};
use hp_domain::profile::EngineId;

use crate::draw::Draw;
use crate::edit::{SCREENS, fitting_memory};
use crate::{COMMON_CORES, fonts};

/// A graphics card of a computer with Windows.
struct Card {
    maker: &'static str,
    name: &'static str,
    id: u16,
    /// The fewest and the most cores of the processors it is sold with.
    cores: (u16, u16),
    /// Such a computer has a battery and a camera.
    is_laptop: bool,
}

const fn desktop(maker: &'static str, name: &'static str, id: u16, cores: (u16, u16)) -> Card {
    Card {
        maker,
        name,
        id,
        cores,
        is_laptop: false,
    }
}

const fn laptop(maker: &'static str, name: &'static str, id: u16, cores: (u16, u16)) -> Card {
    Card {
        is_laptop: true,
        ..desktop(maker, name, id, cores)
    }
}

const NVIDIA: &str = "NVIDIA";
const AMD: &str = "AMD";
const INTEL: &str = "Intel";

const CARDS: [Card; 36] = [
    desktop(NVIDIA, "NVIDIA GeForce GTX 1050 Ti", 0x1C82, (4, 12)),
    desktop(NVIDIA, "NVIDIA GeForce GTX 1060 6GB", 0x1C03, (4, 12)),
    desktop(NVIDIA, "NVIDIA GeForce GTX 1650", 0x1F82, (6, 16)),
    desktop(NVIDIA, "NVIDIA GeForce GTX 1660 SUPER", 0x21C4, (6, 16)),
    desktop(NVIDIA, "NVIDIA GeForce GTX 1660 Ti", 0x2182, (6, 16)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 2060", 0x1F08, (6, 16)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 2070 SUPER", 0x1E84, (6, 16)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 3050", 0x2507, (6, 20)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 3060", 0x2504, (6, 20)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 3060 Ti", 0x2489, (6, 20)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 3070", 0x2488, (6, 20)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 4060", 0x2882, (12, 32)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 4060 Ti", 0x2803, (12, 32)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 4070", 0x2786, (12, 32)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 4070 SUPER", 0x2783, (12, 32)),
    laptop(
        NVIDIA,
        "NVIDIA GeForce RTX 3050 Laptop GPU",
        0x25A2,
        (8, 16),
    ),
    laptop(
        NVIDIA,
        "NVIDIA GeForce RTX 3060 Laptop GPU",
        0x2520,
        (8, 16),
    ),
    laptop(
        NVIDIA,
        "NVIDIA GeForce RTX 4050 Laptop GPU",
        0x28A1,
        (8, 16),
    ),
    laptop(
        NVIDIA,
        "NVIDIA GeForce RTX 4060 Laptop GPU",
        0x28E0,
        (8, 16),
    ),
    desktop(AMD, "Radeon RX 580 Series", 0x67DF, (4, 12)),
    desktop(AMD, "AMD Radeon RX 6600", 0x73FF, (6, 16)),
    desktop(AMD, "AMD Radeon RX 6700 XT", 0x73DF, (6, 16)),
    desktop(AMD, "AMD Radeon RX 7600", 0x7480, (12, 24)),
    desktop(AMD, "AMD Radeon RX 7800 XT", 0x747E, (12, 24)),
    laptop(AMD, "AMD Radeon(TM) Graphics", 0x1638, (8, 16)),
    laptop(AMD, "AMD Radeon(TM) Graphics", 0x164C, (8, 16)),
    laptop(INTEL, "Intel(R) HD Graphics 520", 0x1916, (4, 4)),
    laptop(INTEL, "Intel(R) HD Graphics 620", 0x5916, (4, 4)),
    laptop(INTEL, "Intel(R) UHD Graphics 620", 0x5917, (8, 8)),
    desktop(INTEL, "Intel(R) UHD Graphics 630", 0x3E92, (4, 12)),
    desktop(INTEL, "Intel(R) UHD Graphics 630", 0x9BC5, (4, 12)),
    desktop(INTEL, "Intel(R) UHD Graphics 730", 0x4682, (8, 12)),
    desktop(INTEL, "Intel(R) UHD Graphics 770", 0x4680, (12, 24)),
    laptop(INTEL, "Intel(R) Iris(R) Xe Graphics", 0x9A49, (8, 16)),
    laptop(INTEL, "Intel(R) Iris(R) Xe Graphics", 0x46A6, (8, 16)),
    laptop(INTEL, "Intel(R) Iris(R) Xe Graphics", 0xA7A0, (8, 16)),
];

/// Of `CARDS`, those with the driver most people with Linux and Chrome have.
fn linux_cards() -> impl Iterator<Item = &'static Card> {
    CARDS
        .iter()
        .filter(|card| card.maker == NVIDIA && !card.is_laptop)
}

/// Firefox tells only a class of cards.
const FIREFOX_WINDOWS: [(&str, &str); 3] = [
    (NVIDIA, "NVIDIA GeForce GTX 980"),
    (AMD, "Radeon R9 200 Series"),
    (INTEL, "Intel(R) HD Graphics 400"),
];
const FIREFOX_LINUX: [(&str, &str); 3] = [
    ("NVIDIA Corporation", "NVIDIA GeForce GTX 980/PCIe/SSE2"),
    (AMD, "Radeon R9 200 Series"),
    (INTEL, "Intel(R) HD Graphics 400"),
];

/// A Mac: the chip, its cores, the memory in gigabytes, the screen in CSS pixels.
type Mac = (&'static str, u16, u16, (u32, u32));
const MACS: [Mac; 12] = [
    ("Apple M1", 8, 8, (1440, 900)),
    ("Apple M1", 8, 16, (1440, 900)),
    ("Apple M1 Pro", 10, 16, (1512, 982)),
    ("Apple M2", 8, 8, (1470, 956)),
    ("Apple M2", 8, 16, (1470, 956)),
    ("Apple M2", 8, 16, (1710, 1112)),
    ("Apple M2 Pro", 12, 16, (1512, 982)),
    ("Apple M3", 8, 8, (1470, 956)),
    ("Apple M3", 8, 16, (1512, 982)),
    ("Apple M3 Pro", 12, 16, (1728, 1117)),
    ("Apple M4", 10, 16, (1470, 956)),
    ("Apple M4", 10, 16, (1512, 982)),
];

/// In CSS pixels; larger ones stand on desks.
const LAPTOP_SCREENS: [(u32, u32); 5] = [
    (1366, 768),
    (1536, 864),
    (1600, 900),
    (1920, 1080),
    (1920, 1200),
];

const WINDOWS_VERSIONS: [&str; 2] = ["11", "10"];
const MAC_VERSIONS: [&str; 4] = ["26.2", "26.1", "15.7", "14.8"];

/// A phone. `code` is what its browser tells sites.
struct Phone {
    name: &'static str,
    code: &'static str,
    screen: (u32, u32),
    density: u16,
    gpu: (&'static str, &'static str),
    cores: u16,
    /// As Chrome rounds it, never more than 8 on a phone.
    memory: u16,
    versions: &'static [&'static str],
}

const ARM: &str = "ARM";
const QUALCOMM: &str = "Qualcomm";
const PHONES: [Phone; 14] = [
    Phone {
        name: "Google Pixel 9",
        code: "Pixel 9",
        screen: (412, 924),
        density: 26_250,
        gpu: (ARM, "Mali-G715"),
        cores: 8,
        memory: 8,
        versions: &["16", "15"],
    },
    Phone {
        name: "Google Pixel 8",
        code: "Pixel 8",
        screen: (412, 915),
        density: 26_250,
        gpu: (ARM, "Mali-G715"),
        cores: 9,
        memory: 8,
        versions: &["16", "15", "14"],
    },
    Phone {
        name: "Google Pixel 8a",
        code: "Pixel 8a",
        screen: (412, 915),
        density: 26_250,
        gpu: (ARM, "Mali-G715"),
        cores: 9,
        memory: 8,
        versions: &["16", "15", "14"],
    },
    Phone {
        name: "Google Pixel 7",
        code: "Pixel 7",
        screen: (412, 915),
        density: 26_250,
        gpu: (ARM, "Mali-G710"),
        cores: 8,
        memory: 8,
        versions: &["16", "15", "14"],
    },
    Phone {
        name: "Google Pixel 7a",
        code: "Pixel 7a",
        screen: (412, 915),
        density: 26_250,
        gpu: (ARM, "Mali-G710"),
        cores: 8,
        memory: 8,
        versions: &["16", "15", "14"],
    },
    Phone {
        name: "Google Pixel 6a",
        code: "Pixel 6a",
        screen: (412, 915),
        density: 26_250,
        gpu: (ARM, "Mali-G78"),
        cores: 8,
        memory: 4,
        versions: &["16", "15", "14"],
    },
    Phone {
        name: "Samsung Galaxy S24 Ultra",
        code: "SM-S928B",
        screen: (384, 832),
        density: 28_125,
        gpu: (QUALCOMM, "Adreno (TM) 750"),
        cores: 8,
        memory: 8,
        versions: &["16", "15", "14"],
    },
    Phone {
        name: "Samsung Galaxy S23 Ultra",
        code: "SM-S918B",
        screen: (384, 824),
        density: 28_125,
        gpu: (QUALCOMM, "Adreno (TM) 740"),
        cores: 8,
        memory: 8,
        versions: &["16", "15", "14"],
    },
    Phone {
        name: "Samsung Galaxy S23",
        code: "SM-S911B",
        screen: (360, 780),
        density: 30_000,
        gpu: (QUALCOMM, "Adreno (TM) 740"),
        cores: 8,
        memory: 8,
        versions: &["16", "15", "14"],
    },
    Phone {
        name: "Samsung Galaxy S21",
        code: "SM-G991B",
        screen: (360, 800),
        density: 30_000,
        gpu: (ARM, "Mali-G78"),
        cores: 8,
        memory: 8,
        versions: &["15", "14"],
    },
    Phone {
        name: "Samsung Galaxy A54",
        code: "SM-A546B",
        screen: (384, 832),
        density: 28_125,
        gpu: (ARM, "Mali-G68"),
        cores: 8,
        memory: 8,
        versions: &["16", "15", "14"],
    },
    Phone {
        name: "Samsung Galaxy A52s",
        code: "SM-A528B",
        screen: (412, 915),
        density: 26_250,
        gpu: (QUALCOMM, "Adreno (TM) 642L"),
        cores: 8,
        memory: 4,
        versions: &["14"],
    },
    Phone {
        name: "Xiaomi Redmi Note 13",
        code: "23129RAA4G",
        screen: (393, 873),
        density: 27_500,
        gpu: (QUALCOMM, "Adreno (TM) 610"),
        cores: 8,
        memory: 8,
        versions: &["15", "14"],
    },
    Phone {
        name: "Xiaomi Redmi Note 12",
        code: "23021RAAEG",
        screen: (393, 873),
        density: 27_500,
        gpu: (QUALCOMM, "Adreno (TM) 610"),
        cores: 8,
        memory: 4,
        versions: &["15", "14"],
    },
];

/// Everything that is drawn for a device.
pub struct Drawn {
    pub device: Device,
    pub os: Os,
    pub screen: ScreenSize,
    pub cores: u16,
    pub memory: u16,
    pub fonts: Vec<String>,
}

fn size((width, height): (u32, u32)) -> ScreenSize {
    ScreenSize { width, height }
}

fn windows_gpu(card: &Card) -> Gpu {
    Gpu {
        vendor: format!("Google Inc. ({})", card.maker),
        renderer: format!(
            "ANGLE ({}, {} (0x{:08X}) Direct3D11 vs_5_0 ps_5_0, D3D11)",
            card.maker, card.name, card.id
        ),
    }
}

fn linux_gpu(card: &Card) -> Gpu {
    Gpu {
        vendor: format!("Google Inc. ({NVIDIA})"),
        renderer: format!(
            "ANGLE ({NVIDIA}, Vulkan 1.4.312 ({NVIDIA} {} (0x{:08X})), {NVIDIA})",
            card.name, card.id
        ),
    }
}

fn mac_gpu(chip: &str, is_chrome: bool) -> Gpu {
    if is_chrome {
        return Gpu {
            vendor: "Google Inc. (Apple)".into(),
            renderer: format!("ANGLE (Apple, ANGLE Metal Renderer: {chip}, Unspecified Version)"),
        };
    }
    // Firefox calls every chip of Apple by the first.
    Gpu {
        vendor: "Apple".into(),
        renderer: "Apple M1, or similar".into(),
    }
}

fn phone_gpu(phone: &Phone) -> Gpu {
    Gpu {
        vendor: phone.gpu.0.into(),
        renderer: phone.gpu.1.into(),
    }
}

/// The graphics cards such a device may have, without repetitions.
pub fn gpus(kind: DeviceKind, engine: &EngineId) -> Vec<Gpu> {
    let is_chrome = *engine == EngineId::ALIASMODE;
    let mut gpus: Vec<Gpu> = match kind {
        DeviceKind::This => Vec::new(),
        DeviceKind::Windows if is_chrome => CARDS.iter().map(windows_gpu).collect(),
        DeviceKind::Windows => {
            let gpu = |(maker, name): &(&str, &str)| Gpu {
                vendor: format!("Google Inc. ({maker})"),
                renderer: format!("ANGLE ({maker}, {name} Direct3D11 vs_5_0 ps_5_0), or similar"),
            };
            FIREFOX_WINDOWS.iter().map(gpu).collect()
        }
        DeviceKind::Linux if is_chrome => linux_cards().map(linux_gpu).collect(),
        DeviceKind::Linux => {
            let gpu = |(vendor, name): &(&str, &str)| Gpu {
                vendor: (*vendor).into(),
                renderer: format!("{name}, or similar"),
            };
            FIREFOX_LINUX.iter().map(gpu).collect()
        }
        DeviceKind::Mac => MACS.iter().map(|mac| mac_gpu(mac.0, is_chrome)).collect(),
        DeviceKind::Android => PHONES.iter().map(phone_gpu).collect(),
    };
    let mut names = BTreeSet::new();
    gpus.retain(|gpu| names.insert(gpu.name().to_owned()));
    gpus
}

/// A graphics card some other program tells of, in the words of this browser. `None`: this
/// device cannot have it.
pub fn fitting_gpu(gpu: &Gpu, kind: DeviceKind, engine: &EngineId) -> Option<Gpu> {
    let has = |words: &[&str]| words.iter().any(|word| gpu.renderer.contains(word));
    let is_phones = has(&["Adreno", "Mali", "Xclipse", "PowerVR"]);
    let is_class = has(&["or similar"]);
    if *engine != EngineId::ALIASMODE {
        // Firefox tells only a class of cards, so the class of this one is looked for.
        let class = [("Apple", "Apple"), ("NVIDIA", "NVIDIA"), ("Intel", "Intel")];
        let class = class.iter().find(|(word, _)| has(&[word]));
        let class = class.map_or("Radeon", |(_, class)| class);
        let known = gpus(kind, engine);
        return known.into_iter().find(|gpu| gpu.renderer.contains(class));
    }
    let fits = match kind {
        DeviceKind::This => false,
        DeviceKind::Windows => has(&["Direct3D11"]),
        DeviceKind::Mac => has(&["Apple"]),
        DeviceKind::Linux => has(&["Vulkan", "OpenGL"]) && !is_phones,
        DeviceKind::Android => is_phones,
    };
    (fits && !is_class && gpu.is_sane()).then(|| gpu.clone())
}

pub fn models(kind: DeviceKind) -> Vec<Model> {
    let phones = PHONES.iter().filter(|_| kind == DeviceKind::Android);
    phones
        .map(|phone| Model {
            code: phone.code.into(),
            name: phone.name.into(),
        })
        .collect()
}

/// The versions of the system, the newest first. `model`: of this phone.
pub fn systems(kind: DeviceKind, model: &str) -> Vec<String> {
    let versions: &[&str] = match kind {
        DeviceKind::This | DeviceKind::Linux => &[],
        DeviceKind::Windows => &WINDOWS_VERSIONS,
        DeviceKind::Mac => &MAC_VERSIONS,
        DeviceKind::Android => PHONES
            .iter()
            .find(|phone| phone.code == model)
            .map_or(&["16", "15", "14"], |phone| phone.versions),
    };
    versions.iter().map(|version| (*version).into()).collect()
}

pub fn densities(kind: DeviceKind, engine: &EngineId) -> Vec<u16> {
    match kind {
        // Its styles would go on telling the real one.
        _ if *engine != EngineId::ALIASMODE => Vec::new(),
        // The model decides.
        DeviceKind::This | DeviceKind::Android => Vec::new(),
        DeviceKind::Windows | DeviceKind::Linux => vec![10_000, 12_500, 15_000, 17_500, 20_000],
        DeviceKind::Mac => vec![10_000, 20_000],
    }
}

/// The screens of such devices that this computer can show.
pub fn screens(kind: DeviceKind, engine: &EngineId, computer: &Computer) -> Vec<ScreenSize> {
    let mut screens = all_screens(kind, engine, computer);
    let real = computer.monitor.map(Monitor::css_size);
    // The window of a phone is smaller than any monitor.
    if let Some(real) = real.filter(|_| kind != DeviceKind::Android) {
        screens.retain(|screen| screen.width <= real.width && screen.height <= real.height);
    }
    screens
}

/// `engine`: only Chrome can show the dense screen of a Mac; in Firefox it stands beside an
/// ordinary monitor.
fn all_screens(kind: DeviceKind, engine: &EngineId, computer: &Computer) -> Vec<ScreenSize> {
    let is_dense = |monitor: Monitor| monitor.scale_percent >= 200;
    let is_macbook = match kind {
        DeviceKind::Mac => *engine == EngineId::ALIASMODE,
        DeviceKind::This => {
            computer.os.family == OsFamily::Macos && computer.monitor.is_some_and(is_dense)
        }
        DeviceKind::Windows | DeviceKind::Linux | DeviceKind::Android => false,
    };
    let mut screens: Vec<ScreenSize> = if kind == DeviceKind::Android {
        PHONES.iter().map(|phone| size(phone.screen)).collect()
    } else if is_macbook {
        MACS.iter().map(|mac| size(mac.3)).collect()
    } else {
        SCREENS.into_iter().map(size).collect()
    };
    screens.sort_unstable_by_key(|screen| (screen.width, screen.height));
    screens.dedup();
    screens
}

/// The phone `code` with this version of Android, or with the newest one.
pub fn phone(code: &str, version: Option<&str>, battery: Option<u8>) -> Option<Drawn> {
    let phone = PHONES.iter().find(|phone| phone.code == code)?;
    let known = version.filter(|version| phone.versions.contains(version));
    Some(Drawn {
        device: Device {
            kind: DeviceKind::Android,
            model: phone.code.into(),
            gpu: phone_gpu(phone),
            density: phone.density,
            battery,
            cameras: 2,
            microphones: 1,
        },
        os: Os {
            family: OsFamily::Android,
            version: known.or(phone.versions.first().copied())?.into(),
        },
        screen: size(phone.screen),
        cores: phone.cores,
        memory: phone.memory,
        fonts: fonts::phone_fonts(),
    })
}

/// Draws a device of the `kind`. `None`: this computer needs no drawing.
pub fn draw(
    kind: DeviceKind,
    engine: &EngineId,
    computer: &Computer,
    draw: &mut Draw,
) -> Option<Drawn> {
    /// Nobody works long with an empty battery, and few pull the plug at a full one.
    fn charge(draw: &mut Draw) -> Option<u8> {
        u8::try_from(35 + draw.below(63)).ok()
    }
    let family = kind.family()?;
    if kind == DeviceKind::Android {
        let phone_ix = draw.below(PHONES.len());
        let one = PHONES.get(phone_ix)?;
        let version = one.versions.get(draw.below(one.versions.len()));
        return phone(one.code, version.copied(), charge(draw));
    }
    let is_chrome = *engine == EngineId::ALIASMODE;
    let mut screens = screens(kind, engine, computer);
    if screens.is_empty() {
        // The monitor is smaller than any of them.
        screens = all_screens(kind, engine, computer);
        screens.truncate(1);
    }
    let real_density = computer
        .monitor
        .map_or(100, |monitor| monitor.scale_percent)
        * 100;
    let real_density = u16::try_from(real_density).unwrap_or(10_000);
    let systems = systems(kind, "");
    let version = systems.get(draw.below(systems.len())).cloned();
    // Nobody knows it: what most computers have.
    let real_memory = computer.memory_gb.unwrap_or(16);
    let (gpu, cores, memory, screen, density, is_laptop) = if kind == DeviceKind::Mac {
        // A chip, its cores and its screen belong together.
        let memory: Vec<u16> = fitting_memory(kind, real_memory).collect();
        let fitting = |mac: &&Mac| {
            let has_screen = !is_chrome || screens.contains(&size(mac.3));
            mac.1 <= computer.cores && memory.contains(&mac.2) && has_screen
        };
        let fitting: Vec<&Mac> = MACS.iter().filter(fitting).collect();
        let mac = fitting.get(draw.below(fitting.len()));
        let mac = mac.copied().or(MACS.first())?;
        let gpu = mac_gpu(mac.0, is_chrome);
        // None of them has as little as an old computer.
        let memory = memory.last().map(|most| mac.2.min(*most));
        if is_chrome {
            (gpu, mac.1, memory, size(mac.3), 20_000, true)
        } else {
            let large = screens.iter().filter(|screen| screen.width >= 1600);
            let large: Vec<&ScreenSize> = large.collect();
            let screen = large.get(draw.below(large.len())).copied();
            let screen = *screen.or(screens.last())?;
            (gpu, mac.1, memory, screen, real_density, false)
        }
    } else {
        let cards: Vec<&Card> = match kind {
            DeviceKind::Linux if is_chrome => linux_cards().collect(),
            _ => CARDS.iter().collect(),
        };
        // An old card beside a new processor would look made up.
        let can_be = |card: &&&Card| card.cores.0 <= computer.cores;
        let known: Vec<&&Card> = cards.iter().filter(can_be).collect();
        let card = known.get(draw.below(known.len())).copied();
        let card = card.or(cards.first())?;
        let gpu = if kind == DeviceKind::Linux && is_chrome {
            linux_gpu(card)
        } else {
            windows_gpu(card)
        };
        let gpu = fitting_gpu(&gpu, kind, engine)?;
        let likely = |screen: &&ScreenSize| {
            if card.is_laptop {
                LAPTOP_SCREENS.contains(&(screen.width, screen.height))
            } else {
                screen.width >= 1600
            }
        };
        let some: Vec<&ScreenSize> = screens.iter().filter(likely).collect();
        let screen = some.get(draw.below(some.len())).copied();
        let screen = *screen.or(screens.last())?;
        let density = match (screen.width, screen.height) {
            _ if !is_chrome => real_density,
            (1536, 864) | (2048, 1152) => 12_500,
            _ => 10_000,
        };
        let sold = COMMON_CORES.into_iter().filter(|cores| {
            (card.cores.0..=card.cores.1).contains(cores) && *cores <= computer.cores
        });
        let sold: Vec<u16> = sold.collect();
        let cores = sold.get(draw.below(sold.len())).copied();
        let cores = cores.unwrap_or(computer.cores);
        let least = if cores > 4 { 8 } else { 4 };
        let memory: Vec<u16> = fitting_memory(kind, real_memory).collect();
        let enough: Vec<u16> = memory
            .iter()
            .copied()
            .filter(|size| *size >= least)
            .collect();
        let memory = enough
            .get(draw.below(enough.len()))
            .or(memory.last())
            .copied();
        let is_laptop = card.is_laptop;
        (gpu, cores, memory, screen, density, is_laptop)
    };
    let version = version.unwrap_or_default();
    let inputs = if is_laptop {
        (1, 1)
    } else {
        // Whoever has a camera on the desk has a microphone in it.
        [(0, 0), (0, 1), (1, 1)][draw.below(3)]
    };
    Some(Drawn {
        fonts: fonts::device_fonts(kind, &version, engine, computer),
        device: Device {
            kind,
            model: String::new(),
            gpu,
            density,
            battery: is_laptop.then(|| charge(draw)).flatten(),
            cameras: inputs.0,
            microphones: inputs.1,
        },
        os: Os { family, version },
        screen,
        cores,
        memory: memory.unwrap_or(4),
    })
}

#[cfg(test)]
mod tests {
    use hp_domain::identity::IdentitySeed;

    use super::*;

    #[test]
    fn what_belongs_together_stays_together() {
        for phone in &PHONES {
            assert!(!phone.versions.is_empty(), "{}", phone.name);
            assert!(
                phone.screen.0 < 500 && phone.screen.1 > 700,
                "{}",
                phone.name
            );
        }
        let codes: BTreeSet<&str> = PHONES.iter().map(|phone| phone.code).collect();
        assert_eq!(codes.len(), PHONES.len());
        let ids: BTreeSet<u16> = CARDS.iter().map(|card| card.id).collect();
        assert_eq!(ids.len(), CARDS.len());
        for card in &CARDS {
            let some = COMMON_CORES
                .iter()
                .any(|cores| (card.cores.0..=card.cores.1).contains(cores));
            assert!(some, "{}", card.name);
        }
    }

    #[test]
    fn a_small_computer_gets_small_devices() {
        let computer = Computer {
            os: Os {
                family: OsFamily::Windows,
                version: "11".into(),
            },
            cores: 2,
            memory_gb: Some(4),
            monitor: Some(Monitor {
                width: 1024,
                height: 600,
                scale_percent: 100,
            }),
            fonts: BTreeSet::new(),
            language: None,
            time_zone: None,
        };
        for number in 0..40 {
            let mut chance = Draw::new(&IdentitySeed::from_bytes([number; 16]), "device");
            for kind in DeviceKind::ALL {
                let drawn = draw(kind, &EngineId::ALIASMODE, &computer, &mut chance);
                assert_eq!(drawn.is_none(), kind == DeviceKind::This);
            }
        }
    }
}
