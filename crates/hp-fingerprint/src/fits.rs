//! What goes with what: which cards, processors, memory and screens are sold in one computer.
//! Everybody asks here: whoever draws a device, whoever offers the parts of one, and whoever changes
//! a part and has to move the others.

use hp_domain::identity::{DeviceKind, Gpu, ScreenSize};

use crate::COMMON_CORES;
use crate::catalogue::{CARDS, Card, NVIDIA, PANELS, Panel, Shown};

/// `NVIDIA GeForce RTX 3060` in the words of Chrome on a computer of the `kind`. `None`: it has no
/// words for it there.
pub fn gpu_of(card: &Card, kind: DeviceKind) -> Option<Gpu> {
    let Card {
        maker,
        name,
        mesa,
        id,
        ..
    } = card;
    let renderer = match kind {
        DeviceKind::Windows => {
            format!("ANGLE ({maker}, {name} (0x{id:08X}) Direct3D11 vs_5_0 ps_5_0, D3D11)")
        }
        DeviceKind::Linux if !mesa.is_empty() => format!("ANGLE ({maker}, {mesa}, OpenGL 4.6)"),
        DeviceKind::Linux if *maker == NVIDIA && !card.is_in_laptops => {
            format!("ANGLE ({maker}, Vulkan 1.4.312 ({maker} {name} (0x{id:08X})), {maker})")
        }
        _ => return None,
    };
    Some(Gpu {
        vendor: format!("Google Inc. ({maker})"),
        renderer,
    })
}

/// The cards such a computer may have, each in the words of Chrome.
pub fn cards(kind: DeviceKind) -> impl Iterator<Item = (&'static Card, Gpu)> {
    let known = CARDS.iter();
    known.filter_map(move |card| Some((card, gpu_of(card, kind)?)))
}

/// The card behind the words. `None`: it was brought from elsewhere, and nobody here knows what it
/// goes with.
pub fn card_of(gpu: &Gpu, kind: DeviceKind) -> Option<&'static Card> {
    let name = gpu.name();
    let mut named = CARDS
        .iter()
        .filter(|card| card.name == name || card.mesa == name);
    named.find(|card| gpu_of(card, kind).as_ref() == Some(gpu))
}

impl Card {
    pub fn goes_with(&self, cores: u16) -> bool {
        (self.cores.0..=self.cores.1).contains(&common(cores))
    }

    /// Whether the version of its system takes the processor it is part of.
    pub fn runs(&self, version: &str) -> bool {
        !self.is_before_11 || version != "11"
    }

    /// Whether some processor it goes with is no faster than one with so many `cores`.
    pub fn fits(&self, cores: u16) -> bool {
        self.cores.0 <= common(cores)
    }
}

/// The processor to look for company with. A rented server often has fewer cores than any computer
/// that is sold; it is taken for the weakest of those, else nothing would go with it.
pub fn common(cores: u16) -> u16 {
    cores.max(COMMON_CORES[0])
}

/// Nobody sells a processor like that with less, in gigabytes.
pub fn least_memory(cores: u16) -> u16 {
    if cores > 4 { 8 } else { 4 }
}

/// Everything the screens of laptops, or else the monitors on desks, may show.
pub fn screens(is_in_laptops: bool) -> impl Iterator<Item = Shown> {
    let panels = PANELS.iter();
    let panels = panels.filter(move |panel| panel.is_in_laptops == is_in_laptops);
    panels.flat_map(at_every_scale)
}

fn at_every_scale(panel: &'static Panel) -> impl Iterator<Item = Shown> {
    let shown = |density: &u16| {
        let scale = u32::from(*density);
        let css = |pixels: u32| (pixels * 10_000 + scale / 2) / scale;
        Shown::new(css(panel.width), css(panel.height), *density)
    };
    panel.scales.iter().map(shown)
}

/// What the same screen shows at each of its scales. Empty: nobody has a screen like that.
pub fn rescaled(is_in_laptops: bool, screen: ScreenSize, density: u16) -> Vec<Shown> {
    let present = Shown::new(screen.width, screen.height, density);
    let mut panels = PANELS.iter();
    let same = panels.find(|panel| {
        panel.is_in_laptops == is_in_laptops && at_every_scale(panel).any(|shown| shown == present)
    });
    let mut shown: Vec<Shown> = same.map(at_every_scale).into_iter().flatten().collect();
    shown.sort_unstable_by_key(|shown| shown.density);
    shown
}
