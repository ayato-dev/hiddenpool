//! Phones. Chrome never tells more than 8 GB on one, and Safari tells no memory at all.

use super::{Form, Graphics, Ready, Shown};

pub const ANDROID_VERSIONS: [&str; 3] = ["16", "15", "14"];
pub const IPHONE_VERSIONS: [&str; 3] = ["26.2", "26.1", "26.0"];

const ARM: &str = "ARM";
const QUALCOMM: &str = "Qualcomm";

/// By the points in a CSS pixel and the height in CSS pixels.
const X3_780: Shown = Shown::new(360, 780, 30_000);
const X3_800: Shown = Shown::new(360, 800, 30_000);
const X281_824: Shown = Shown::new(384, 824, 28_125);
const X281_832: Shown = Shown::new(384, 832, 28_125);
const X281_854: Shown = Shown::new(384, 854, 28_125);
const X275_851: Shown = Shown::new(393, 851, 27_500);
const X275_873: Shown = Shown::new(393, 873, 27_500);
const X262_915: Shown = Shown::new(412, 915, 26_250);
const X262_924: Shown = Shown::new(412, 924, 26_250);

/// `code` is what its browser tells sites. All of them have eight cores, but for a few of Google.
const fn android(
    code: &'static str,
    maker: &'static str,
    name: &'static str,
    chip: (&'static str, &'static str),
    memory: &'static [u16],
    shown: Shown,
    versions: &'static [&'static str],
) -> Ready {
    Ready {
        code,
        maker,
        name,
        graphics: Graphics::Built(chip.0, chip.1),
        cores: &[8],
        memory,
        shown,
        form: Form::Phone,
        versions,
    }
}

const fn nine_cores(ready: Ready) -> Ready {
    Ready {
        cores: &[9],
        ..ready
    }
}

/// The codes are for us: an iPhone tells nobody which one it is. What it has inside is the same in
/// the words of Safari, which rounds the cores down.
const fn iphone(code: &'static str, name: &'static str, shown: Shown) -> Ready {
    Ready {
        code,
        maker: "iPhone",
        name,
        graphics: Graphics::Built("Apple Inc.", "Apple GPU"),
        cores: &[4],
        memory: &[],
        shown,
        form: Form::Phone,
        versions: &IPHONE_VERSIONS,
    }
}

/// The codes are those Google Play knows. The code and the graphics card of a phone are put side by
/// side first of all, so here are only those with one card behind one code.
#[rustfmt::skip] // One device a line.
pub const ANDROID: [Ready; 98] = [
    android("Pixel 9a", "Google", "Pixel 9a", (ARM, "Mali-G715"), &[8], X262_924, &["16", "15"]),
    android("Pixel 9", "Google", "Pixel 9", (ARM, "Mali-G715"), &[8], X262_924, &["16", "15"]),
    nine_cores(android("Pixel 8", "Google", "Pixel 8", (ARM, "Mali-G715"), &[8], X262_915, &["16", "15", "14"])),
    nine_cores(android("Pixel 8a", "Google", "Pixel 8a", (ARM, "Mali-G715"), &[8], X262_915, &["16", "15", "14"])),
    android("Pixel 7", "Google", "Pixel 7", (ARM, "Mali-G710"), &[8], X262_915, &["16", "15", "14"]),
    android("Pixel 7a", "Google", "Pixel 7a", (ARM, "Mali-G710"), &[8], X262_915, &["16", "15", "14"]),
    android("Pixel 6", "Google", "Pixel 6", (ARM, "Mali-G78"), &[8], X262_915, &["16", "15", "14"]),
    android("Pixel 6a", "Google", "Pixel 6a", (ARM, "Mali-G78"), &[4], X262_915, &["16", "15", "14"]),
    android("Pixel 5", "Google", "Pixel 5", (QUALCOMM, "Adreno (TM) 620"), &[8], X275_851, &["14"]),
    android("Pixel 4a", "Google", "Pixel 4a", (QUALCOMM, "Adreno (TM) 618"), &[4], X275_851, &["13"]),

    android("SM-S938B", "Samsung", "Galaxy S25 Ultra", (QUALCOMM, "Adreno (TM) 830"), &[8], X281_832, &["16", "15"]),
    android("SM-S936B", "Samsung", "Galaxy S25+", (QUALCOMM, "Adreno (TM) 830"), &[8], X281_832, &["16", "15"]),
    android("SM-S931B", "Samsung", "Galaxy S25", (QUALCOMM, "Adreno (TM) 830"), &[8], X3_780, &["16", "15"]),
    android("SM-S928B", "Samsung", "Galaxy S24 Ultra", (QUALCOMM, "Adreno (TM) 750"), &[8], X281_832, &["16", "15", "14"]),
    android("SM-S926U", "Samsung", "Galaxy S24+ (US)", (QUALCOMM, "Adreno (TM) 750"), &[8], X281_832, &["16", "15", "14"]),
    android("SM-S921U", "Samsung", "Galaxy S24 (US)", (QUALCOMM, "Adreno (TM) 750"), &[8], X3_780, &["16", "15", "14"]),
    android("SM-S918B", "Samsung", "Galaxy S23 Ultra", (QUALCOMM, "Adreno (TM) 740"), &[8], X281_824, &["16", "15", "14"]),
    android("SM-S916B", "Samsung", "Galaxy S23+", (QUALCOMM, "Adreno (TM) 740"), &[8], X281_832, &["16", "15", "14"]),
    android("SM-S911B", "Samsung", "Galaxy S23", (QUALCOMM, "Adreno (TM) 740"), &[8], X3_780, &["16", "15", "14"]),
    android("SM-S908U", "Samsung", "Galaxy S22 Ultra (US)", (QUALCOMM, "Adreno (TM) 730"), &[8], X281_824, &["16", "15", "14"]),
    android("SM-S906U", "Samsung", "Galaxy S22+ (US)", (QUALCOMM, "Adreno (TM) 730"), &[8], X281_832, &["16", "15", "14"]),
    android("SM-S901U", "Samsung", "Galaxy S22 (US)", (QUALCOMM, "Adreno (TM) 730"), &[8], X3_780, &["16", "15", "14"]),
    android("SM-G998B", "Samsung", "Galaxy S21 Ultra", (ARM, "Mali-G78"), &[8], X281_854, &["15", "14"]),
    android("SM-G996B", "Samsung", "Galaxy S21+", (ARM, "Mali-G78"), &[8], X281_854, &["15", "14"]),
    android("SM-G991B", "Samsung", "Galaxy S21", (ARM, "Mali-G78"), &[8], X3_800, &["15", "14"]),
    android("SM-G990B", "Samsung", "Galaxy S21 FE", (QUALCOMM, "Adreno (TM) 660"), &[4, 8], X3_780, &["16", "15", "14"]),
    android("SM-G980F", "Samsung", "Galaxy S20", (ARM, "Mali-G77"), &[8], X3_800, &["13"]),
    android("SM-A736B", "Samsung", "Galaxy A73", (QUALCOMM, "Adreno (TM) 642L"), &[4, 8], X262_915, &["16", "15", "14"]),
    android("SM-A725F", "Samsung", "Galaxy A72", (QUALCOMM, "Adreno (TM) 618"), &[4, 8], X262_915, &["14", "13"]),
    android("SM-A715F", "Samsung", "Galaxy A71", (QUALCOMM, "Adreno (TM) 618"), &[4, 8], X262_915, &["13", "12"]),
    android("SM-A546B", "Samsung", "Galaxy A54", (ARM, "Mali-G68"), &[4, 8], X281_832, &["16", "15", "14"]),
    android("SM-A536B", "Samsung", "Galaxy A53", (ARM, "Mali-G68"), &[4, 8], X262_915, &["16", "15", "14"]),
    android("SM-A528B", "Samsung", "Galaxy A52s", (QUALCOMM, "Adreno (TM) 642L"), &[4, 8], X262_915, &["14"]),
    android("SM-A526B", "Samsung", "Galaxy A52 5G", (QUALCOMM, "Adreno (TM) 619"), &[4, 8], X262_915, &["14", "13"]),
    android("SM-A525F", "Samsung", "Galaxy A52", (QUALCOMM, "Adreno (TM) 618"), &[4, 8], X262_915, &["14", "13"]),
    android("SM-A515F", "Samsung", "Galaxy A51", (ARM, "Mali-G72"), &[4], X262_915, &["13", "12"]),
    android("SM-A366B", "Samsung", "Galaxy A36", (QUALCOMM, "Adreno (TM) 710"), &[4, 8], X281_832, &["16", "15"]),
    android("SM-A356B", "Samsung", "Galaxy A35", (ARM, "Mali-G68"), &[4, 8], X281_832, &["16", "15", "14"]),
    android("SM-A336B", "Samsung", "Galaxy A33", (ARM, "Mali-G68"), &[4, 8], X262_915, &["16", "15", "14"]),
    android("SM-A266B", "Samsung", "Galaxy A26", (ARM, "Mali-G68"), &[4, 8], X281_832, &["16", "15"]),
    android("SM-A256B", "Samsung", "Galaxy A25", (ARM, "Mali-G68"), &[4, 8], X281_832, &["16", "15", "14"]),
    android("SM-A245F", "Samsung", "Galaxy A24", (ARM, "Mali-G57 MC2"), &[4, 8], X281_832, &["16", "15", "14"]),
    android("SM-A165F", "Samsung", "Galaxy A16", (ARM, "Mali-G57 MC2"), &[4, 8], X281_832, &["16", "15", "14"]),
    android("SM-A156B", "Samsung", "Galaxy A15 5G", (ARM, "Mali-G57 MC2"), &[4, 8], X281_832, &["16", "15", "14"]),
    android("SM-A155F", "Samsung", "Galaxy A15", (ARM, "Mali-G57 MC2"), &[4, 8], X281_832, &["16", "15", "14"]),
    android("SM-A057F", "Samsung", "Galaxy A05s", (QUALCOMM, "Adreno (TM) 610"), &[4], X281_854, &["15", "14"]),
    android("SM-M526B", "Samsung", "Galaxy M52", (QUALCOMM, "Adreno (TM) 642L"), &[4, 8], X262_915, &["14", "13"]),

    android("24117RN76G", "Xiaomi", "Redmi Note 14", (ARM, "Mali-G57 MC2"), &[4, 8], X275_873, &["15", "14"]),
    android("23117RA68G", "Xiaomi", "Redmi Note 13 Pro", (ARM, "Mali-G57 MC2"), &[8], X275_873, &["15", "14"]),
    android("2312DRAABG", "Xiaomi", "Redmi Note 13 5G", (ARM, "Mali-G57 MC2"), &[4, 8], X275_873, &["15", "14"]),
    android("23129RAA4G", "Xiaomi", "Redmi Note 13", (QUALCOMM, "Adreno (TM) 610"), &[4, 8], X275_873, &["15", "14"]),
    android("22101316G", "Xiaomi", "Redmi Note 12 Pro 5G", (ARM, "Mali-G68 MC4"), &[4, 8], X275_873, &["14", "13"]),
    android("2209116AG", "Xiaomi", "Redmi Note 12 Pro", (QUALCOMM, "Adreno (TM) 618"), &[4, 8], X275_873, &["13", "12"]),
    android("23021RAAEG", "Xiaomi", "Redmi Note 12", (QUALCOMM, "Adreno (TM) 610"), &[4, 8], X275_873, &["15", "14"]),
    android("2201116SG", "Xiaomi", "Redmi Note 11 Pro 5G", (QUALCOMM, "Adreno (TM) 619"), &[4, 8], X275_873, &["13"]),
    android("2201116TG", "Xiaomi", "Redmi Note 11 Pro", (ARM, "Mali-G57 MC2"), &[4, 8], X275_873, &["13", "12"]),
    android("2201117TG", "Xiaomi", "Redmi Note 11", (QUALCOMM, "Adreno (TM) 610"), &[4], X275_873, &["13", "12"]),
    android("M2101K6G", "Xiaomi", "Redmi Note 10 Pro", (QUALCOMM, "Adreno (TM) 618"), &[4, 8], X275_873, &["13", "12"]),
    android("M2101K7AG", "Xiaomi", "Redmi Note 10", (QUALCOMM, "Adreno (TM) 612"), &[4], X275_873, &["13", "12"]),
    android("M2101K7BG", "Xiaomi", "Redmi Note 10S", (ARM, "Mali-G76 MC4"), &[4, 8], X275_873, &["13", "12"]),
    android("M2103K19G", "Xiaomi", "Redmi Note 10 5G", (ARM, "Mali-G57 MC2"), &[4], X275_873, &["13", "12"]),
    android("Redmi Note 9 Pro", "Xiaomi", "Redmi Note 9 Pro", (QUALCOMM, "Adreno (TM) 618"), &[4], X275_873, &["12"]),
    android("Redmi Note 9S", "Xiaomi", "Redmi Note 9S", (QUALCOMM, "Adreno (TM) 618"), &[4], X275_873, &["12"]),
    android("Redmi Note 8 Pro", "Xiaomi", "Redmi Note 8 Pro", (ARM, "Mali-G76 MC4"), &[4], X275_851, &["11"]),
    android("Redmi Note 8", "Xiaomi", "Redmi Note 8", (QUALCOMM, "Adreno (TM) 610"), &[4], X275_851, &["11"]),
    android("21061119DG", "Xiaomi", "Redmi 10", (ARM, "Mali-G52 MC2"), &[4], X275_873, &["13", "12"]),
    android("2211133G", "Xiaomi", "13", (QUALCOMM, "Adreno (TM) 740"), &[8], X275_873, &["16", "15", "14"]),
    android("2201123G", "Xiaomi", "12", (QUALCOMM, "Adreno (TM) 730"), &[8], X275_873, &["15", "14"]),
    android("2107113SG", "Xiaomi", "11T Pro", (QUALCOMM, "Adreno (TM) 660"), &[8], X275_873, &["14", "13"]),
    android("21081111RG", "Xiaomi", "11T", (ARM, "Mali-G77 MC9"), &[8], X275_873, &["14", "13"]),
    android("2109119DG", "Xiaomi", "11 Lite 5G NE", (QUALCOMM, "Adreno (TM) 642L"), &[4, 8], X275_873, &["14", "13"]),
    android("M2101K9AG", "Xiaomi", "Mi 11 Lite", (QUALCOMM, "Adreno (TM) 618"), &[4, 8], X275_873, &["13", "12"]),
    android("M2007J3SG", "Xiaomi", "Mi 10T Pro", (QUALCOMM, "Adreno (TM) 650"), &[8], X275_873, &["12"]),
    android("M2007J3SY", "Xiaomi", "Mi 10T", (QUALCOMM, "Adreno (TM) 650"), &[4, 8], X275_873, &["12"]),
    android("M2007J17G", "Xiaomi", "Mi 10T Lite", (QUALCOMM, "Adreno (TM) 619"), &[4], X275_873, &["12"]),

    android("2312FPCA6G", "POCO", "M6 Pro", (ARM, "Mali-G57 MC2"), &[8], X275_873, &["15", "14"]),
    android("23049PCD8G", "POCO", "F5", (QUALCOMM, "Adreno (TM) 725"), &[8], X275_873, &["15", "14"]),
    android("22021211RG", "POCO", "F4", (QUALCOMM, "Adreno (TM) 650"), &[4, 8], X275_873, &["14", "13"]),
    android("M2012K11AG", "POCO", "F3", (QUALCOMM, "Adreno (TM) 650"), &[4, 8], X275_873, &["13", "12"]),
    android("22101320G", "POCO", "X5 Pro", (QUALCOMM, "Adreno (TM) 642L"), &[4, 8], X275_873, &["14", "13"]),
    android("2201116PG", "POCO", "X4 Pro", (QUALCOMM, "Adreno (TM) 619"), &[4, 8], X275_873, &["13"]),
    android("M2102J20SG", "POCO", "X3 Pro", (QUALCOMM, "Adreno (TM) 640"), &[4, 8], X275_873, &["13", "12"]),
    android("M2007J20CG", "POCO", "X3 NFC", (QUALCOMM, "Adreno (TM) 618"), &[4], X275_873, &["12"]),
    android("21091116AG", "POCO", "M4 Pro 5G", (ARM, "Mali-G57 MC2"), &[4], X275_873, &["13", "12"]),

    android("LE2113", "OnePlus", "9", (QUALCOMM, "Adreno (TM) 660"), &[8], X262_915, &["14", "13"]),
    android("KB2003", "OnePlus", "8T", (QUALCOMM, "Adreno (TM) 650"), &[8], X262_915, &["14", "13"]),
    android("IN2013", "OnePlus", "8", (QUALCOMM, "Adreno (TM) 650"), &[8], X262_915, &["13", "12"]),
    android("AC2003", "OnePlus", "Nord", (QUALCOMM, "Adreno (TM) 620"), &[8], X262_915, &["12"]),

    android("RMX3630", "realme", "10", (ARM, "Mali-G57 MC2"), &[4, 8], X3_800, &["14", "13"]),
    android("RMX3393", "realme", "9 Pro+", (ARM, "Mali-G68 MC4"), &[4, 8], X3_800, &["14", "13"]),
    android("RMX3472", "realme", "9 Pro", (QUALCOMM, "Adreno (TM) 619"), &[4, 8], X3_800, &["14", "13"]),
    android("RMX3085", "realme", "8", (ARM, "Mali-G76 MC4"), &[4, 8], X3_800, &["13", "12"]),
    android("RMX3363", "realme", "GT Master Edition", (QUALCOMM, "Adreno (TM) 642L"), &[4, 8], X3_800, &["13", "12"]),
    android("RMX2202", "realme", "GT", (QUALCOMM, "Adreno (TM) 660"), &[8], X3_800, &["14", "13"]),
    android("RMX2170", "realme", "7 Pro", (QUALCOMM, "Adreno (TM) 618"), &[8], X3_800, &["12"]),

    android("FNE-NX9", "Honor", "70", (QUALCOMM, "Adreno (TM) 642L"), &[8], X3_800, &["14", "13"]),
    android("RMO-NX1", "Honor", "Magic5 Lite", (QUALCOMM, "Adreno (TM) 619"), &[4, 8], X3_800, &["14", "13"]),
    android("NTH-NX9", "Honor", "50", (QUALCOMM, "Adreno (TM) 642L"), &[4, 8], X3_780, &["13", "12"]),
];

/// Those iOS 26 still runs on.
#[rustfmt::skip] // One device a line.
pub const IPHONES: [Ready; 28] = [
    iphone("iphone-17-pro-max", "17 Pro Max", Shown::new(440, 956, 30_000)),
    iphone("iphone-17-pro", "17 Pro", Shown::new(402, 874, 30_000)),
    iphone("iphone-air", "Air", Shown::new(420, 912, 30_000)),
    iphone("iphone-17", "17", Shown::new(402, 874, 30_000)),
    iphone("iphone-16-pro-max", "16 Pro Max", Shown::new(440, 956, 30_000)),
    iphone("iphone-16-pro", "16 Pro", Shown::new(402, 874, 30_000)),
    iphone("iphone-16-plus", "16 Plus", Shown::new(430, 932, 30_000)),
    iphone("iphone-16", "16", Shown::new(393, 852, 30_000)),
    iphone("iphone-16e", "16e", Shown::new(390, 844, 30_000)),
    iphone("iphone-15-pro-max", "15 Pro Max", Shown::new(430, 932, 30_000)),
    iphone("iphone-15-pro", "15 Pro", Shown::new(393, 852, 30_000)),
    iphone("iphone-15-plus", "15 Plus", Shown::new(430, 932, 30_000)),
    iphone("iphone-15", "15", Shown::new(393, 852, 30_000)),
    iphone("iphone-14-pro-max", "14 Pro Max", Shown::new(430, 932, 30_000)),
    iphone("iphone-14-pro", "14 Pro", Shown::new(393, 852, 30_000)),
    iphone("iphone-14-plus", "14 Plus", Shown::new(428, 926, 30_000)),
    iphone("iphone-14", "14", Shown::new(390, 844, 30_000)),
    iphone("iphone-13-pro-max", "13 Pro Max", Shown::new(428, 926, 30_000)),
    iphone("iphone-13-pro", "13 Pro", Shown::new(390, 844, 30_000)),
    iphone("iphone-13", "13", Shown::new(390, 844, 30_000)),
    iphone("iphone-13-mini", "13 mini", Shown::new(375, 812, 30_000)),
    iphone("iphone-12-pro-max", "12 Pro Max", Shown::new(428, 926, 30_000)),
    iphone("iphone-12", "12", Shown::new(390, 844, 30_000)),
    iphone("iphone-12-mini", "12 mini", Shown::new(375, 812, 30_000)),
    iphone("iphone-11-pro-max", "11 Pro Max", Shown::new(414, 896, 30_000)),
    iphone("iphone-11", "11", Shown::new(414, 896, 20_000)),
    iphone("iphone-se", "SE (2022)", Shown::new(375, 667, 20_000)),
    iphone("iphone-se-2020", "SE (2020)", Shown::new(375, 667, 20_000)),
];
