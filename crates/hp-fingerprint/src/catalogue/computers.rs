//! Laptops and desktops with Windows and Linux.

use super::{Form, Graphics, Ready, Shown};

pub const WINDOWS: [&str; 2] = ["11", "10"];
/// Windows 11 does not take processors of the seventh generation and older.
const WINDOWS_10: [&str; 1] = ["10"];

const HD: Shown = Shown::new(1366, 768, 10_000);
/// 1920 by 1080 at 125 %, as laptops of 15 inches come out of the box, at 150 %, as those of 14
/// do, and at 100 %.
const FHD_125: Shown = Shown::new(1536, 864, 12_500);
const FHD_150: Shown = Shown::new(1280, 720, 15_000);
const FHD: Shown = Shown::new(1920, 1080, 10_000);
/// 1920 by 1200.
const WUXGA_125: Shown = Shown::new(1536, 960, 12_500);
const WUXGA_150: Shown = Shown::new(1280, 800, 15_000);
const WUXGA: Shown = Shown::new(1920, 1200, 10_000);
/// 2160 by 1440 of Huawei.
const TALL_150: Shown = Shown::new(1440, 960, 15_000);
/// 2560 by 1440 and by 1600.
const QHD: Shown = Shown::new(2560, 1440, 10_000);
const QHD_150: Shown = Shown::new(1707, 960, 15_000);
const WQXGA_150: Shown = Shown::new(1707, 1067, 15_000);
/// 2880 by 1800.
const OLED_200: Shown = Shown::new(1440, 900, 20_000);
/// 3840 by 2160.
const UHD_150: Shown = Shown::new(2560, 1440, 15_000);

const fn laptop(
    code: &'static str,
    maker: &'static str,
    name: &'static str,
    card: u16,
    cores: &'static [u16],
    memory: &'static [u16],
    shown: Shown,
) -> Ready {
    Ready {
        code,
        maker,
        name,
        graphics: Graphics::Card(card),
        cores,
        memory,
        shown,
        form: Form::Laptop,
        versions: &WINDOWS,
    }
}

const fn desktop(
    code: &'static str,
    maker: &'static str,
    name: &'static str,
    card: u16,
    cores: &'static [u16],
    memory: &'static [u16],
    shown: Shown,
) -> Ready {
    Ready {
        form: Form::Desktop,
        ..laptop(code, maker, name, card, cores, memory, shown)
    }
}

const fn old(ready: Ready) -> Ready {
    Ready {
        versions: &WINDOWS_10,
        ..ready
    }
}

/// Without those with a touch screen, such as the Surface: a page finds out that nothing here
/// answers to fingers.
#[rustfmt::skip] // One device a line.
pub const LAPTOPS: [Ready; 108] = [
    laptop("thinkpad-t14", "Lenovo", "ThinkPad T14 (Iris Xe)", 0x9A49, &[8], &[8, 16], FHD_125),
    laptop("thinkpad-t480", "Lenovo", "ThinkPad T480 (i5-8250U)", 0x5917, &[8], &[8, 16], FHD_125),
    laptop("thinkpad-t490", "Lenovo", "ThinkPad T490 (i5-8265U)", 0x3EA0, &[8], &[8, 16], FHD_150),
    laptop("thinkpad-x1-6", "Lenovo", "ThinkPad X1 Carbon Gen 6 (i5-8250U)", 0x5917, &[8], &[8, 16], FHD_150),
    laptop("thinkpad-x1-8", "Lenovo", "ThinkPad X1 Carbon Gen 8 (i5-10210U)", 0x9B41, &[8], &[8, 16], FHD_150),
    laptop("thinkpad-x1-9", "Lenovo", "ThinkPad X1 Carbon Gen 9 (i7-1165G7)", 0x9A49, &[8], &[16, 32], WUXGA_150),
    laptop("thinkpad-x1-10", "Lenovo", "ThinkPad X1 Carbon Gen 10 (i7-1260P)", 0x46A6, &[16], &[16, 32], WUXGA_150),
    laptop("thinkpad-x1-11", "Lenovo", "ThinkPad X1 Carbon Gen 11 (i7-1355U)", 0xA7A1, &[12], &[16, 32], WUXGA_150),
    laptop("thinkpad-e14-2", "Lenovo", "ThinkPad E14 Gen 2 (i5-1135G7)", 0x9A49, &[8], &[8, 16], FHD_150),
    laptop("thinkpad-e15-4", "Lenovo", "ThinkPad E15 Gen 4 (i5-1235U)", 0x46A8, &[12], &[8, 16], FHD_125),
    laptop("thinkpad-e14-4-amd", "Lenovo", "ThinkPad E14 Gen 4 (Ryzen 5 5625U)", 0x15E7, &[12], &[8, 16], FHD_150),
    laptop("thinkbook-15-2", "Lenovo", "ThinkBook 15 G2 (i5-1135G7)", 0x9A49, &[8], &[8, 16], FHD_125),
    laptop("ideapad-5", "Lenovo", "IdeaPad 5 (Ryzen 5 5500U)", 0x164C, &[12], &[8, 16], FHD_125),
    laptop("ideapad-3-amd", "Lenovo", "IdeaPad 3 (Ryzen 7 5700U)", 0x164C, &[16], &[8, 16], FHD_125),
    laptop("ideapad-3-i3", "Lenovo", "IdeaPad 3 (i3-1115G4)", 0x9A78, &[4], &[4, 8], FHD_125),
    laptop("ideapad-3-12", "Lenovo", "IdeaPad 3 (i5-1235U)", 0x46A8, &[12], &[8, 16], FHD_125),
    laptop("ideapad-gaming-3", "Lenovo", "IdeaPad Gaming 3 (GTX 1650)", 0x1F99, &[8, 12], &[8, 16], FHD_125),
    laptop("yoga-slim-7", "Lenovo", "Yoga Slim 7 (Ryzen 7 4800U)", 0x1636, &[16], &[8, 16], FHD_150),
    laptop("legion-5", "Lenovo", "Legion 5 (RTX 3060)", 0x2520, &[12, 16], &[16, 32], FHD_125),
    laptop("legion-5-pro", "Lenovo", "Legion 5 Pro (RTX 3070)", 0x249D, &[16], &[16, 32], WQXGA_150),
    laptop("legion-slim-5", "Lenovo", "Legion Slim 5 (RTX 4060)", 0x28E0, &[16], &[16, 32], WQXGA_150),
    laptop("legion-pro-5", "Lenovo", "Legion Pro 5 (RTX 4070)", 0x2820, &[24], &[16, 32], WQXGA_150),
    laptop("loq-15", "Lenovo", "LOQ 15 (RTX 4050)", 0x28A1, &[12, 16], &[8, 16], FHD_125),
    laptop("loq-15-4060", "Lenovo", "LOQ 15 (RTX 4060)", 0x28E0, &[12, 16], &[16], FHD_125),

    laptop("pavilion-15", "HP", "Pavilion 15 (i5-1235U)", 0x46A8, &[12], &[8, 16], FHD_125),
    laptop("pavilion-15-11", "HP", "Pavilion 15 (i5-1135G7)", 0x9A49, &[8], &[8, 16], FHD_125),
    laptop("pavilion-gaming", "HP", "Pavilion Gaming 15 (GTX 1650)", 0x1F99, &[8, 12], &[8, 16], FHD_125),
    laptop("hp-15s", "HP", "15s (Ryzen 5 5500U)", 0x164C, &[12], &[8, 16], FHD_125),
    laptop("hp-250-g7", "HP", "250 G7 (i5-8265U)", 0x3EA0, &[8], &[8], HD),
    laptop("hp-250-g8", "HP", "250 G8 (i3-1115G4)", 0x9A78, &[4], &[8], FHD_125),
    laptop("hp-255-g8", "HP", "255 G8 (Ryzen 5 3500U)", 0x15D8, &[8], &[8], FHD_125),
    laptop("probook-450-8", "HP", "ProBook 450 G8 (i5-1135G7)", 0x9A49, &[8], &[8, 16], FHD_125),
    laptop("probook-450-9", "HP", "ProBook 450 G9 (i5-1235U)", 0x46A8, &[12], &[8, 16], FHD_125),
    laptop("elitebook-840-5", "HP", "EliteBook 840 G5 (i5-8250U)", 0x5917, &[8], &[8, 16], FHD_150),
    laptop("elitebook-840-8", "HP", "EliteBook 840 G8 (i5-1135G7)", 0x9A49, &[8], &[8, 16], FHD_150),
    laptop("elitebook-840-9", "HP", "EliteBook 840 G9 (i5-1235U)", 0x46A8, &[12], &[16], WUXGA_150),
    laptop("victus-15", "HP", "Victus 15 (RTX 3050)", 0x25A2, &[12], &[8, 16], FHD_125),
    laptop("victus-16", "HP", "Victus 16 (RTX 4060)", 0x28E0, &[16], &[16, 32], FHD_125),
    laptop("omen-16", "HP", "OMEN 16 (RTX 3060)", 0x2520, &[16], &[16, 32], FHD_125),

    old(laptop("latitude-5480", "Dell", "Latitude 5480 (HD 620)", 0x5916, &[4], &[8], FHD_125)),
    laptop("latitude-7490", "Dell", "Latitude 7490 (i5-8350U)", 0x5917, &[8], &[8, 16], FHD_150),
    laptop("latitude-5410", "Dell", "Latitude 5410 (i5-10210U)", 0x9B41, &[8], &[8, 16], FHD_150),
    laptop("latitude-5420", "Dell", "Latitude 5420 (i5-1135G7)", 0x9A49, &[8], &[8, 16], FHD_150),
    laptop("latitude-5430", "Dell", "Latitude 5430 (i5-1235U)", 0x46A8, &[12], &[8, 16], FHD_150),
    laptop("latitude-5440", "Dell", "Latitude 5440 (i5-1335U)", 0xA7A1, &[12], &[8, 16], FHD_150),
    laptop("inspiron-15-3511", "Dell", "Inspiron 15 3511 (i5-1135G7)", 0x9A49, &[8], &[8, 16], FHD_125),
    laptop("inspiron-15-3511-i3", "Dell", "Inspiron 15 3511 (i3-1115G4)", 0x9A78, &[4], &[4, 8], FHD_125),
    laptop("inspiron-15-3520", "Dell", "Inspiron 15 3520 (i5-1235U)", 0x46A8, &[12], &[8, 16], FHD_125),
    laptop("inspiron-15-5515", "Dell", "Inspiron 15 5515 (Ryzen 5 5500U)", 0x164C, &[12], &[8, 16], FHD_125),
    laptop("vostro-3500", "Dell", "Vostro 3500 (i5-1135G7)", 0x9A49, &[8], &[8], FHD_125),
    laptop("xps-13-9370", "Dell", "XPS 13 9370 (i7-8550U)", 0x5917, &[8], &[8, 16], FHD_150),
    laptop("xps-13-9310", "Dell", "XPS 13 9310 (i7-1165G7)", 0x9A49, &[8], &[16], WUXGA_150),
    laptop("xps-15-9500", "Dell", "XPS 15 9500 (GTX 1650 Ti)", 0x1F95, &[12], &[16, 32], WUXGA_125),
    laptop("xps-15-9520", "Dell", "XPS 15 9520 (RTX 3050 Ti)", 0x25A0, &[20], &[16, 32], WUXGA_125),
    laptop("g15-5511", "Dell", "G15 5511 (RTX 3060)", 0x2520, &[16], &[16], FHD_125),
    laptop("g15-5520", "Dell", "G15 5520 (RTX 3050 Ti)", 0x25A0, &[16, 20], &[8, 16], FHD_125),
    laptop("g15-5530", "Dell", "G15 5530 (RTX 4060)", 0x28E0, &[16, 20], &[16], FHD_125),

    laptop("tuf-f15", "ASUS", "TUF Gaming F15 (RTX 3050)", 0x25A2, &[12], &[8, 16], FHD_125),
    laptop("tuf-a15", "ASUS", "TUF Gaming A15 (RTX 3060)", 0x2520, &[16], &[16], FHD_125),
    laptop("tuf-a15-4060", "ASUS", "TUF Gaming A15 (RTX 4060)", 0x28E0, &[16], &[16], FHD_125),
    laptop("tuf-f15-4070", "ASUS", "TUF Gaming F15 (RTX 4070)", 0x2820, &[20], &[16, 32], FHD_125),
    laptop("strix-g15", "ASUS", "ROG Strix G15 (RTX 3070)", 0x249D, &[16], &[16], FHD_125),
    laptop("strix-g16", "ASUS", "ROG Strix G16 (RTX 4060)", 0x28E0, &[20], &[16], WUXGA_125),
    laptop("zephyrus-g14", "ASUS", "ROG Zephyrus G14 (RTX 3060)", 0x2520, &[16], &[16], QHD_150),
    laptop("vivobook-x515", "ASUS", "VivoBook 15 X515 (i5-1135G7)", 0x9A49, &[8], &[8, 16], FHD_125),
    laptop("vivobook-x515-i3", "ASUS", "VivoBook 15 X515 (i3-1115G4)", 0x9A78, &[4], &[4, 8], FHD_125),
    laptop("vivobook-m513", "ASUS", "VivoBook 15 M513 (Ryzen 5 5500U)", 0x164C, &[12], &[8, 16], FHD_125),
    laptop("vivobook-x1504", "ASUS", "Vivobook 15 X1504 (i5-1235U)", 0x46A8, &[12], &[8, 16], FHD_125),
    laptop("vivobook-x1504-i3", "ASUS", "Vivobook 15 X1504 (i3-1215U)", 0x46B3, &[8], &[8], FHD_125),
    laptop("vivobook-x1605", "ASUS", "Vivobook 16 X1605 (i5-1235U)", 0x46A8, &[12], &[8, 16], WUXGA_125),
    laptop("zenbook-ux425", "ASUS", "ZenBook 14 UX425 (i5-1135G7)", 0x9A49, &[8], &[8, 16], FHD_150),
    laptop("zenbook-um425", "ASUS", "ZenBook 14 UM425 (Ryzen 7 4700U)", 0x1636, &[8], &[8, 16], FHD_150),
    laptop("zenbook-ux3402", "ASUS", "Zenbook 14 OLED UX3402 (i5-1240P)", 0x46A6, &[16], &[8, 16], OLED_200),
    laptop("zenbook-um3402", "ASUS", "Zenbook 14 OLED UM3402 (Ryzen 5 5625U)", 0x15E7, &[12], &[8, 16], OLED_200),

    laptop("nitro-5", "Acer", "Nitro 5 (RTX 3060)", 0x2520, &[12, 16], &[16], FHD_125),
    laptop("nitro-5-1650", "Acer", "Nitro 5 (GTX 1650)", 0x1F99, &[8], &[8, 16], FHD_125),
    laptop("nitro-5-3050", "Acer", "Nitro 5 (RTX 3050)", 0x25A2, &[12, 16], &[8, 16], FHD_125),
    laptop("nitro-v15", "Acer", "Nitro V 15 (RTX 4050)", 0x28A1, &[12], &[8, 16], FHD_125),
    laptop("aspire-5", "Acer", "Aspire 5 (UHD 620)", 0x5917, &[8], &[8], FHD_125),
    laptop("aspire-5-56", "Acer", "Aspire 5 (i5-1135G7)", 0x9A49, &[8], &[8, 16], FHD_125),
    laptop("aspire-5-57", "Acer", "Aspire 5 (i5-1235U)", 0x46A8, &[12], &[8, 16], FHD_125),
    laptop("aspire-3-58", "Acer", "Aspire 3 (i3-1115G4)", 0x9A78, &[4], &[4, 8], FHD_125),
    laptop("aspire-3-23", "Acer", "Aspire 3 (Ryzen 5 3500U)", 0x15D8, &[8], &[8], FHD_125),
    laptop("aspire-3-24", "Acer", "Aspire 3 (Ryzen 5 7520U)", 0x1506, &[8], &[8, 16], FHD_125),
    laptop("swift-3", "Acer", "Swift 3 (Ryzen 7 4700U)", 0x1636, &[8], &[8], FHD_150),
    laptop("swift-go-14", "Acer", "Swift Go 14 (i5-1335U)", 0xA7A1, &[12], &[8, 16], WUXGA_150),
    laptop("helios-300", "Acer", "Predator Helios 300 (RTX 3060)", 0x2520, &[16], &[16], FHD_125),
    laptop("helios-neo-16", "Acer", "Predator Helios Neo 16 (RTX 4060)", 0x28E0, &[24], &[16], WUXGA_125),

    laptop("msi-gf63", "MSI", "GF63 Thin (GTX 1650)", 0x1F99, &[8, 12], &[8, 16], FHD_125),
    laptop("msi-katana-66", "MSI", "Katana GF66 (RTX 3060)", 0x2520, &[16, 20], &[16], FHD_125),
    laptop("msi-katana-15", "MSI", "Katana 15 (RTX 4060)", 0x28E0, &[16], &[16], FHD_125),
    laptop("msi-cyborg-15", "MSI", "Cyborg 15 (RTX 4050)", 0x28A1, &[12, 16], &[8, 16], FHD_125),
    laptop("msi-modern-14", "MSI", "Modern 14 (i5-1135G7)", 0x9A49, &[8], &[8, 16], FHD_150),
    laptop("msi-modern-15", "MSI", "Modern 15 (i5-1235U)", 0x46A8, &[12], &[8, 16], FHD_125),

    laptop("matebook-d14", "Huawei", "MateBook D 14 (i5-1135G7)", 0x9A49, &[8], &[8, 16], FHD_150),
    laptop("matebook-d15", "Huawei", "MateBook D 15 (Ryzen 5 3500U)", 0x15D8, &[8], &[8], FHD_125),
    laptop("matebook-13", "Huawei", "MateBook 13 (i5-10210U)", 0x9B41, &[8], &[8, 16], TALL_150),
    laptop("matebook-14", "Huawei", "MateBook 14 (Ryzen 5 4600H)", 0x1636, &[12], &[8, 16], TALL_150),
    laptop("honor-magicbook-14", "Honor", "MagicBook 14 (Ryzen 5 3500U)", 0x15D8, &[8], &[8], FHD_150),
    laptop("honor-magicbook-15", "Honor", "MagicBook 15 (Ryzen 5 5500U)", 0x164C, &[12], &[8, 16], FHD_125),
    laptop("honor-magicbook-x15", "Honor", "MagicBook X 15 (i3-10110U)", 0x9B41, &[4], &[8], FHD_125),
    laptop("redmibook-15", "Xiaomi", "RedmiBook 15 (i3-1115G4)", 0x9A78, &[4], &[8], FHD_125),
    laptop("mi-notebook-pro-14", "Xiaomi", "Mi Notebook Pro 14 (i5-11300H)", 0x9A49, &[8], &[8, 16], WQXGA_150),
    laptop("galaxy-book", "Samsung", "Galaxy Book (i5-1135G7)", 0x9A49, &[8], &[8, 16], FHD_125),
    laptop("galaxy-book-2", "Samsung", "Galaxy Book2 (i5-1235U)", 0x46A8, &[12], &[8, 16], FHD_125),
    laptop("galaxy-book-3", "Samsung", "Galaxy Book3 (i5-1335U)", 0xA7A1, &[12], &[8, 16], FHD_125),
    laptop("gigabyte-g5", "Gigabyte", "G5 (RTX 4060)", 0x28E0, &[16], &[8, 16], FHD_125),
    laptop("lg-gram-16", "LG", "gram 16 (i7-1165G7)", 0x9A49, &[8], &[16], WQXGA_150),
];

/// Laptops that are sold with Linux or that people often put it on. It shows them at 100 %.
#[rustfmt::skip] // One device a line.
pub const LINUX_LAPTOPS: [Ready; 13] = [
    laptop("linux-t480", "Lenovo", "ThinkPad T480 (i5-8250U)", 0x5917, &[8], &[8, 16], FHD),
    laptop("linux-t490", "Lenovo", "ThinkPad T490 (i5-8265U)", 0x3EA0, &[8], &[8, 16], FHD),
    laptop("linux-t14-1", "Lenovo", "ThinkPad T14 Gen 1 (i5-10210U)", 0x9B41, &[8], &[8, 16], FHD),
    laptop("linux-t14-2", "Lenovo", "ThinkPad T14 Gen 2 (i5-1135G7)", 0x9A49, &[8], &[8, 16], FHD),
    laptop("linux-x1-6", "Lenovo", "ThinkPad X1 Carbon Gen 6 (i5-8250U)", 0x5917, &[8], &[8, 16], FHD),
    laptop("linux-x1-8", "Lenovo", "ThinkPad X1 Carbon Gen 8 (i5-10210U)", 0x9B41, &[8], &[8, 16], FHD),
    laptop("linux-x1-9", "Lenovo", "ThinkPad X1 Carbon Gen 9 (i7-1165G7)", 0x9A49, &[8], &[16, 32], WUXGA),
    laptop("linux-x260", "Lenovo", "ThinkPad X260 (i5-6200U)", 0x1916, &[4], &[8, 16], HD),
    laptop("linux-xps-9370", "Dell", "XPS 13 9370 (i7-8550U)", 0x5917, &[8], &[8, 16], FHD),
    laptop("linux-xps-9310", "Dell", "XPS 13 9310 (i7-1165G7)", 0x9A49, &[8], &[16], WUXGA),
    laptop("linux-latitude-7490", "Dell", "Latitude 7490 (i5-8350U)", 0x5917, &[8], &[8, 16], FHD),
    laptop("linux-latitude-5420", "Dell", "Latitude 5420 (i5-1135G7)", 0x9A49, &[8], &[8, 16], FHD),
    laptop("linux-elitebook-840", "HP", "EliteBook 840 G5 (i5-8250U)", 0x5917, &[8], &[8, 16], FHD),
];

/// Of both systems.
#[rustfmt::skip] // One device a line.
pub const DESKTOPS: [Ready; 54] = [
    desktop("pc-5090", "PC", "GeForce RTX 5090", 0x2B85, &[16, 32], &[32], UHD_150),
    desktop("pc-5080", "PC", "GeForce RTX 5080", 0x2C02, &[16, 24], &[32], QHD),
    desktop("pc-5070-ti", "PC", "GeForce RTX 5070 Ti", 0x2C05, &[16, 20], &[32], QHD),
    desktop("pc-5070", "PC", "GeForce RTX 5070", 0x2F04, &[12, 16, 20], &[16, 32], QHD),
    desktop("pc-5060-ti", "PC", "GeForce RTX 5060 Ti", 0x2D04, &[12, 16, 20], &[16, 32], FHD),
    desktop("pc-5060", "PC", "GeForce RTX 5060", 0x2D05, &[12, 16], &[16, 32], FHD),
    desktop("pc-4090", "PC", "GeForce RTX 4090", 0x2684, &[16, 32], &[32], UHD_150),
    desktop("pc-4080-super", "PC", "GeForce RTX 4080 SUPER", 0x2702, &[16, 24], &[32], QHD),
    desktop("pc-4070-ti-super", "PC", "GeForce RTX 4070 Ti SUPER", 0x2705, &[16, 20], &[32], QHD),
    desktop("pc-4070-super", "PC", "GeForce RTX 4070 SUPER", 0x2783, &[12, 16, 20], &[16, 32], QHD),
    desktop("pc-4070", "PC", "GeForce RTX 4070", 0x2786, &[12, 16, 20], &[16, 32], QHD),
    desktop("pc-4060-ti", "PC", "GeForce RTX 4060 Ti", 0x2803, &[12, 16, 20], &[16, 32], FHD),
    desktop("pc-4060", "PC", "GeForce RTX 4060", 0x2882, &[12, 16], &[16, 32], FHD),
    desktop("pc-3090", "PC", "GeForce RTX 3090", 0x2204, &[16, 24], &[32], UHD_150),
    desktop("pc-3080", "PC", "GeForce RTX 3080", 0x2206, &[12, 16, 20], &[16, 32], QHD),
    desktop("pc-3070", "PC", "GeForce RTX 3070", 0x2488, &[12, 16], &[16, 32], QHD),
    desktop("pc-3060-ti", "PC", "GeForce RTX 3060 Ti", 0x2489, &[12, 16], &[16, 32], FHD),
    desktop("pc-3060", "PC", "GeForce RTX 3060", 0x2504, &[12, 16], &[16, 32], FHD),
    desktop("pc-3050", "PC", "GeForce RTX 3050", 0x2507, &[8, 12], &[16], FHD),
    desktop("pc-2080-ti", "PC", "GeForce RTX 2080 Ti", 0x1E07, &[8, 16], &[16, 32], QHD),
    desktop("pc-2070-super", "PC", "GeForce RTX 2070 SUPER", 0x1E84, &[8, 12, 16], &[16, 32], FHD),
    desktop("pc-2060-super", "PC", "GeForce RTX 2060 SUPER", 0x1F06, &[6, 12], &[16], FHD),
    desktop("pc-2060", "PC", "GeForce RTX 2060", 0x1F08, &[6, 12], &[16], FHD),
    desktop("pc-1660-ti", "PC", "GeForce GTX 1660 Ti", 0x2182, &[6, 12], &[16], FHD),
    desktop("pc-1660", "PC", "GeForce GTX 1660 SUPER", 0x21C4, &[6, 12], &[16], FHD),
    desktop("pc-1650", "PC", "GeForce GTX 1650", 0x1F82, &[6, 8, 12], &[8, 16], FHD),
    desktop("pc-1080-ti", "PC", "GeForce GTX 1080 Ti", 0x1B06, &[8, 12, 16], &[16, 32], QHD),
    desktop("pc-1080", "PC", "GeForce GTX 1080", 0x1B80, &[8, 12], &[16], FHD),
    desktop("pc-1070", "PC", "GeForce GTX 1070", 0x1B81, &[4, 8, 12], &[16], FHD),
    desktop("pc-1060", "PC", "GeForce GTX 1060", 0x1C03, &[4, 6, 8, 12], &[8, 16], FHD),
    desktop("pc-1050", "PC", "GeForce GTX 1050 Ti", 0x1C82, &[4, 8], &[8, 16], FHD),
    desktop("pc-970", "PC", "GeForce GTX 970", 0x13C2, &[4, 8], &[8, 16], FHD),
    desktop("pc-960", "PC", "GeForce GTX 960", 0x1401, &[4, 8], &[8, 16], FHD),
    desktop("pc-750-ti", "PC", "GeForce GTX 750 Ti", 0x1380, &[4], &[8], FHD),
    desktop("pc-9070-xt", "PC", "Radeon RX 9070 XT", 0x7550, &[16, 24], &[32], QHD),
    desktop("pc-9060-xt", "PC", "Radeon RX 9060 XT", 0x7590, &[12, 16], &[16, 32], FHD),
    desktop("pc-7900-xtx", "PC", "Radeon RX 7900 XTX", 0x744C, &[16, 32], &[32], UHD_150),
    desktop("pc-7800", "PC", "Radeon RX 7800 XT", 0x747E, &[12, 16], &[32], QHD),
    desktop("pc-7600", "PC", "Radeon RX 7600", 0x7480, &[12, 16], &[16, 32], FHD),
    desktop("pc-6800-xt", "PC", "Radeon RX 6800 XT", 0x73BF, &[12, 16], &[32], QHD),
    desktop("pc-6700-xt", "PC", "Radeon RX 6700 XT", 0x73DF, &[12, 16], &[16, 32], QHD),
    desktop("pc-6650-xt", "PC", "Radeon RX 6650 XT", 0x73EF, &[12], &[16], FHD),
    desktop("pc-6600", "PC", "Radeon RX 6600", 0x73FF, &[12], &[16], FHD),
    desktop("pc-5700-xt", "PC", "Radeon RX 5700 XT", 0x731F, &[12, 16], &[16], FHD),
    desktop("pc-580", "PC", "Radeon RX 580", 0x67DF, &[4, 8, 12], &[8, 16], FHD),
    desktop("pc-office", "PC", "Intel UHD 630", 0x3E92, &[6, 12], &[8, 16], FHD),
    desktop("pc-uhd-730", "PC", "Intel UHD 730", 0x4692, &[12], &[8, 16], FHD),
    desktop("pc-uhd-770", "PC", "Intel UHD 770", 0x4680, &[20, 24], &[16, 32], FHD),

    old(desktop("optiplex-3050", "Dell", "OptiPlex 3050 (i5-7500)", 0x5912, &[4], &[8], FHD)),
    desktop("optiplex-7060", "Dell", "OptiPlex 7060 (i5-8500)", 0x3E92, &[6], &[8, 16], FHD),
    desktop("optiplex-7090", "Dell", "OptiPlex 7090 (i5-11500)", 0x4C8A, &[12], &[8, 16], FHD),
    old(desktop("elitedesk-800-3", "HP", "EliteDesk 800 G3 (i5-6500)", 0x1912, &[4], &[8, 16], FHD)),
    desktop("prodesk-600-4", "HP", "ProDesk 600 G4 (i5-8500)", 0x3E92, &[6], &[8, 16], FHD),
    desktop("thinkcentre-m720", "Lenovo", "ThinkCentre M720 (i5-8400)", 0x3E92, &[6], &[8, 16], FHD),
];
