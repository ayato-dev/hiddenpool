//! The fonts every copy of the system has. Those a person has installed are as good as a name:
//! hardly anyone else has the same set, and all profiles would share it.

use std::collections::BTreeSet;

use hp_domain::identity::{Os, OsFamily};

/// Families that come with Windows 10 and 11.
const WINDOWS: [&str; 82] = [
    "Arial",
    "Arial Black",
    "Bahnschrift",
    "Calibri",
    "Calibri Light",
    "Cambria",
    "Cambria Math",
    "Candara",
    "Candara Light",
    "Comic Sans MS",
    "Consolas",
    "Constantia",
    "Corbel",
    "Corbel Light",
    "Courier New",
    "Ebrima",
    "Franklin Gothic Medium",
    "Gabriola",
    "Gadugi",
    "Georgia",
    "HoloLens MDL2 Assets",
    "Impact",
    "Ink Free",
    "Javanese Text",
    "Leelawadee UI",
    "Leelawadee UI Semilight",
    "Lucida Console",
    "Lucida Sans Unicode",
    "MS Gothic",
    "MS PGothic",
    "MS UI Gothic",
    "MV Boli",
    "Malgun Gothic",
    "Malgun Gothic Semilight",
    "Marlett",
    "Microsoft Himalaya",
    "Microsoft JhengHei",
    "Microsoft JhengHei Light",
    "Microsoft JhengHei UI",
    "Microsoft JhengHei UI Light",
    "Microsoft New Tai Lue",
    "Microsoft PhagsPa",
    "Microsoft Sans Serif",
    "Microsoft Tai Le",
    "Microsoft YaHei",
    "Microsoft YaHei Light",
    "Microsoft YaHei UI",
    "Microsoft YaHei UI Light",
    "Microsoft Yi Baiti",
    "MingLiU-ExtB",
    "MingLiU_HKSCS-ExtB",
    "Mongolian Baiti",
    "Myanmar Text",
    "NSimSun",
    "Nirmala UI",
    "PMingLiU-ExtB",
    "Palatino Linotype",
    "Segoe MDL2 Assets",
    "Segoe Print",
    "Segoe Script",
    "Segoe UI",
    "Segoe UI Black",
    "Segoe UI Emoji",
    "Segoe UI Historic",
    "Segoe UI Light",
    "Segoe UI Semibold",
    "Segoe UI Semilight",
    "Segoe UI Symbol",
    "SimSun",
    "SimSun-ExtB",
    "Sitka",
    "Sylfaen",
    "Symbol",
    "Tahoma",
    "Times New Roman",
    "Trebuchet MS",
    "Verdana",
    "Webdings",
    "Wingdings",
    "Yu Gothic",
    "Yu Gothic UI",
    "Yu Gothic UI Semibold",
];

/// Families that came with Windows 11: on Windows 10 they give a lie away.
const WINDOWS_11: [&str; 9] = [
    "Cascadia Code",
    "Cascadia Mono",
    "Sans Serif Collection",
    "Segoe Fluent Icons",
    "Segoe UI Variable",
    "Segoe UI Variable Display",
    "Segoe UI Variable Small",
    "Segoe UI Variable Text",
    "SimSun-ExtG",
];

/// The fonts of the system that are really `installed`, in the order of the alphabet. Empty
/// when the installed ones or the system are not known.
#[must_use]
pub fn stock_fonts(os: &Os, installed: &BTreeSet<String>) -> Vec<String> {
    if os.family != OsFamily::Windows {
        return Vec::new();
    }
    let newer: &[&str] = if os.version == "11" { &WINDOWS_11 } else { &[] };
    let stock: BTreeSet<&str> = WINDOWS.iter().chain(newer).copied().collect();
    installed
        .iter()
        .filter(|font| stock.contains(font.as_str()))
        .cloned()
        .collect()
}
