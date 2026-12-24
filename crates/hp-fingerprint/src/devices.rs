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

/// A computer people really have. Everything in it belongs together, so a page that puts the
/// parts side by side finds nothing odd.
struct Ready {
    /// What the profile remembers; no site ever sees it.
    code: &'static str,
    name: &'static str,
    /// The maker of the graphics card and the card, or the chip of Apple.
    card: (&'static str, &'static str),
    cores: u16,
    /// What it is sold with, as browsers tell it.
    memory: &'static [u16],
    /// In CSS pixels.
    screen: (u32, u32),
    density: u16,
    is_laptop: bool,
    has_camera: bool,
    /// The versions of its system, the newest first.
    versions: &'static [&'static str],
}

const APPLE: &str = "Apple";
/// Macs of Intel get no newer system than this, but for the last ones.
const OLD_MAC: &[&str] = &["15.7", "14.8"];

const fn macbook(
    code: &'static str,
    name: &'static str,
    card: (&'static str, &'static str),
    cores: u16,
    memory: &'static [u16],
    screen: (u32, u32),
) -> Ready {
    Ready {
        code,
        name,
        card,
        cores,
        memory,
        screen,
        density: 20_000,
        is_laptop: true,
        has_camera: true,
        versions: &MAC_VERSIONS,
    }
}

/// A page can tell a processor of Apple from the others by how it counts, and no browser can hide
/// that. So these are for computers that have one.
const APPLE_MACS: [Ready; 15] = [
    macbook(
        "air-13-m1",
        "MacBook Air 13 (M1, 2020)",
        (APPLE, "Apple M1"),
        8,
        &[8, 16],
        (1440, 900),
    ),
    macbook(
        "pro-13-m1",
        "MacBook Pro 13 (M1, 2020)",
        (APPLE, "Apple M1"),
        8,
        &[8, 16],
        (1440, 900),
    ),
    macbook(
        "pro-14-m1-pro",
        "MacBook Pro 14 (M1 Pro, 2021)",
        (APPLE, "Apple M1 Pro"),
        10,
        &[16, 32],
        (1512, 982),
    ),
    macbook(
        "air-13-m2",
        "MacBook Air 13 (M2, 2022)",
        (APPLE, "Apple M2"),
        8,
        &[8, 16],
        (1470, 956),
    ),
    macbook(
        "air-15-m2",
        "MacBook Air 15 (M2, 2023)",
        (APPLE, "Apple M2"),
        8,
        &[8, 16],
        (1710, 1112),
    ),
    macbook(
        "pro-14-m2-pro",
        "MacBook Pro 14 (M2 Pro, 2023)",
        (APPLE, "Apple M2 Pro"),
        12,
        &[16, 32],
        (1512, 982),
    ),
    macbook(
        "air-13-m3",
        "MacBook Air 13 (M3, 2024)",
        (APPLE, "Apple M3"),
        8,
        &[8, 16],
        (1470, 956),
    ),
    macbook(
        "pro-14-m3",
        "MacBook Pro 14 (M3, 2023)",
        (APPLE, "Apple M3"),
        8,
        &[8, 16],
        (1512, 982),
    ),
    macbook(
        "pro-14-m3-pro",
        "MacBook Pro 14 (M3 Pro, 2023)",
        (APPLE, "Apple M3 Pro"),
        11,
        &[16, 32],
        (1512, 982),
    ),
    macbook(
        "pro-16-m3-pro",
        "MacBook Pro 16 (M3 Pro, 2023)",
        (APPLE, "Apple M3 Pro"),
        12,
        &[16, 32],
        (1728, 1117),
    ),
    macbook(
        "air-13-m4",
        "MacBook Air 13 (M4, 2025)",
        (APPLE, "Apple M4"),
        10,
        &[16],
        (1470, 956),
    ),
    macbook(
        "pro-14-m4",
        "MacBook Pro 14 (M4, 2024)",
        (APPLE, "Apple M4"),
        10,
        &[16],
        (1512, 982),
    ),
    macbook(
        "pro-14-m4-pro",
        "MacBook Pro 14 (M4 Pro, 2024)",
        (APPLE, "Apple M4 Pro"),
        12,
        &[16],
        (1512, 982),
    ),
    Ready {
        is_laptop: false,
        ..macbook(
            "imac-24-m3",
            "iMac 24 (M3, 2023)",
            (APPLE, "Apple M3"),
            8,
            &[8, 16],
            (2240, 1260),
        )
    },
    Ready {
        is_laptop: false,
        has_camera: false,
        density: 10_000,
        ..macbook(
            "mini-m2",
            "Mac mini (M2, 2023)",
            (APPLE, "Apple M2"),
            8,
            &[8, 16],
            (1920, 1080),
        )
    },
];

/// The Macs a computer with a processor of Intel or AMD can pass for.
const INTEL_MACS: [Ready; 9] = [
    macbook(
        "pro-16-2019",
        "MacBook Pro 16 (Intel i7, 2019)",
        (AMD, "AMD Radeon Pro 5300M"),
        12,
        &[16, 32],
        (1792, 1120),
    ),
    macbook(
        "pro-16-2019-i9",
        "MacBook Pro 16 (Intel i9, 2019)",
        (AMD, "AMD Radeon Pro 5500M"),
        16,
        &[16, 32],
        (1792, 1120),
    ),
    macbook(
        "pro-13-2020",
        "MacBook Pro 13 (Intel i5, 2020)",
        (INTEL, "Intel(R) Iris(TM) Plus Graphics"),
        8,
        &[16, 32],
        (1440, 900),
    ),
    Ready {
        versions: OLD_MAC,
        ..macbook(
            "pro-15-2019",
            "MacBook Pro 15 (Intel i7, 2019)",
            (AMD, "AMD Radeon Pro 555X"),
            12,
            &[16],
            (1680, 1050),
        )
    },
    Ready {
        versions: OLD_MAC,
        ..macbook(
            "air-13-2020",
            "MacBook Air 13 (Intel i5, 2020)",
            (INTEL, "Intel(R) Iris(TM) Plus Graphics"),
            8,
            &[8, 16],
            (1440, 900),
        )
    },
    Ready {
        versions: OLD_MAC,
        ..macbook(
            "air-13-2020-i3",
            "MacBook Air 13 (Intel i3, 2020)",
            (INTEL, "Intel(R) Iris(TM) Plus Graphics"),
            4,
            &[8],
            (1440, 900),
        )
    },
    Ready {
        is_laptop: false,
        ..macbook(
            "imac-27-2020",
            "iMac 27 (Intel i7, 2020)",
            (AMD, "AMD Radeon Pro 5500 XT"),
            16,
            &[8, 16, 32],
            (2560, 1440),
        )
    },
    Ready {
        is_laptop: false,
        versions: OLD_MAC,
        ..macbook(
            "imac-27-2019",
            "iMac 27 (Intel i5, 2019)",
            (AMD, "AMD Radeon Pro 575X"),
            6,
            &[8, 16],
            (2560, 1440),
        )
    },
    Ready {
        is_laptop: false,
        has_camera: false,
        density: 10_000,
        versions: OLD_MAC,
        ..macbook(
            "mini-2018",
            "Mac mini (Intel i5, 2018)",
            (INTEL, "Intel(R) UHD Graphics 630"),
            6,
            &[8, 16],
            (1920, 1080),
        )
    },
];

/// Of an ordinary laptop: 1920 by 1080 at 125 %.
const fn notebook(
    code: &'static str,
    name: &'static str,
    card: &'static str,
    cores: u16,
    memory: &'static [u16],
) -> Ready {
    Ready {
        code,
        name,
        card: ("", card),
        cores,
        memory,
        screen: (1536, 864),
        density: 12_500,
        is_laptop: true,
        has_camera: true,
        versions: &WINDOWS_VERSIONS,
    }
}

const fn tower(
    code: &'static str,
    name: &'static str,
    card: &'static str,
    cores: u16,
    memory: &'static [u16],
    screen: (u32, u32),
) -> Ready {
    Ready {
        screen,
        density: 10_000,
        is_laptop: false,
        has_camera: false,
        ..notebook(code, name, card, cores, memory)
    }
}

const FULL_HD: (u32, u32) = (1920, 1080);
const PCS: [Ready; 16] = [
    notebook(
        "tuf-f15",
        "ASUS TUF Gaming F15 (RTX 3050)",
        "NVIDIA GeForce RTX 3050 Laptop GPU",
        12,
        &[8, 16],
    ),
    notebook(
        "nitro-5",
        "Acer Nitro 5 (RTX 3060)",
        "NVIDIA GeForce RTX 3060 Laptop GPU",
        12,
        &[16],
    ),
    notebook(
        "victus-16",
        "HP Victus 16 (RTX 4060)",
        "NVIDIA GeForce RTX 4060 Laptop GPU",
        16,
        &[16, 32],
    ),
    notebook(
        "thinkpad-t14",
        "Lenovo ThinkPad T14 (Iris Xe)",
        "Intel(R) Iris(R) Xe Graphics",
        8,
        &[8, 16],
    ),
    notebook(
        "pavilion-15",
        "HP Pavilion 15 (Iris Xe)",
        "Intel(R) Iris(R) Xe Graphics",
        12,
        &[8, 16],
    ),
    notebook(
        "ideapad-5",
        "Lenovo IdeaPad 5 (Radeon)",
        "AMD Radeon(TM) Graphics",
        12,
        &[8, 16],
    ),
    notebook(
        "aspire-5",
        "Acer Aspire 5 (UHD 620)",
        "Intel(R) UHD Graphics 620",
        8,
        &[8],
    ),
    notebook(
        "latitude-5480",
        "Dell Latitude 5480 (HD 620)",
        "Intel(R) HD Graphics 620",
        4,
        &[8],
    ),
    tower(
        "pc-4070",
        "PC, GeForce RTX 4070",
        "NVIDIA GeForce RTX 4070",
        20,
        &[32],
        (2560, 1440),
    ),
    tower(
        "pc-4060",
        "PC, GeForce RTX 4060",
        "NVIDIA GeForce RTX 4060",
        16,
        &[16, 32],
        FULL_HD,
    ),
    tower(
        "pc-3060",
        "PC, GeForce RTX 3060",
        "NVIDIA GeForce RTX 3060",
        12,
        &[16, 32],
        FULL_HD,
    ),
    tower(
        "pc-1660",
        "PC, GeForce GTX 1660 SUPER",
        "NVIDIA GeForce GTX 1660 SUPER",
        12,
        &[16],
        FULL_HD,
    ),
    tower(
        "pc-1050",
        "PC, GeForce GTX 1050 Ti",
        "NVIDIA GeForce GTX 1050 Ti",
        4,
        &[8, 16],
        FULL_HD,
    ),
    tower(
        "pc-7800",
        "PC, Radeon RX 7800 XT",
        "AMD Radeon RX 7800 XT",
        16,
        &[32],
        (2560, 1440),
    ),
    tower(
        "pc-6600",
        "PC, Radeon RX 6600",
        "AMD Radeon RX 6600",
        12,
        &[16],
        FULL_HD,
    ),
    tower(
        "pc-office",
        "PC, Intel UHD 630",
        "Intel(R) UHD Graphics 630",
        6,
        &[8, 16],
        FULL_HD,
    ),
];

/// All computers of the `kind`. Of Macs only those with a processor like the one here.
fn all_ready(kind: DeviceKind, computer: &Computer) -> &'static [Ready] {
    match kind {
        DeviceKind::This | DeviceKind::Android | DeviceKind::Iphone => &[],
        DeviceKind::Mac if computer.os.family == OsFamily::Macos => &APPLE_MACS,
        DeviceKind::Mac => &INTEL_MACS,
        DeviceKind::Windows | DeviceKind::Linux => &PCS,
    }
}

/// Those this computer can pass for.
fn fitting_ready(kind: DeviceKind, engine: &EngineId, computer: &Computer) -> Vec<&'static Ready> {
    let is_chrome = *engine == EngineId::ALIASMODE;
    let screens = screens(kind, engine, computer);
    let real_memory = computer.memory_gb.unwrap_or(16);
    let fits = |ready: &&Ready| {
        // In Firefox any of them may stand beside another monitor.
        let has_screen = !is_chrome || screens.contains(&size(ready.screen));
        let has_memory = !is_chrome
            || fitting_memory(kind, real_memory).any(|size| ready.memory.contains(&size));
        ready.cores <= computer.cores
            && has_screen
            && has_memory
            && ready_gpu(ready, kind, engine, computer).is_some()
    };
    all_ready(kind, computer).iter().filter(fits).collect()
}

fn known_ready(kind: DeviceKind, code: &str, computer: &Computer) -> Option<&'static Ready> {
    let mut all = all_ready(kind, computer).iter();
    all.find(|ready| ready.code == code)
}

/// `None`: this browser knows no such card on such a device.
fn ready_gpu(
    ready: &Ready,
    kind: DeviceKind,
    engine: &EngineId,
    computer: &Computer,
) -> Option<Gpu> {
    let is_chrome = *engine == EngineId::ALIASMODE;
    if kind == DeviceKind::Mac {
        return Some(mac_gpu(ready.card, is_chrome));
    }
    let card = CARDS.iter().find(|card| card.name == ready.card.1)?;
    if kind == DeviceKind::Linux && is_chrome {
        return linux_cards()
            .any(|known| known.name == card.name)
            .then(|| linux_gpu(card));
    }
    fitting_gpu(&windows_gpu(card), kind, engine, computer)
}

/// Whether the profile is still the computer its model says, after a change by hand.
pub fn is_ready(
    device: &Device,
    cores: Option<u16>,
    engine: &EngineId,
    computer: &Computer,
) -> bool {
    known_ready(device.kind, &device.model, computer).is_some_and(|ready| {
        let gpu = ready_gpu(ready, device.kind, engine, computer);
        gpu.as_ref() == Some(&device.gpu)
            && cores == Some(ready.cores.min(computer.cores))
            && (*engine != EngineId::ALIASMODE || device.density == ready.density)
    })
}

/// The cores of the processor in this model; `None`: any will do.
pub fn cores_of_model(kind: DeviceKind, code: &str, computer: &Computer) -> Option<u16> {
    let ready = known_ready(kind, code, computer)?;
    Some(ready.cores.min(computer.cores))
}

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
    /// As Chrome rounds it, never more than 8 on a phone. 0: Safari, which does not tell it.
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

/// What every iPhone says of its card.
const APPLE_GPU: (&str, &str) = ("Apple Inc.", "Apple GPU");
const IPHONE_VERSIONS: [&str; 3] = ["26.2", "26.1", "26.0"];

const fn iphone(code: &'static str, name: &'static str, screen: (u32, u32), density: u16) -> Phone {
    Phone {
        name,
        code,
        screen,
        density,
        gpu: APPLE_GPU,
        // Safari rounds them down.
        cores: 4,
        memory: 0,
        versions: &IPHONE_VERSIONS,
    }
}

/// The codes are for us: an iPhone tells nobody which one it is.
const IPHONES: [Phone; 14] = [
    iphone("iphone-17-pro-max", "iPhone 17 Pro Max", (440, 956), 30_000),
    iphone("iphone-17-pro", "iPhone 17 Pro", (402, 874), 30_000),
    iphone("iphone-air", "iPhone Air", (420, 912), 30_000),
    iphone("iphone-17", "iPhone 17", (402, 874), 30_000),
    iphone("iphone-16-pro-max", "iPhone 16 Pro Max", (440, 956), 30_000),
    iphone("iphone-16-pro", "iPhone 16 Pro", (402, 874), 30_000),
    iphone("iphone-16-plus", "iPhone 16 Plus", (430, 932), 30_000),
    iphone("iphone-16", "iPhone 16", (393, 852), 30_000),
    iphone("iphone-16e", "iPhone 16e", (390, 844), 30_000),
    iphone("iphone-15-pro", "iPhone 15 Pro", (393, 852), 30_000),
    iphone("iphone-15", "iPhone 15", (393, 852), 30_000),
    iphone("iphone-14", "iPhone 14", (390, 844), 30_000),
    iphone("iphone-13", "iPhone 13", (390, 844), 30_000),
    iphone("iphone-se", "iPhone SE (2022)", (375, 667), 20_000),
];

fn phones(kind: DeviceKind) -> &'static [Phone] {
    if kind == DeviceKind::Iphone {
        &IPHONES
    } else {
        &PHONES
    }
}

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

fn mac_gpu((maker, card): (&str, &str), is_chrome: bool) -> Gpu {
    if is_chrome {
        return Gpu {
            vendor: format!("Google Inc. ({maker})"),
            renderer: format!("ANGLE ({maker}, ANGLE Metal Renderer: {card}, Unspecified Version)"),
        };
    }
    // Firefox tells only a class of cards, and calls every chip of Apple by the first.
    let (vendor, renderer) = match maker {
        AMD => ("ATI Technologies Inc.", "Radeon R9 200 Series, or similar"),
        INTEL => ("Intel Inc.", "Intel(R) HD Graphics 400, or similar"),
        _ => ("Apple", "Apple M1, or similar"),
    };
    Gpu {
        vendor: vendor.into(),
        renderer: renderer.into(),
    }
}

fn phone_gpu(phone: &Phone) -> Gpu {
    Gpu {
        vendor: phone.gpu.0.into(),
        renderer: phone.gpu.1.into(),
    }
}

/// The graphics cards such a device may have, without repetitions.
pub fn gpus(kind: DeviceKind, engine: &EngineId, computer: &Computer) -> Vec<Gpu> {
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
        DeviceKind::Mac => all_ready(kind, computer)
            .iter()
            .map(|mac| mac_gpu(mac.card, is_chrome))
            .collect(),
        DeviceKind::Android | DeviceKind::Iphone => phones(kind).iter().map(phone_gpu).collect(),
    };
    let mut names = BTreeSet::new();
    gpus.retain(|gpu| names.insert(gpu.name().to_owned()));
    gpus
}

/// A graphics card some other program tells of, in the words of this browser. `None`: this
/// device cannot have it.
pub fn fitting_gpu(
    gpu: &Gpu,
    kind: DeviceKind,
    engine: &EngineId,
    computer: &Computer,
) -> Option<Gpu> {
    let has = |words: &[&str]| words.iter().any(|word| gpu.renderer.contains(word));
    let is_phones = has(&["Adreno", "Mali", "Xclipse", "PowerVR"]);
    let is_class = has(&["or similar"]);
    if *engine != EngineId::ALIASMODE {
        // Firefox tells only a class of cards, so the class of this one is looked for.
        let class = [("Apple", "Apple"), ("NVIDIA", "NVIDIA"), ("Intel", "Intel")];
        let class = class.iter().find(|(word, _)| has(&[word]));
        let class = class.map_or("Radeon", |(_, class)| class);
        let known = gpus(kind, engine, computer);
        return known.into_iter().find(|gpu| gpu.renderer.contains(class));
    }
    let fits = match kind {
        DeviceKind::This => false,
        DeviceKind::Windows => has(&["Direct3D11"]),
        // The processor shows whether a chip of Apple can be there.
        DeviceKind::Mac => {
            has(&["Metal"]) && has(&["(Apple,"]) == (computer.os.family == OsFamily::Macos)
        }
        DeviceKind::Linux => has(&["Vulkan", "OpenGL"]) && !is_phones,
        DeviceKind::Android => is_phones,
        DeviceKind::Iphone => gpu.renderer == APPLE_GPU.1,
    };
    (fits && !is_class && gpu.is_sane()).then(|| gpu.clone())
}

/// The models a device of the `kind` can be on this computer.
pub fn models(kind: DeviceKind, engine: &EngineId, computer: &Computer) -> Vec<Model> {
    let model = |code: &str, name: &str| Model {
        code: code.into(),
        name: name.into(),
    };
    if kind.is_phone() {
        let phones = phones(kind).iter();
        return phones.map(|phone| model(phone.code, phone.name)).collect();
    }
    let ready = fitting_ready(kind, engine, computer).into_iter();
    ready.map(|ready| model(ready.code, ready.name)).collect()
}

/// The versions of the system, the newest first. `model`: of this phone.
pub fn systems(kind: DeviceKind, model: &str, computer: &Computer) -> Vec<String> {
    let versions: &[&str] = match kind {
        DeviceKind::Mac => {
            known_ready(kind, model, computer).map_or(&MAC_VERSIONS, |ready| ready.versions)
        }
        DeviceKind::This | DeviceKind::Linux => &[],
        DeviceKind::Windows => &WINDOWS_VERSIONS,
        DeviceKind::Iphone => &IPHONE_VERSIONS,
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
        DeviceKind::This | DeviceKind::Android | DeviceKind::Iphone => Vec::new(),
        DeviceKind::Windows | DeviceKind::Linux => vec![10_000, 12_500, 15_000, 17_500, 20_000],
        DeviceKind::Mac => vec![10_000, 20_000],
    }
}

/// The screens of such devices that this computer can show.
pub fn screens(kind: DeviceKind, engine: &EngineId, computer: &Computer) -> Vec<ScreenSize> {
    let mut screens = all_screens(kind, engine, computer);
    let real = computer.monitor.map(Monitor::css_size);
    // The window of a phone is smaller than any monitor.
    if let Some(real) = real.filter(|_| !kind.is_phone()) {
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
        _ => false,
    };
    let mut screens: Vec<ScreenSize> = if kind.is_phone() {
        phones(kind)
            .iter()
            .map(|phone| size(phone.screen))
            .collect()
    } else if is_macbook {
        let macs = all_ready(DeviceKind::Mac, computer).iter();
        macs.map(|mac| size(mac.screen)).collect()
    } else {
        SCREENS.into_iter().map(size).collect()
    };
    screens.sort_unstable_by_key(|screen| (screen.width, screen.height));
    screens.dedup();
    screens
}

/// The phone `code` with this version of its system, or with the newest one.
pub fn phone(
    kind: DeviceKind,
    code: &str,
    version: Option<&str>,
    battery: Option<u8>,
) -> Option<Drawn> {
    let phone = phones(kind).iter().find(|phone| phone.code == code)?;
    let known = version.filter(|version| phone.versions.contains(version));
    Some(Drawn {
        device: Device {
            kind,
            model: phone.code.into(),
            gpu: phone_gpu(phone),
            density: phone.density,
            battery,
            cameras: 2,
            microphones: 1,
        },
        os: Os {
            family: kind.family()?,
            version: known.or(phone.versions.first().copied())?.into(),
        },
        screen: size(phone.screen),
        cores: phone.cores,
        memory: phone.memory,
        fonts: fonts::phone_fonts(kind),
    })
}

/// Nobody works long with an empty battery, and few pull the plug at a full one.
fn charge(draw: &mut Draw) -> Option<u8> {
    u8::try_from(35 + draw.below(63)).ok()
}

/// The screens to draw from, and how dense the real one is.
fn drawable(kind: DeviceKind, engine: &EngineId, computer: &Computer) -> (Vec<ScreenSize>, u16) {
    let mut screens = screens(kind, engine, computer);
    if screens.is_empty() {
        // The monitor is smaller than any of them.
        screens = all_screens(kind, engine, computer);
        screens.truncate(1);
    }
    let percent = computer
        .monitor
        .map_or(100, |monitor| monitor.scale_percent);
    (screens, u16::try_from(percent * 100).unwrap_or(10_000))
}

/// The computer of the `kind` that is called `code`.
pub fn model(
    kind: DeviceKind,
    code: &str,
    engine: &EngineId,
    computer: &Computer,
    draw: &mut Draw,
) -> Option<Drawn> {
    let ready = known_ready(kind, code, computer)?;
    whole(ready, kind, engine, computer, draw)
}

/// A ready computer with everything about it.
fn whole(
    ready: &Ready,
    kind: DeviceKind,
    engine: &EngineId,
    computer: &Computer,
    draw: &mut Draw,
) -> Option<Drawn> {
    let is_chrome = *engine == EngineId::ALIASMODE;
    let (screens, real_density) = drawable(kind, engine, computer);
    let versions = systems(kind, ready.code, computer);
    let version = versions.get(draw.below(versions.len())).cloned();
    let version = version.unwrap_or_default();
    let real_memory = computer.memory_gb.unwrap_or(16);
    let can_tell: Vec<u16> = fitting_memory(kind, real_memory).collect();
    let sold = ready.memory.iter().filter(|size| can_tell.contains(size));
    let sold: Vec<u16> = sold.copied().collect();
    // An old computer has less than any of them.
    let memory = sold
        .get(draw.below(sold.len()))
        .or(can_tell.last())
        .copied();
    let own = size(ready.screen);
    let (screen, density) = if is_chrome {
        let screen = screens.contains(&own).then_some(own);
        (screen.or(screens.last().copied())?, ready.density)
    } else {
        // Firefox shows how dense the real screen is, so this one is a monitor beside it.
        let large = screens.iter().filter(|screen| screen.width >= 1600);
        let large: Vec<&ScreenSize> = large.collect();
        let screen = large.get(draw.below(large.len())).copied();
        (*screen.or(screens.last())?, real_density)
    };
    let inputs = if ready.has_camera {
        (1, 1)
    } else {
        // Whoever has a camera on the desk has a microphone in it.
        [(0, 0), (0, 1), (1, 1)][draw.below(3)]
    };
    Some(Drawn {
        fonts: fonts::device_fonts(kind, &version, engine, computer),
        device: Device {
            kind,
            model: ready.code.into(),
            gpu: ready_gpu(ready, kind, engine, computer)?,
            density,
            battery: ready.is_laptop.then(|| charge(draw)).flatten(),
            cameras: inputs.0,
            microphones: inputs.1,
        },
        os: Os {
            family: kind.family()?,
            version,
        },
        screen,
        cores: ready.cores,
        memory: memory.unwrap_or(4),
    })
}

/// Draws a device of the `kind`. `None`: this computer needs no drawing.
pub fn draw(
    kind: DeviceKind,
    engine: &EngineId,
    computer: &Computer,
    draw: &mut Draw,
) -> Option<Drawn> {
    let family = kind.family()?;
    if kind.is_phone() {
        let phones = phones(kind);
        let one = phones.get(draw.below(phones.len()))?;
        let version = one.versions.get(draw.below(one.versions.len()));
        return phone(kind, one.code, version.copied(), charge(draw));
    }
    if kind == DeviceKind::Mac {
        let fitting = fitting_ready(kind, engine, computer);
        let mac = fitting.get(draw.below(fitting.len())).copied();
        let smallest = || all_ready(kind, computer).iter().min_by_key(|mac| mac.cores);
        return whole(mac.or_else(smallest)?, kind, engine, computer, draw);
    }
    let is_chrome = *engine == EngineId::ALIASMODE;
    let (screens, real_density) = drawable(kind, engine, computer);
    let systems = systems(kind, "", computer);
    let version = systems.get(draw.below(systems.len())).cloned();
    // Nobody knows it: what most computers have.
    let real_memory = computer.memory_gb.unwrap_or(16);
    let (gpu, cores, memory, screen, density, is_laptop) = {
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
        let gpu = fitting_gpu(&gpu, kind, engine, computer)?;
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
        for phone in PHONES.iter().chain(&IPHONES) {
            assert!(!phone.versions.is_empty(), "{}", phone.name);
            assert!(
                phone.screen.0 < 500 && phone.screen.1 > 600,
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
    fn a_ready_computer_is_one_people_have() {
        let all: Vec<&Ready> = APPLE_MACS.iter().chain(&INTEL_MACS).chain(&PCS).collect();
        let codes: BTreeSet<&str> = all.iter().map(|ready| ready.code).collect();
        assert_eq!(codes.len(), all.len());
        for ready in &PCS {
            let card = CARDS.iter().find(|card| card.name == ready.card.1);
            let card = card.unwrap();
            assert_eq!(card.is_laptop, ready.is_laptop, "{}", ready.name);
            assert!(
                (card.cores.0..=card.cores.1).contains(&ready.cores),
                "{}",
                ready.name
            );
            assert!(SCREENS.contains(&ready.screen), "{}", ready.name);
        }
        for mac in &APPLE_MACS {
            assert_eq!(mac.card.0, APPLE);
        }
        for mac in &INTEL_MACS {
            assert_ne!(mac.card.0, APPLE);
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
