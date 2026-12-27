//! The devices a profile can pass for and the parts they are made of, out of the data sheets of
//! their makers. Only data: what goes with what is in [`crate::fits`].

mod cards;
mod computers;
mod macs;
mod panels;
mod phones;

use hp_domain::identity::{Computer, DeviceKind, OsFamily, ScreenSize};

pub use cards::{CARDS, Card, FIREFOX_LINUX, FIREFOX_WINDOWS};
pub use panels::{MONITORS, PANELS, Panel};

pub const NVIDIA: &str = "NVIDIA";
pub const AMD: &str = "AMD";
pub const INTEL: &str = "Intel";
pub const APPLE: &str = "Apple";

/// What a device looks like on the outside; its battery and its cameras follow from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Laptop,
    /// The screen and the camera are in it, but there is no battery.
    AllInOne,
    /// The monitor stands beside it, and whether there is a camera nobody knows.
    Desktop,
    Phone,
}

/// The graphics card of a ready device.
#[derive(Debug, Clone, Copy)]
pub enum Graphics {
    /// One of [`CARDS`], by its number.
    Card(u16),
    /// Its maker and its name. Nobody sells it apart from the device.
    Built(&'static str, &'static str),
}

/// The screen as pages see it, in CSS pixels, and the points of the real one in each of them, in
/// ten-thousandths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    pub width: u32,
    pub height: u32,
    pub density: u16,
}

impl Shown {
    pub const fn new(width: u32, height: u32, density: u16) -> Self {
        Self {
            width,
            height,
            density,
        }
    }

    pub fn size(self) -> ScreenSize {
        ScreenSize {
            width: self.width,
            height: self.height,
        }
    }
}

/// A device people really have. Everything in it belongs together, so a page that puts the parts
/// side by side finds nothing odd.
#[derive(Debug, Clone, Copy)]
pub struct Ready {
    /// What the profile remembers. Only a phone with Android tells it to sites.
    pub code: &'static str,
    /// Or the family, where all are from one maker.
    pub maker: &'static str,
    /// Goes on after the maker: `ThinkPad T480 (i5-8250U)`.
    pub name: &'static str,
    pub graphics: Graphics,
    /// The threads of the processors it is sold with.
    pub cores: &'static [u16],
    /// What it is sold with, as Chrome tells it. Empty: its browser does not tell it.
    pub memory: &'static [u16],
    pub shown: Shown,
    pub form: Form,
    /// The versions its system may have, the newest first, whatever its card takes. Nobody tells
    /// those of Linux.
    pub versions: &'static [&'static str],
}

impl Ready {
    /// `Samsung Galaxy S23`.
    pub fn full_name(&self) -> String {
        format!("{} {}", self.maker, self.name)
    }

    /// `None`: its card is sold only in it.
    pub fn card(&self) -> Option<&'static Card> {
        match self.graphics {
            Graphics::Card(id) => CARDS.iter().find(|card| card.id == id),
            Graphics::Built(..) => None,
        }
    }
}

/// All devices of the `kind`. A page can tell a processor of Apple from
/// the others by how it counts, and no browser can hide that: so of Macs only those with a
/// processor like the one here.
pub fn all(kind: DeviceKind, computer: &Computer) -> impl Iterator<Item = &'static Ready> {
    let lists: [&'static [Ready]; 2] = match kind {
        DeviceKind::This => [&[], &[]],
        DeviceKind::Windows => [&computers::LAPTOPS, &computers::DESKTOPS],
        DeviceKind::Linux => [&computers::LINUX_LAPTOPS, &computers::DESKTOPS],
        DeviceKind::Mac if computer.os.family == OsFamily::Macos => [&macs::WITH_APPLE, &[]],
        DeviceKind::Mac => [&macs::WITH_INTEL, &[]],
        DeviceKind::Android => [&phones::ANDROID, &[]],
        DeviceKind::Iphone => [&phones::IPHONES, &[]],
    };
    lists.into_iter().flatten()
}

/// The versions of the system of such a device when nobody knows its model.
pub fn versions(kind: DeviceKind) -> &'static [&'static str] {
    match kind {
        DeviceKind::This | DeviceKind::Linux => &[],
        DeviceKind::Windows => &computers::WINDOWS,
        DeviceKind::Mac => &macs::VERSIONS,
        DeviceKind::Android => &phones::ANDROID_VERSIONS,
        DeviceKind::Iphone => &phones::IPHONE_VERSIONS,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::fits;

    /// The maker and the name.
    fn chip(ready: &Ready) -> Option<(&'static str, &'static str)> {
        match ready.graphics {
            Graphics::Card(_) => None,
            Graphics::Built(maker, name) => Some((maker, name)),
        }
    }

    fn is_sorted(values: &[u16]) -> bool {
        values.is_sorted_by(|one, other| one < other)
    }

    #[test]
    fn a_card_is_known_by_its_words() {
        let ids: BTreeSet<u16> = CARDS.iter().map(|card| card.id).collect();
        assert_eq!(ids.len(), CARDS.len());
        for kind in [DeviceKind::Windows, DeviceKind::Linux] {
            assert!(fits::cards(kind).count() > 40, "{kind:?}");
            for (card, gpu) in fits::cards(kind) {
                assert!(gpu.is_sane(), "{}", card.name);
                assert!([card.name, card.mesa].contains(&gpu.name()), "{gpu:?}");
                let found = fits::card_of(&gpu, kind).map(|card| card.id);
                assert_eq!(found, Some(card.id), "{}", card.name);
                let mut common = crate::COMMON_CORES.into_iter();
                assert!(common.any(|cores| card.goes_with(cores)), "{}", card.name);
            }
        }
    }

    #[test]
    fn a_ready_device_has_what_its_kind_has() {
        let all = |lists: &[&'static [Ready]]| lists.iter().copied().flatten().collect();
        let windows = all(&[&computers::LAPTOPS, &computers::DESKTOPS]);
        let linux = all(&[&computers::LINUX_LAPTOPS, &computers::DESKTOPS]);
        let macs = all(&[&macs::WITH_APPLE, &macs::WITH_INTEL]);
        let phones = all(&[&phones::ANDROID, &phones::IPHONES]);
        let kinds: [Vec<&Ready>; 4] = [windows, linux, macs, phones];
        for kind in &kinds {
            let codes: BTreeSet<&str> = kind.iter().map(|ready| ready.code).collect();
            assert_eq!(codes.len(), kind.len());
            let names: BTreeSet<String> = kind.iter().map(|ready| ready.full_name()).collect();
            assert_eq!(names.len(), kind.len());
        }
        for ready in kinds.iter().flatten() {
            let name = ready.full_name();
            assert!(!ready.cores.is_empty() && is_sorted(ready.cores), "{name}");
            assert!(
                is_sorted(ready.memory)
                    && ready
                        .memory
                        .iter()
                        .all(|size| [4, 8, 16, 32].contains(size)),
                "{name}"
            );
            assert!(!ready.versions.is_empty(), "{name}");
        }
    }

    #[test]
    fn the_parts_of_a_ready_computer_are_sold_together() {
        let of_windows = computers::LAPTOPS.iter().chain(&computers::DESKTOPS);
        for ready in of_windows.chain(&computers::LINUX_LAPTOPS) {
            let name = ready.full_name();
            let card = ready.card().expect(&name);
            assert_eq!(card.is_in_laptops, ready.form == Form::Laptop, "{name}");
            for cores in ready.cores {
                assert!(card.goes_with(*cores), "{name}: {cores}");
                assert!(crate::COMMON_CORES.contains(cores), "{name}: {cores}");
            }
            let mut shown = fits::screens(card.is_in_laptops);
            assert!(shown.any(|shown| shown == ready.shown), "{name}");
            let least = fits::least_memory(ready.cores[0]);
            assert!(ready.memory.iter().all(|size| *size >= least), "{name}");
        }
        for ready in &computers::LINUX_LAPTOPS {
            let own = ready.card().expect(ready.name);
            let mut known = fits::cards(DeviceKind::Linux);
            assert!(known.any(|(card, _)| card.id == own.id), "{}", ready.name);
        }
    }

    #[test]
    fn a_mac_and_a_phone_have_chips_of_their_own() {
        let maker = |ready: &Ready| chip(ready).expect(ready.name).0;
        assert!(macs::WITH_APPLE.iter().all(|mac| maker(mac) == APPLE));
        assert!(macs::WITH_INTEL.iter().all(|mac| maker(mac) != APPLE));
        for phone in &phones::ANDROID {
            let (maker, card) = chip(phone).expect(phone.name);
            let sign = if maker == "ARM" {
                "Mali-"
            } else {
                "Adreno (TM) "
            };
            assert!(card.starts_with(sign), "{}", phone.name);
            assert!(phone.memory.iter().all(|size| *size <= 8), "{}", phone.name);
        }
        for phone in phones::ANDROID.iter().chain(&phones::IPHONES) {
            let Shown { width, height, .. } = phone.shown;
            assert!(
                (320..500).contains(&width) && height > 600,
                "{}",
                phone.name
            );
        }
        assert!(phones::IPHONES.iter().all(|phone| phone.memory.is_empty()));
    }
}
