//! Draws the device a profile passes for. A site compares what it is told, so everything about a
//! ready device comes from one line of the [catalogue](crate::catalogue), and what is put together
//! by chance goes together by the [rules](crate::fits) of what is sold in one computer.

use std::collections::BTreeSet;

use hp_domain::identity::{
    Computer, Device, DeviceKind, Gpu, Model, Monitor, Os, OsFamily, ScreenSize,
};
use hp_domain::profile::EngineId;

use crate::catalogue::{
    self, AMD, Card, FIREFOX_LINUX, FIREFOX_WINDOWS, Form, Graphics, INTEL, MONITORS, Ready, Shown,
};
use crate::draw::Draw;
use crate::offer::{fitting_memory, narrow};
use crate::{COMMON_CORES, fits, fonts};

/// The monitors of Macs are looked at in full size or in half of it.
pub const MAC_SCALES: [u16; 2] = [10_000, 20_000];

/// Those this computer can pass for.
fn fitting_ready(kind: DeviceKind, engine: &EngineId, computer: &Computer) -> Vec<&'static Ready> {
    let is_chrome = *engine == EngineId::ALIASMODE;
    let can_tell = fitting_memory(kind, computer);
    let most = fits::common(computer.cores);
    let fits = |ready: &&Ready| {
        // A phone has little in common with a computer, and is shown with less.
        if kind.is_phone() {
            return true;
        }
        // In Firefox any of them may stand beside another monitor.
        let has_screen = !is_chrome || shown_here(ready, kind, computer).is_some();
        let has_memory = !is_chrome || ready.memory.iter().any(|size| can_tell.contains(size));
        ready.cores.iter().any(|cores| *cores <= most)
            && has_screen
            && has_memory
            && ready_gpu(ready, kind, engine, computer).is_some()
    };
    catalogue::all(kind, computer).filter(fits).collect()
}

/// Every scale the screen of a computer with Windows or Linux has, the smallest first. A Mac and a
/// phone have only the one they come with.
fn scales(ready: &Ready, kind: DeviceKind) -> Vec<Shown> {
    let own = ready.shown;
    if matches!(kind, DeviceKind::Windows | DeviceKind::Linux) {
        fits::rescaled(ready.form == Form::Laptop, own.size(), own.density)
    } else {
        vec![own]
    }
}

/// The screen of a ready device on this computer: of all it may have the one most like the monitor.
fn shown_here(ready: &Ready, kind: DeviceKind, computer: &Computer) -> Option<Shown> {
    // The usual one is the first among equals.
    let mut screens = vec![ready.shown];
    if ready.form == Form::Desktop {
        screens.extend(beside(kind));
    } else {
        screens.extend(scales(ready, kind));
    }
    screens.retain(|shown| kind.is_phone() || is_within(shown.size(), computer));
    keep_nearest(&mut screens, |shown| Some(*shown), computer);
    screens.first().copied()
}

/// The monitors that may stand beside a computer of the `kind`.
fn beside(kind: DeviceKind) -> impl Iterator<Item = Shown> {
    let is_likely =
        move |shown: &Shown| kind != DeviceKind::Mac || MAC_SCALES.contains(&shown.density);
    fits::screens(false).filter(is_likely)
}

fn is_as_dense(shown: Shown, monitor: Monitor) -> bool {
    u32::from(shown.density) == monitor.scale_percent * 100
}

/// Keeps the `items` whose screens are most like the monitor here. The headers of a page go on telling
/// the scale of that one, and a window that fills it has to fit the screen as well.
fn keep_nearest<T>(items: &mut Vec<T>, shown: impl Fn(&T) -> Option<Shown>, computer: &Computer) {
    let Some(monitor) = computer.monitor else {
        return;
    };
    let real = monitor.css_size();
    let distance = |item: &T| {
        shown(item).map(|shown| {
            let size = shown.width.abs_diff(real.width) + shown.height.abs_diff(real.height);
            (!is_as_dense(shown, monitor), size)
        })
    };
    let Some(least) = items.iter().filter_map(distance).min() else {
        return;
    };
    items.retain(|item| distance(item) == Some(least));
}

/// The ready device that is called `code`.
pub fn known(kind: DeviceKind, code: &str, computer: &Computer) -> Option<&'static Ready> {
    catalogue::all(kind, computer).find(|ready| ready.code == code)
}

/// The code of a phone with this card, or else with this screen, and as much like it as there is
/// one.
pub fn phone_with(
    kind: DeviceKind,
    gpu: Option<&Gpu>,
    screen: Option<ScreenSize>,
    density: Option<u16>,
    computer: &Computer,
    draw: &mut Draw,
) -> Option<String> {
    let own = |ready| ready_gpu(ready, kind, &EngineId::ALIASMODE, computer);
    let has_screen = |ready: &Ready| Some(ready.shown.size()) == screen;
    let phones = catalogue::all(kind, computer);
    let mut fitting: Vec<_> = phones
        .filter(|ready| {
            gpu.map_or_else(|| has_screen(ready), |gpu| own(ready).as_ref() == Some(gpu))
        })
        .collect();
    narrow(&mut fitting, has_screen);
    narrow(&mut fitting, |ready| Some(ready.shown.density) == density);
    one(&fitting, draw).map(|ready| ready.code.to_owned())
}

/// `None`: this browser knows no such card on such a device.
pub fn ready_gpu(
    ready: &Ready,
    kind: DeviceKind,
    engine: &EngineId,
    computer: &Computer,
) -> Option<Gpu> {
    let is_chrome = *engine == EngineId::ALIASMODE;
    match ready.graphics {
        Graphics::Built(maker, card) if kind == DeviceKind::Mac => {
            Some(mac_gpu(maker, card, is_chrome))
        }
        Graphics::Built(maker, card) => Some(Gpu {
            vendor: maker.into(),
            renderer: card.into(),
        }),
        Graphics::Card(_) => {
            let card = ready.card()?;
            if is_chrome {
                return fits::gpu_of(card, kind);
            }
            let gpu = fits::gpu_of(card, DeviceKind::Windows)?;
            fitting_gpu(&gpu, kind, engine, computer)
        }
    }
}

/// Whether the profile is still the device its model says, after a change by hand.
pub fn is_ready(
    device: &Device,
    cores: Option<u16>,
    engine: &EngineId,
    computer: &Computer,
) -> bool {
    known(device.kind, &device.model, computer).is_some_and(|ready| {
        let gpu = ready_gpu(ready, device.kind, engine, computer);
        let has_scale = |shown: &Shown| shown.density == device.density;
        gpu.as_ref() == Some(&device.gpu)
            && cores.is_some_and(|cores| cores_of(ready, computer).contains(&cores))
            && (*engine != EngineId::ALIASMODE
                || ready.form == Form::Desktop
                || scales(ready, device.kind).iter().any(has_scale))
    })
}

/// The processors of a ready device that do not promise more than this computer has, or as many
/// cores as it has.
pub fn cores_of(ready: &Ready, computer: &Computer) -> Vec<u16> {
    let real = computer.cores;
    let fitting = ready.cores.iter().copied().filter(|cores| *cores <= real);
    let fitting: Vec<u16> = fitting.collect();
    if fitting.is_empty() {
        return vec![real];
    }
    fitting
}

/// Everything that is drawn for a device.
pub struct Drawn {
    pub device: Device,
    pub os: Os,
    pub screen: ScreenSize,
    pub cores: u16,
    /// 0: its browser does not tell it.
    pub memory: u16,
    pub fonts: Vec<String>,
}

fn size((width, height): (u32, u32)) -> ScreenSize {
    ScreenSize { width, height }
}

fn mac_gpu(maker: &str, card: &str, is_chrome: bool) -> Gpu {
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

/// The graphics cards such a device may have, without repetitions.
pub fn gpus(kind: DeviceKind, engine: &EngineId, computer: &Computer) -> Vec<Gpu> {
    let is_chrome = *engine == EngineId::ALIASMODE;
    let mut gpus: Vec<Gpu> = match kind {
        DeviceKind::This => Vec::new(),
        DeviceKind::Windows | DeviceKind::Linux if is_chrome => {
            fits::cards(kind).map(|(_, gpu)| gpu).collect()
        }
        DeviceKind::Windows => {
            let gpu = |(maker, name): &(&str, &str)| Gpu {
                vendor: format!("Google Inc. ({maker})"),
                renderer: format!("ANGLE ({maker}, {name} Direct3D11 vs_5_0 ps_5_0), or similar"),
            };
            FIREFOX_WINDOWS.iter().map(gpu).collect()
        }
        DeviceKind::Linux => {
            let gpu = |(vendor, name): &(&str, &str)| Gpu {
                vendor: (*vendor).into(),
                renderer: format!("{name}, or similar"),
            };
            FIREFOX_LINUX.iter().map(gpu).collect()
        }
        DeviceKind::Mac | DeviceKind::Android | DeviceKind::Iphone => {
            let all = catalogue::all(kind, computer);
            all.filter_map(|ready| ready_gpu(ready, kind, engine, computer))
                .collect()
        }
    };
    without_repetitions(&mut gpus);
    gpus
}

/// Of the cards a person calls the same only the first stays.
pub fn without_repetitions(gpus: &mut Vec<Gpu>) {
    let mut names = BTreeSet::new();
    gpus.retain(|gpu| names.insert(gpu.name().to_owned()));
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
    if kind.is_phone() {
        let known = gpus(kind, engine, computer);
        return known.into_iter().find(|known| known.name() == gpu.name());
    }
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
        DeviceKind::This | DeviceKind::Android | DeviceKind::Iphone => false,
        DeviceKind::Windows => has(&["Direct3D11"]),
        // The processor shows whether a chip of Apple can be there.
        DeviceKind::Mac => {
            has(&["Metal"]) && has(&["(Apple,"]) == (computer.os.family == OsFamily::Macos)
        }
        DeviceKind::Linux => {
            let is_phones = has(&["Adreno", "Mali", "Xclipse", "PowerVR"]);
            has(&["Vulkan", "OpenGL"]) && !is_phones
        }
    };
    (fits && !is_class && gpu.is_sane()).then(|| gpu.clone())
}

/// The models a device of the `kind` can be on this computer.
pub fn models(kind: DeviceKind, engine: &EngineId, computer: &Computer) -> Vec<Model> {
    let model = |ready: &Ready| Model {
        code: ready.code.into(),
        maker: ready.maker.into(),
        name: ready.full_name(),
    };
    let mut fitting = fitting_ready(kind, engine, computer);
    // Those of one maker stand together, laptops and desktops alike.
    let mut makers: Vec<&str> = Vec::new();
    for ready in &fitting {
        if !makers.contains(&ready.maker) {
            makers.push(ready.maker);
        }
    }
    fitting.sort_by_key(|ready| makers.iter().position(|maker| *maker == ready.maker));
    fitting.into_iter().map(model).collect()
}

/// The versions of the system such a device may have, the newest first.
pub fn systems(device: &Device, engine: &EngineId, computer: &Computer) -> Vec<String> {
    let kind = device.kind;
    let ready = known(kind, &device.model, computer);
    // Firefox tells only the class of its card.
    let card = fits::card_of(&device.gpu, kind).or_else(|| ready.and_then(Ready::card));
    let versions = versions(kind, ready, card, engine, computer);
    versions.into_iter().map(str::to_owned).collect()
}

/// Of a `ready` device, or of one with this `card`.
fn versions(
    kind: DeviceKind,
    ready: Option<&Ready>,
    card: Option<&Card>,
    engine: &EngineId,
    computer: &Computer,
) -> Vec<&'static str> {
    let versions = match ready {
        Some(ready) if kind != DeviceKind::Linux => ready.versions,
        _ => catalogue::versions(kind),
    };
    let has_fonts = kind != DeviceKind::Windows || fonts::has_those_of_11(engine, computer);
    let fits = |version: &&str| {
        (has_fonts || *version != "11") && card.is_none_or(|card| card.runs(version))
    };
    versions.iter().copied().filter(fits).collect()
}

/// Whether the screen is no larger than the monitor of this computer.
pub fn is_within(screen: ScreenSize, computer: &Computer) -> bool {
    let real = computer.monitor.map(Monitor::css_size);
    real.is_none_or(|real| screen.width <= real.width && screen.height <= real.height)
}

/// The screens of such devices that this computer can show, the smallest first. A monitor smaller
/// than any of them shows itself.
pub fn screens(kind: DeviceKind, engine: &EngineId, computer: &Computer) -> Vec<ScreenSize> {
    let mut screens = all_screens(kind, engine, computer);
    // The window of a phone is smaller than any monitor.
    screens.retain(|screen| kind.is_phone() || is_within(*screen, computer));
    if screens.is_empty() {
        screens.extend(computer.monitor.map(Monitor::css_size));
    }
    screens
}

/// `engine`: only Chrome can show another scale than the real one.
fn all_screens(kind: DeviceKind, engine: &EngineId, computer: &Computer) -> Vec<ScreenSize> {
    let has_own_scale = *engine == EngineId::ALIASMODE;
    let is_dense = |monitor: Monitor| monitor.scale_percent >= 200;
    let is_macbook =
        computer.os.family == OsFamily::Macos && computer.monitor.is_some_and(is_dense);
    let of_ready = |kind| catalogue::all(kind, computer).map(|ready| ready.shown.size());
    let mut screens: Vec<ScreenSize> = match kind {
        DeviceKind::Android | DeviceKind::Iphone => of_ready(kind).collect(),
        DeviceKind::This if is_macbook => of_ready(DeviceKind::Mac).collect(),
        DeviceKind::Mac if has_own_scale => of_ready(kind)
            .chain(beside(kind).map(Shown::size))
            .collect(),
        DeviceKind::Windows | DeviceKind::Linux if has_own_scale => {
            let all = fits::screens(true).chain(fits::screens(false));
            all.map(Shown::size).collect()
        }
        _ => MONITORS.into_iter().map(size).collect(),
    };
    screens.sort_unstable_by_key(|screen| (screen.width, screen.height));
    screens.dedup();
    screens
}

/// What a device has on the outside: the battery, the cameras and the microphones.
pub fn outside(form: Form, draw: &mut Draw) -> (Option<u8>, u8, u8) {
    // Any other charge would have to change while somebody works.
    let battery = matches!(form, Form::Laptop | Form::Phone).then_some(Device::FULL);
    let (cameras, microphones) = match form {
        Form::Phone => (2, 1),
        Form::Laptop | Form::AllInOne => (1, 1),
        // Whoever has a camera on the desk has a microphone in it.
        Form::Desktop => [(0, 0), (0, 1), (1, 1)][draw.below(3)],
    };
    (battery, cameras, microphones)
}

/// One of the `items`.
fn one<T: Copy>(items: &[T], draw: &mut Draw) -> Option<T> {
    items.get(draw.below(items.len())).copied()
}

/// The largest screen this computer can show.
fn largest(kind: DeviceKind, engine: &EngineId, computer: &Computer) -> Option<ScreenSize> {
    screens(kind, engine, computer).pop()
}

/// Firefox shows how dense the real screen is, so whatever the device is, this is a monitor beside
/// it, and the one most like that of this computer.
fn monitor_beside(
    kind: DeviceKind,
    engine: &EngineId,
    computer: &Computer,
    draw: &mut Draw,
) -> Option<Shown> {
    let percent = computer
        .monitor
        .map_or(100, |monitor| monitor.scale_percent);
    let density = u16::try_from(percent * 100).unwrap_or(10_000);
    let fitting = screens(kind, engine, computer).into_iter();
    let mut fitting: Vec<Shown> = fitting
        .map(|screen| Shown::new(screen.width, screen.height, density))
        .collect();
    keep_nearest(&mut fitting, |shown| Some(*shown), computer);
    one(&fitting, draw)
}

/// The device of the `kind` that is called `code`.
pub fn model(
    kind: DeviceKind,
    code: &str,
    engine: &EngineId,
    computer: &Computer,
    draw: &mut Draw,
) -> Option<Drawn> {
    whole(known(kind, code, computer)?, kind, engine, computer, draw)
}

/// A ready device with everything about it.
fn whole(
    ready: &Ready,
    kind: DeviceKind,
    engine: &EngineId,
    computer: &Computer,
    draw: &mut Draw,
) -> Option<Drawn> {
    let versions = versions(kind, Some(ready), ready.card(), engine, computer);
    let version = one(&versions, draw).unwrap_or_default();
    let can_tell = fitting_memory(kind, computer);
    let is_told = |size: &u16| kind.is_phone() || can_tell.contains(size);
    let sold: Vec<u16> = ready.memory.iter().copied().filter(is_told).collect();
    let memory = match ready.memory {
        [] => 0,
        // An old computer has less than any of them.
        _ => one(&sold, draw).or(can_tell.last().copied())?,
    };
    let shown = if *engine != EngineId::ALIASMODE {
        monitor_beside(kind, engine, computer, draw)?
    } else if let Some(shown) = shown_here(ready, kind, computer) {
        shown
    } else {
        let screen = largest(kind, engine, computer)?;
        Shown::new(screen.width, screen.height, ready.shown.density)
    };
    let cores = one(&cores_of(ready, computer), draw)?;
    let (battery, cameras, microphones) = outside(ready.form, draw);
    Some(Drawn {
        fonts: fonts::device_fonts(kind, version, engine, computer),
        device: Device {
            kind,
            model: ready.code.into(),
            gpu: ready_gpu(ready, kind, engine, computer)?,
            density: shown.density,
            battery,
            cameras,
            microphones,
        },
        os: Os {
            family: kind.family()?,
            version: version.into(),
        },
        screen: shown.size(),
        cores,
        memory,
    })
}

/// Draws a device of the `kind`. `None`: this computer needs no drawing.
pub fn draw(
    kind: DeviceKind,
    engine: &EngineId,
    computer: &Computer,
    draw: &mut Draw,
) -> Option<Drawn> {
    match kind {
        DeviceKind::This => None,
        DeviceKind::Windows | DeviceKind::Linux => put_together(kind, engine, computer, draw),
        DeviceKind::Mac | DeviceKind::Android | DeviceKind::Iphone => {
            let mut fitting = fitting_ready(kind, engine, computer);
            let shown = |ready: &&Ready| shown_here(ready, kind, computer);
            let is_as_dense = |ready: &&Ready| {
                let both = shown(ready).zip(computer.monitor);
                both.is_some_and(|(shown, monitor)| is_as_dense(shown, monitor))
            };
            // Where no Mac has the scale of the monitor, one is as good as another. In Firefox a
            // monitor of this computer stands beside each.
            if *engine == EngineId::ALIASMODE && fitting.iter().any(is_as_dense) {
                keep_nearest(&mut fitting, shown, computer);
            }
            let smallest = || catalogue::all(kind, computer).min_by_key(|ready| ready.cores);
            let ready = one(&fitting, draw).or_else(smallest)?;
            whole(ready, kind, engine, computer, draw)
        }
    }
}

/// The screens a computer with this `card` may have here: those most like the monitor.
fn screens_with(card: &Card, computer: &Computer) -> Vec<Shown> {
    // Few people have a small monitor on the desk.
    let is_likely = |shown: &Shown| card.is_in_laptops || shown.width >= 1600;
    let some = fits::screens(card.is_in_laptops);
    let some = some.filter(|shown| is_likely(shown) && is_within(shown.size(), computer));
    let mut some: Vec<Shown> = some.collect();
    keep_nearest(&mut some, |shown| Some(*shown), computer);
    some
}

/// A computer somebody has built, or a laptop nobody here knows the name of.
fn put_together(
    kind: DeviceKind,
    engine: &EngineId,
    computer: &Computer,
    draw: &mut Draw,
) -> Option<Drawn> {
    let is_chrome = *engine == EngineId::ALIASMODE;
    let named_as = if is_chrome { kind } else { DeviceKind::Windows };
    let cards: Vec<(_, Gpu)> = fits::cards(named_as).collect();
    let can_be = cards.iter().filter(|(card, _)| card.fits(computer.cores));
    let mut can_be: Vec<_> = can_be.collect();
    if is_chrome {
        let shown = |card: &Card| screens_with(card, computer).first().copied();
        keep_nearest(&mut can_be, |(card, _)| shown(card), computer);
    }
    let (card, gpu) = one(&can_be, draw)?;
    let gpu = fitting_gpu(gpu, kind, engine, computer)?;
    let versions = versions(kind, None, Some(card), engine, computer);
    let version = one(&versions, draw).unwrap_or_default();
    let sold = COMMON_CORES.into_iter();
    let sold = sold.filter(|cores| card.goes_with(*cores) && *cores <= computer.cores);
    let sold: Vec<u16> = sold.collect();
    let cores = one(&sold, draw).unwrap_or(computer.cores);
    // Nobody knows it: what most computers have.
    let memory = fitting_memory(kind, computer);
    let least = fits::least_memory(cores);
    let enough: Vec<u16> = memory
        .iter()
        .copied()
        .filter(|size| *size >= least)
        .collect();
    let memory = one(&enough, draw).or(memory.last().copied())?;
    let shown = if is_chrome {
        let screen = one(&screens_with(card, computer), draw);
        let any = || largest(kind, engine, computer);
        screen.or_else(|| any().map(|size| Shown::new(size.width, size.height, 10_000)))?
    } else {
        monitor_beside(kind, engine, computer, draw)?
    };
    let form = if card.is_in_laptops {
        Form::Laptop
    } else {
        Form::Desktop
    };
    let (battery, cameras, microphones) = outside(form, draw);
    Some(Drawn {
        fonts: fonts::device_fonts(kind, version, engine, computer),
        device: Device {
            kind,
            model: String::new(),
            gpu,
            density: shown.density,
            battery,
            cameras,
            microphones,
        },
        os: Os {
            family: kind.family()?,
            version: version.into(),
        },
        screen: shown.size(),
        cores,
        memory,
    })
}
