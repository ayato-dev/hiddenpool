//! The graphics cards of computers with Windows and Linux.

use super::{AMD, INTEL, NVIDIA};

#[derive(Debug, Clone, Copy)]
pub struct Card {
    pub maker: &'static str,
    /// In the words of its driver for Windows.
    pub name: &'static str,
    /// What Mesa calls it. Empty: with Linux it needs another driver.
    pub mesa: &'static str,
    /// The number of the device on the bus.
    pub id: u16,
    /// The fewest and the most threads of the processors it is sold with.
    pub cores: (u16, u16),
    pub is_in_laptops: bool,
    /// Whether it is part of a processor of the seventh generation or older: Windows 11 does not
    /// take those.
    pub is_before_11: bool,
}

const fn desktop(maker: &'static str, name: &'static str, id: u16, cores: (u16, u16)) -> Card {
    Card {
        maker,
        name,
        mesa: "",
        id,
        cores,
        is_in_laptops: false,
        is_before_11: false,
    }
}

const fn laptop(maker: &'static str, name: &'static str, id: u16, cores: (u16, u16)) -> Card {
    Card {
        is_in_laptops: true,
        ..desktop(maker, name, id, cores)
    }
}

const fn old(card: Card) -> Card {
    Card {
        is_before_11: true,
        ..card
    }
}

const fn with_mesa(mesa: &'static str, card: Card) -> Card {
    Card { mesa, ..card }
}

/// The numbers are those of the PCI ID Repository. One name may have several: each is for other
/// processors.
#[rustfmt::skip] // One card a line.
pub const CARDS: [Card; 98] = [
    desktop(NVIDIA, "NVIDIA GeForce GTX 750 Ti", 0x1380, (4, 8)),
    desktop(NVIDIA, "NVIDIA GeForce GTX 960", 0x1401, (4, 8)),
    desktop(NVIDIA, "NVIDIA GeForce GTX 970", 0x13C2, (4, 12)),
    desktop(NVIDIA, "NVIDIA GeForce GT 1030", 0x1D01, (4, 12)),
    desktop(NVIDIA, "NVIDIA GeForce GTX 1050 Ti", 0x1C82, (4, 12)),
    desktop(NVIDIA, "NVIDIA GeForce GTX 1060 3GB", 0x1C02, (4, 12)),
    desktop(NVIDIA, "NVIDIA GeForce GTX 1060 6GB", 0x1C03, (4, 12)),
    desktop(NVIDIA, "NVIDIA GeForce GTX 1070", 0x1B81, (4, 16)),
    desktop(NVIDIA, "NVIDIA GeForce GTX 1080", 0x1B80, (8, 16)),
    desktop(NVIDIA, "NVIDIA GeForce GTX 1080 Ti", 0x1B06, (8, 16)),
    desktop(NVIDIA, "NVIDIA GeForce GTX 1650", 0x1F82, (6, 16)),
    desktop(NVIDIA, "NVIDIA GeForce GTX 1650 SUPER", 0x2187, (6, 12)),
    desktop(NVIDIA, "NVIDIA GeForce GTX 1660", 0x2184, (6, 16)),
    desktop(NVIDIA, "NVIDIA GeForce GTX 1660 SUPER", 0x21C4, (6, 16)),
    desktop(NVIDIA, "NVIDIA GeForce GTX 1660 Ti", 0x2182, (6, 16)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 2060", 0x1F08, (6, 16)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 2060 SUPER", 0x1F06, (6, 16)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 2070", 0x1F02, (6, 16)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 2070 SUPER", 0x1E84, (6, 16)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 2080 SUPER", 0x1E81, (8, 20)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 2080 Ti", 0x1E07, (8, 20)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 3050", 0x2507, (6, 20)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 3060", 0x2504, (6, 20)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 3060 Ti", 0x2489, (6, 20)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 3070", 0x2488, (6, 20)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 3070 Ti", 0x2482, (12, 24)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 3080", 0x2206, (12, 24)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 3080 Ti", 0x2208, (12, 32)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 3090", 0x2204, (12, 32)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 4060", 0x2882, (12, 32)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 4060 Ti", 0x2803, (12, 32)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 4070", 0x2786, (12, 32)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 4070 SUPER", 0x2783, (12, 32)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 4070 Ti", 0x2782, (12, 32)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 4070 Ti SUPER", 0x2705, (12, 32)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 4080", 0x2704, (16, 32)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 4080 SUPER", 0x2702, (16, 32)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 4090", 0x2684, (16, 32)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 5060", 0x2D05, (12, 32)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 5060 Ti", 0x2D04, (12, 32)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 5070", 0x2F04, (12, 32)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 5070 Ti", 0x2C05, (12, 32)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 5080", 0x2C02, (16, 32)),
    desktop(NVIDIA, "NVIDIA GeForce RTX 5090", 0x2B85, (16, 32)),
    laptop(NVIDIA, "NVIDIA GeForce GTX 1650", 0x1F99, (8, 12)),
    laptop(NVIDIA, "NVIDIA GeForce GTX 1650 Ti", 0x1F95, (8, 16)),
    laptop(NVIDIA, "NVIDIA GeForce GTX 1660 Ti", 0x2191, (8, 16)),
    laptop(NVIDIA, "NVIDIA GeForce RTX 2060", 0x1F11, (8, 16)),
    laptop(NVIDIA, "NVIDIA GeForce RTX 3050 Laptop GPU", 0x25A2, (8, 16)),
    laptop(NVIDIA, "NVIDIA GeForce RTX 3050 Ti Laptop GPU", 0x25A0, (8, 20)),
    laptop(NVIDIA, "NVIDIA GeForce RTX 3060 Laptop GPU", 0x2520, (8, 20)),
    laptop(NVIDIA, "NVIDIA GeForce RTX 3070 Laptop GPU", 0x249D, (12, 20)),
    laptop(NVIDIA, "NVIDIA GeForce RTX 3070 Ti Laptop GPU", 0x24A0, (16, 20)),
    laptop(NVIDIA, "NVIDIA GeForce RTX 4050 Laptop GPU", 0x28A1, (12, 20)),
    laptop(NVIDIA, "NVIDIA GeForce RTX 4060 Laptop GPU", 0x28E0, (12, 32)),
    laptop(NVIDIA, "NVIDIA GeForce RTX 4070 Laptop GPU", 0x2820, (16, 32)),
    laptop(NVIDIA, "NVIDIA GeForce RTX 4080 Laptop GPU", 0x27E0, (24, 32)),
    laptop(NVIDIA, "NVIDIA GeForce RTX 4090 Laptop GPU", 0x2757, (24, 32)),
    desktop(AMD, "Radeon RX 580 Series", 0x67DF, (4, 12)),
    desktop(AMD, "AMD Radeon RX 5500 XT", 0x7340, (6, 16)),
    desktop(AMD, "AMD Radeon RX 5700 XT", 0x731F, (6, 16)),
    desktop(AMD, "AMD Radeon RX 6600", 0x73FF, (6, 16)),
    desktop(AMD, "AMD Radeon RX 6650 XT", 0x73EF, (8, 16)),
    desktop(AMD, "AMD Radeon RX 6700 XT", 0x73DF, (6, 16)),
    desktop(AMD, "AMD Radeon RX 6800 XT", 0x73BF, (12, 24)),
    desktop(AMD, "AMD Radeon RX 7600", 0x7480, (12, 24)),
    desktop(AMD, "AMD Radeon RX 7800 XT", 0x747E, (12, 24)),
    desktop(AMD, "AMD Radeon RX 7900 XTX", 0x744C, (16, 32)),
    desktop(AMD, "AMD Radeon RX 9060 XT", 0x7590, (12, 24)),
    desktop(AMD, "AMD Radeon RX 9070 XT", 0x7550, (12, 32)),
    laptop(AMD, "AMD Radeon(TM) Vega 8 Graphics", 0x15D8, (8, 8)),
    laptop(AMD, "AMD Radeon(TM) Graphics", 0x1636, (6, 16)),
    laptop(AMD, "AMD Radeon(TM) Graphics", 0x164C, (8, 16)),
    laptop(AMD, "AMD Radeon(TM) Graphics", 0x1638, (12, 16)),
    laptop(AMD, "AMD Radeon(TM) Graphics", 0x15E7, (8, 16)),
    laptop(AMD, "AMD Radeon(TM) 610M", 0x1506, (8, 8)),
    laptop(AMD, "AMD Radeon 780M Graphics", 0x15BF, (16, 16)),
    with_mesa("Mesa Intel(R) HD Graphics 520 (SKL GT2)", old(laptop(INTEL, "Intel(R) HD Graphics 520", 0x1916, (4, 4)))),
    with_mesa("Mesa Intel(R) HD Graphics 620 (KBL GT2)", old(laptop(INTEL, "Intel(R) HD Graphics 620", 0x5916, (4, 4)))),
    with_mesa("Mesa Intel(R) UHD Graphics 620 (KBL GT2)", laptop(INTEL, "Intel(R) UHD Graphics 620", 0x5917, (8, 8))),
    with_mesa("Mesa Intel(R) UHD Graphics 620 (WHL GT2)", laptop(INTEL, "Intel(R) UHD Graphics 620", 0x3EA0, (8, 8))),
    with_mesa("Mesa Intel(R) UHD Graphics (CML GT2)", laptop(INTEL, "Intel(R) UHD Graphics", 0x9B41, (4, 8))),
    laptop(INTEL, "Intel(R) UHD Graphics", 0x9A78, (4, 4)),
    laptop(INTEL, "Intel(R) UHD Graphics", 0x46B3, (8, 8)),
    with_mesa("Mesa Intel(R) Xe Graphics (TGL GT2)", laptop(INTEL, "Intel(R) Iris(R) Xe Graphics", 0x9A49, (8, 8))),
    laptop(INTEL, "Intel(R) Iris(R) Xe Graphics", 0x46A8, (12, 12)),
    laptop(INTEL, "Intel(R) Iris(R) Xe Graphics", 0x46A6, (12, 20)),
    laptop(INTEL, "Intel(R) Iris(R) Xe Graphics", 0xA7A1, (12, 12)),
    laptop(INTEL, "Intel(R) Iris(R) Xe Graphics", 0xA7A0, (12, 20)),
    with_mesa("Mesa Intel(R) HD Graphics 530 (SKL GT2)", old(desktop(INTEL, "Intel(R) HD Graphics 530", 0x1912, (4, 8)))),
    with_mesa("Mesa Intel(R) HD Graphics 630 (KBL GT2)", old(desktop(INTEL, "Intel(R) HD Graphics 630", 0x5912, (4, 8)))),
    with_mesa("Mesa Intel(R) UHD Graphics 630 (CFL GT2)", desktop(INTEL, "Intel(R) UHD Graphics 630", 0x3E92, (4, 12))),
    with_mesa("Mesa Intel(R) UHD Graphics 630 (CML GT2)", desktop(INTEL, "Intel(R) UHD Graphics 630", 0x9BC5, (4, 20))),
    desktop(INTEL, "Intel(R) UHD Graphics 730", 0x4682, (8, 12)),
    desktop(INTEL, "Intel(R) UHD Graphics 730", 0x4692, (8, 12)),
    desktop(INTEL, "Intel(R) UHD Graphics 750", 0x4C8A, (12, 16)),
    desktop(INTEL, "Intel(R) UHD Graphics 770", 0x4680, (12, 24)),
    desktop(INTEL, "Intel(R) UHD Graphics 770", 0xA780, (20, 32)),
];

/// Firefox tells only a class of cards.
pub const FIREFOX_WINDOWS: [(&str, &str); 3] = [
    (NVIDIA, "NVIDIA GeForce GTX 980"),
    (AMD, "Radeon R9 200 Series"),
    (INTEL, "Intel(R) HD Graphics 400"),
];
pub const FIREFOX_LINUX: [(&str, &str); 3] = [
    ("NVIDIA Corporation", "NVIDIA GeForce GTX 980/PCIe/SSE2"),
    (AMD, "Radeon R9 200 Series"),
    (INTEL, "Intel(R) HD Graphics 400"),
];
