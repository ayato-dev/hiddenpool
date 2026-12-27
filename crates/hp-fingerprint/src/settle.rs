//! Whoever changes one part of a computer changes others with it: another processor needs another
//! card, a laptop has a battery, and a screen shows less at a larger scale.

use hp_domain::identity::{
    Computer, Device, DeviceKind, DeviceParts, Gpu, Identity, Machine, ScreenSize,
};
use hp_domain::profile::EngineId;

use crate::catalogue::{Card, Form, Shown};
use crate::edit::take_version;
use crate::offer::{Limits, limits};
use crate::{Draw, devices, fits};

/// Whatever is not among the `named` parts gives way to the nearest that goes with those that are.
/// `before`: the same device without them. A card from elsewhere is left alone with all of its
/// company: nobody here knows what it goes with.
pub fn settle(new: &mut Identity, named: &DeviceParts, before: &Identity, computer: &Computer) {
    let is_about_parts = named.gpu.is_some()
        || named.cores.is_some()
        || named.screen.is_some()
        || named.density.is_some();
    let kind = new.kind();
    if !is_about_parts || !matches!(kind, DeviceKind::Windows | DeviceKind::Linux) {
        return;
    }
    let limits = limits(new, computer);
    let (Some(device), Some(old), Some(screen)) = (&mut new.device, &before.device, new.screen)
    else {
        return;
    };
    let Machine::AliasMode {
        cores: Some(cores),
        memory: Some(memory),
        ..
    } = &mut new.machine
    else {
        return;
    };
    let Some(mut card) = fits::card_of(&device.gpu, kind) else {
        return;
    };
    if !card.goes_with(*cores) {
        if named.gpu.is_some() && named.cores.is_none() {
            let fitting = limits.cores.iter().copied();
            let fitting = fitting.filter(|cores| card.goes_with(*cores));
            *cores = nearest(fitting, *cores).unwrap_or(*cores);
        } else if named.cores.is_some()
            && named.gpu.is_none()
            && let Some((other, gpu)) = like(card, *cores, kind, &new.os.version)
        {
            card = other;
            device.gpu = gpu;
        }
    }
    let was = fits::card_of(&old.gpu, kind);
    if was.is_none_or(|was| was.is_in_laptops != card.is_in_laptops) {
        change_outside(device, card, named, &mut Draw::new(&new.seed, "outside"));
    }
    let least = fits::least_memory(*cores);
    if named.memory.is_none() && *memory < least {
        let fitting = limits.memory.iter().copied().filter(|size| *size >= least);
        *memory = nearest(fitting, *memory).unwrap_or(*memory);
    }
    let has_other_card = was.is_none_or(|was| was.id != card.id);
    let systems = devices::systems(device, &EngineId::ALIASMODE, computer);
    let shown = match (named.screen, named.density) {
        (Some(_), Some(_)) => None,
        // The same screen at another scale shows more or less.
        (None, Some(density)) => {
            let same = fits::rescaled(card.is_in_laptops, screen, old.density);
            same.into_iter().find(|shown| shown.density == density)
        }
        (named, None) => screen_for(card, screen, device.density, named, &limits),
    };
    if let Some(shown) = shown.filter(|shown| limits.screens.contains(&shown.size())) {
        new.screen = Some(shown.size());
        device.density = shown.density;
    }
    if has_other_card
        && !systems.contains(&new.os.version)
        && let Some(version) = systems.first()
    {
        take_version(new, version, computer);
    }
}

/// The nearest to `present`.
fn nearest(values: impl Iterator<Item = u16>, present: u16) -> Option<u16> {
    values.min_by_key(|value| value.abs_diff(present))
}

/// The card most like `present` that is sold with so many `cores` and goes with the system.
fn like(
    present: &Card,
    cores: u16,
    kind: DeviceKind,
    version: &str,
) -> Option<(&'static Card, Gpu)> {
    let goes = |card: &Card| card.goes_with(cores) && card.runs(version);
    let fitting = fits::cards(kind).filter(|(card, _)| goes(card));
    fitting.min_by_key(|(card, _)| {
        let is_of_other_form = card.is_in_laptops != present.is_in_laptops;
        (is_of_other_form, card.maker != present.maker)
    })
}

/// A laptop has become a computer on a desk, or the other way round.
fn change_outside(device: &mut Device, card: &Card, named: &DeviceParts, draw: &mut Draw) {
    let form = if card.is_in_laptops {
        Form::Laptop
    } else {
        Form::Desktop
    };
    let (battery, cameras, microphones) = devices::outside(form, draw);
    if named.battery.is_none() {
        device.battery = battery;
    }
    device.cameras = named.cameras.unwrap_or(cameras);
    device.microphones = named.microphones.unwrap_or(microphones);
}

/// The scale of the `named` screen, or a screen near the present one. `None`: the present one may
/// stay at its scale.
fn screen_for(
    card: &Card,
    screen: ScreenSize,
    density: u16,
    named: Option<ScreenSize>,
    limits: &Limits,
) -> Option<Shown> {
    if !fits::rescaled(card.is_in_laptops, screen, density).is_empty() {
        return None;
    }
    let is_wanted = |shown: &Shown| named.is_none_or(|named| shown.size() == named);
    let fitting = fits::screens(card.is_in_laptops);
    let fitting =
        fitting.filter(|shown| limits.screens.contains(&shown.size()) && is_wanted(shown));
    fitting.min_by_key(|shown| {
        shown.width.abs_diff(screen.width) + shown.height.abs_diff(screen.height)
    })
}
