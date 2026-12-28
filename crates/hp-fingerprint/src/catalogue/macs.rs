//! The computers of Apple.

use super::{AMD, APPLE, Form, Graphics, INTEL, Ready, Shown};

/// Of December 2026: the last ones of every system Apple still repairs, and the one before.
pub const VERSIONS: [&str; 4] = ["27.3.1", "27.3", "26.7.5", "15.8.5"];
/// They came out with macOS 26 and take nothing older.
const SINCE_26: [&str; 3] = ["27.3.1", "27.3", "26.7.5"];
/// The last systems of Macs with a processor of Intel: that of the latest, of most and of the oldest.
const UNTIL_26: [&str; 2] = ["26.7.5", "15.8.5"];
const UNTIL_15: [&str; 2] = ["15.8.5", "14.8.10"];
const UNTIL_14: [&str; 1] = ["14.8.10"];

const AIR: &str = "MacBook Air";
const PRO: &str = "MacBook Pro";
const IMAC: &str = "iMac";
const MINI: &str = "Mac mini";
const STUDIO: &str = "Mac Studio";

/// As macOS sets them up.
const RETINA_13: Shown = Shown::new(1440, 900, 20_000);
const AIR_13: Shown = Shown::new(1470, 956, 20_000);
const AIR_15: Shown = Shown::new(1710, 1107, 20_000);
const PRO_14: Shown = Shown::new(1512, 982, 20_000);
const PRO_15: Shown = Shown::new(1680, 1050, 20_000);
const PRO_16: Shown = Shown::new(1728, 1117, 20_000);
const PRO_16_INTEL: Shown = Shown::new(1792, 1120, 20_000);
const IMAC_21: Shown = Shown::new(2048, 1152, 20_000);
const IMAC_24: Shown = Shown::new(2240, 1260, 20_000);
const IMAC_27: Shown = Shown::new(2560, 1440, 20_000);
/// A monitor somebody has put beside it.
const FHD: Shown = Shown::new(1920, 1080, 10_000);
const UHD: Shown = Shown::new(1920, 1080, 20_000);

const fn mac(
    code: &'static str,
    maker: &'static str,
    name: &'static str,
    chip: (&'static str, &'static str),
    cores: &'static [u16],
    memory: &'static [u16],
    shown: Shown,
) -> Ready {
    Ready {
        code,
        maker,
        name,
        graphics: Graphics::Built(chip.0, chip.1),
        cores,
        memory,
        shown,
        form: Form::Laptop,
        versions: &VERSIONS,
    }
}

const fn with(versions: &'static [&'static str], ready: Ready) -> Ready {
    Ready { versions, ..ready }
}

const fn imac(ready: Ready) -> Ready {
    Ready {
        form: Form::AllInOne,
        ..ready
    }
}

const fn box_of(ready: Ready) -> Ready {
    Ready {
        form: Form::Desktop,
        ..ready
    }
}

#[rustfmt::skip] // One device a line.
pub const WITH_APPLE: [Ready; 41] = [
    mac("air-13-m1", AIR, "13 (M1, 2020)", (APPLE, "Apple M1"), &[8], &[8, 16], RETINA_13),
    mac("air-13-m2", AIR, "13 (M2, 2022)", (APPLE, "Apple M2"), &[8], &[8, 16], AIR_13),
    mac("air-15-m2", AIR, "15 (M2, 2023)", (APPLE, "Apple M2"), &[8], &[8, 16], AIR_15),
    mac("air-13-m3", AIR, "13 (M3, 2024)", (APPLE, "Apple M3"), &[8], &[8, 16], AIR_13),
    mac("air-15-m3", AIR, "15 (M3, 2024)", (APPLE, "Apple M3"), &[8], &[8, 16], AIR_15),
    mac("air-13-m4", AIR, "13 (M4, 2025)", (APPLE, "Apple M4"), &[10], &[16, 32], AIR_13),
    mac("air-15-m4", AIR, "15 (M4, 2025)", (APPLE, "Apple M4"), &[10], &[16, 32], AIR_15),

    mac("pro-13-m1", PRO, "13 (M1, 2020)", (APPLE, "Apple M1"), &[8], &[8, 16], RETINA_13),
    mac("pro-13-m2", PRO, "13 (M2, 2022)", (APPLE, "Apple M2"), &[8], &[8, 16], RETINA_13),
    mac("pro-14-m1-pro", PRO, "14 (M1 Pro, 2021)", (APPLE, "Apple M1 Pro"), &[8, 10], &[16, 32], PRO_14),
    mac("pro-14-m1-max", PRO, "14 (M1 Max, 2021)", (APPLE, "Apple M1 Max"), &[10], &[32], PRO_14),
    mac("pro-14-m2-pro", PRO, "14 (M2 Pro, 2023)", (APPLE, "Apple M2 Pro"), &[10, 12], &[16, 32], PRO_14),
    mac("pro-14-m2-max", PRO, "14 (M2 Max, 2023)", (APPLE, "Apple M2 Max"), &[12], &[32], PRO_14),
    mac("pro-14-m3", PRO, "14 (M3, 2023)", (APPLE, "Apple M3"), &[8], &[8, 16], PRO_14),
    mac("pro-14-m3-pro", PRO, "14 (M3 Pro, 2023)", (APPLE, "Apple M3 Pro"), &[11, 12], &[16, 32], PRO_14),
    mac("pro-14-m3-max", PRO, "14 (M3 Max, 2023)", (APPLE, "Apple M3 Max"), &[14, 16], &[32], PRO_14),
    mac("pro-14-m4", PRO, "14 (M4, 2024)", (APPLE, "Apple M4"), &[10], &[16, 32], PRO_14),
    mac("pro-14-m4-pro", PRO, "14 (M4 Pro, 2024)", (APPLE, "Apple M4 Pro"), &[12, 14], &[16, 32], PRO_14),
    mac("pro-14-m4-max", PRO, "14 (M4 Max, 2024)", (APPLE, "Apple M4 Max"), &[14, 16], &[32], PRO_14),
    with(&SINCE_26, mac("pro-14-m5", PRO, "14 (M5, 2025)", (APPLE, "Apple M5"), &[10], &[16, 32], PRO_14)),
    mac("pro-16-m1-pro", PRO, "16 (M1 Pro, 2021)", (APPLE, "Apple M1 Pro"), &[10], &[16, 32], PRO_16),
    mac("pro-16-m1-max", PRO, "16 (M1 Max, 2021)", (APPLE, "Apple M1 Max"), &[10], &[32], PRO_16),
    mac("pro-16-m2-pro", PRO, "16 (M2 Pro, 2023)", (APPLE, "Apple M2 Pro"), &[12], &[16, 32], PRO_16),
    mac("pro-16-m2-max", PRO, "16 (M2 Max, 2023)", (APPLE, "Apple M2 Max"), &[12], &[32], PRO_16),
    mac("pro-16-m3-pro", PRO, "16 (M3 Pro, 2023)", (APPLE, "Apple M3 Pro"), &[12], &[16, 32], PRO_16),
    mac("pro-16-m3-max", PRO, "16 (M3 Max, 2023)", (APPLE, "Apple M3 Max"), &[14, 16], &[32], PRO_16),
    mac("pro-16-m4-pro", PRO, "16 (M4 Pro, 2024)", (APPLE, "Apple M4 Pro"), &[14], &[16, 32], PRO_16),
    mac("pro-16-m4-max", PRO, "16 (M4 Max, 2024)", (APPLE, "Apple M4 Max"), &[14, 16], &[32], PRO_16),

    imac(mac("imac-24-m1", IMAC, "24 (M1, 2021)", (APPLE, "Apple M1"), &[8], &[8, 16], IMAC_24)),
    imac(mac("imac-24-m3", IMAC, "24 (M3, 2023)", (APPLE, "Apple M3"), &[8], &[8, 16], IMAC_24)),
    imac(mac("imac-24-m4", IMAC, "24 (M4, 2024)", (APPLE, "Apple M4"), &[8, 10], &[16, 32], IMAC_24)),

    box_of(mac("mini-m1", MINI, "(M1, 2020)", (APPLE, "Apple M1"), &[8], &[8, 16], FHD)),
    box_of(mac("mini-m2", MINI, "(M2, 2023)", (APPLE, "Apple M2"), &[8], &[8, 16], FHD)),
    box_of(mac("mini-m2-pro", MINI, "(M2 Pro, 2023)", (APPLE, "Apple M2 Pro"), &[10, 12], &[16, 32], UHD)),
    box_of(mac("mini-m4", MINI, "(M4, 2024)", (APPLE, "Apple M4"), &[10], &[16, 32], FHD)),
    box_of(mac("mini-m4-pro", MINI, "(M4 Pro, 2024)", (APPLE, "Apple M4 Pro"), &[12, 14], &[16, 32], UHD)),
    box_of(mac("studio-m1-max", STUDIO, "(M1 Max, 2022)", (APPLE, "Apple M1 Max"), &[10], &[32], UHD)),
    box_of(mac("studio-m1-ultra", STUDIO, "(M1 Ultra, 2022)", (APPLE, "Apple M1 Ultra"), &[20], &[32], UHD)),
    box_of(mac("studio-m2-max", STUDIO, "(M2 Max, 2023)", (APPLE, "Apple M2 Max"), &[12], &[32], UHD)),
    box_of(mac("studio-m2-ultra", STUDIO, "(M2 Ultra, 2023)", (APPLE, "Apple M2 Ultra"), &[24], &[32], UHD)),
    box_of(mac("studio-m4-max", STUDIO, "(M4 Max, 2025)", (APPLE, "Apple M4 Max"), &[14, 16], &[32], UHD)),
];

/// For computers with a processor of Intel or AMD.
#[rustfmt::skip] // One device a line.
pub const WITH_INTEL: [Ready; 19] = [
    with(&UNTIL_15, mac("air-13-2020", AIR, "13 (Intel i5, 2020)", (INTEL, "Intel(R) Iris(TM) Plus Graphics"), &[8], &[8, 16], RETINA_13)),
    with(&UNTIL_15, mac("air-13-2020-i3", AIR, "13 (Intel i3, 2020)", (INTEL, "Intel(R) Iris(TM) Plus Graphics"), &[4], &[8], RETINA_13)),
    with(&UNTIL_14, mac("air-13-2019", AIR, "13 (Intel i5, 2019)", (INTEL, "Intel(R) UHD Graphics 617"), &[4], &[8, 16], RETINA_13)),

    with(&UNTIL_26, mac("pro-13-2020", PRO, "13 (Intel i5, 2020)", (INTEL, "Intel(R) Iris(TM) Plus Graphics"), &[8], &[16, 32], RETINA_13)),
    with(&UNTIL_15, mac("pro-13-2019", PRO, "13 (Intel i5, 2019)", (INTEL, "Intel(R) Iris(TM) Plus Graphics 645"), &[8], &[8, 16], RETINA_13)),
    with(&UNTIL_15, mac("pro-13-2018", PRO, "13 (Intel i5, 2018)", (INTEL, "Intel(R) Iris(TM) Plus Graphics 655"), &[8], &[8, 16], RETINA_13)),
    with(&UNTIL_15, mac("pro-15-2019", PRO, "15 (Intel i7, 2019)", (AMD, "AMD Radeon Pro 555X"), &[12], &[16], PRO_15)),
    with(&UNTIL_15, mac("pro-15-2019-i9", PRO, "15 (Intel i9, 2019)", (AMD, "AMD Radeon Pro 560X"), &[16], &[16, 32], PRO_15)),
    with(&UNTIL_15, mac("pro-15-2018", PRO, "15 (Intel i7, 2018)", (AMD, "AMD Radeon Pro 560X"), &[12], &[16, 32], PRO_15)),
    with(&UNTIL_26, mac("pro-16-2019", PRO, "16 (Intel i7, 2019)", (AMD, "AMD Radeon Pro 5300M"), &[12], &[16, 32], PRO_16_INTEL)),
    with(&UNTIL_26, mac("pro-16-2019-i9", PRO, "16 (Intel i9, 2019)", (AMD, "AMD Radeon Pro 5500M"), &[16], &[16, 32], PRO_16_INTEL)),

    imac(with(&UNTIL_15, mac("imac-21-2019", IMAC, "21.5 (Intel i5, 2019)", (AMD, "AMD Radeon Pro 560X"), &[6], &[8, 16], IMAC_21))),
    imac(with(&UNTIL_15, mac("imac-27-2019", IMAC, "27 (Intel i5, 2019)", (AMD, "AMD Radeon Pro 575X"), &[6], &[8, 16], IMAC_27))),
    imac(with(&UNTIL_15, mac("imac-27-2019-i9", IMAC, "27 (Intel i9, 2019)", (AMD, "AMD Radeon Pro 580X"), &[16], &[16, 32], IMAC_27))),
    imac(with(&UNTIL_26, mac("imac-27-2020-i5", IMAC, "27 (Intel i5, 2020)", (AMD, "AMD Radeon Pro 5300"), &[12], &[8, 16], IMAC_27))),
    imac(with(&UNTIL_26, mac("imac-27-2020", IMAC, "27 (Intel i7, 2020)", (AMD, "AMD Radeon Pro 5500 XT"), &[16], &[8, 16, 32], IMAC_27))),
    imac(with(&UNTIL_26, mac("imac-27-2020-xt", IMAC, "27 (Radeon Pro 5700 XT, 2020)", (AMD, "AMD Radeon Pro 5700 XT"), &[16, 20], &[16, 32], IMAC_27))),

    box_of(with(&UNTIL_15, mac("mini-2018", MINI, "(Intel i5, 2018)", (INTEL, "Intel(R) UHD Graphics 630"), &[6], &[8, 16], FHD))),
    box_of(with(&UNTIL_15, mac("mini-2018-i7", MINI, "(Intel i7, 2018)", (INTEL, "Intel(R) UHD Graphics 630"), &[12], &[8, 16, 32], FHD))),
];
