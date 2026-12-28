//! Draws the identities of profiles (04 §5).
//!
//! A profile shows the real computer wherever the truth is safest: the graphics card, the
//! screen and the system. What differs from profile to profile is drawn from the seed, and what
//! would give the person away, such as rare fonts, is left out. A profile that passes for
//! another device gets all of it from [`devices`].

mod catalogue;
mod devices;
mod draw;
mod edit;
mod fits;
mod fonts;
mod geo;
mod languages;
mod offer;
mod place;
mod read;
#[cfg(feature = "test-support")]
pub mod sample;
mod selfcheck;
mod settle;

use hp_domain::identity::{
    Computer, DeviceKind, Geo, Geolocation, Identity, IdentitySeed, Machine, WebRtc,
};
use hp_domain::profile::EngineId;

pub use devices::models;
pub use draw::Draw;
pub use edit::{built, edited, grown_into, outgrown, whole};
pub use fonts::stock_fonts;
pub use geo::{GeoBase, GeoError};
pub use languages::languages;
pub use offer::choices;
pub use place::{agreed, around, fitted, is_same_zone, main_language, question};
pub use read::{read, taken_over};
pub use selfcheck::{Stand, compare, probe};

/// Changes when the same seed begins to give another identity.
pub const DATA_VERSION: &str = "base-4";

/// Numbers of cores that ordinary computers have (04 §7.2, R8).
const COMMON_CORES: [u16; 8] = [4, 6, 8, 12, 16, 20, 24, 32];

/// The identity of a new profile on `computer`. The same seed gives the same identity.
#[must_use]
pub fn generate(
    engine: &EngineId,
    kind: DeviceKind,
    computer: &Computer,
    seed: IdentitySeed,
    now_ms: i64,
) -> Identity {
    let mut identity = of_this_computer(engine, computer, seed, now_ms);
    become_device(&mut identity, engine, kind, computer);
    identity
}

/// Turns the identity into another device; where it is and what the person has chosen for its
/// calls stays.
pub(crate) fn become_device(
    identity: &mut Identity,
    engine: &EngineId,
    kind: DeviceKind,
    computer: &Computer,
) {
    let seed = identity.seed;
    let drawn = devices::draw(kind, engine, computer, &mut Draw::new(&seed, "device"));
    identity.user_agent = None;
    let Some(drawn) = drawn else {
        let own = of_this_computer(engine, computer, seed, identity.created_at);
        identity.device = None;
        identity.noise = false;
        (identity.os, identity.screen, identity.machine) = (own.os, own.screen, own.machine);
        return;
    };
    take_drawn(identity, drawn, computer);
    // Nobody has the graphics card it tells of, so its pictures may differ from all others too.
    // Firefox does that by itself.
    identity.noise = *engine == EngineId::ALIASMODE;
}

pub(crate) fn take_drawn(identity: &mut Identity, drawn: devices::Drawn, computer: &Computer) {
    // Pages measure how many of them really work, and AliasMode never tells more.
    let cores = drawn.cores.min(computer.cores);
    identity.machine = match identity.machine {
        Machine::Camoucat { .. } => Machine::Camoucat {
            cores,
            fonts: drawn.fonts,
        },
        Machine::AliasMode { .. } => Machine::AliasMode {
            cores: Some(cores),
            memory: (drawn.memory != 0).then_some(drawn.memory),
            fonts: drawn.fonts,
        },
    };
    identity.device = Some(drawn.device);
    identity.os = drawn.os;
    identity.screen = Some(drawn.screen);
}

fn of_this_computer(
    engine: &EngineId,
    computer: &Computer,
    seed: IdentitySeed,
    now_ms: i64,
) -> Identity {
    let fonts = stock_fonts(&computer.os, &computer.fonts);
    let machine = if *engine == EngineId::ALIASMODE {
        // It names the graphics card, and what else is in the computer has to go with that.
        Machine::AliasMode {
            cores: None,
            memory: None,
            fonts,
        }
    } else {
        Machine::Camoucat {
            cores: cores(&seed, computer.cores),
            fonts,
        }
    };
    let geo = computer
        .language
        .as_deref()
        .zip(computer.time_zone.clone())
        .map(|(language, time_zone)| Geo {
            languages: languages(language, engine),
            time_zone,
            geolocation: Geolocation::default(),
        });
    Identity {
        seed,
        data_version: DATA_VERSION.to_owned(),
        created_at: now_ms,
        os: computer.os.clone(),
        screen: computer.monitor.map(hp_domain::identity::Monitor::css_size),
        geo,
        has_own_place: false,
        webrtc: WebRtc::default(),
        machine,
        device: None,
        user_agent: None,
        noise: false,
    }
}

/// More cores than the computer has would show in how fast it works.
fn cores(seed: &IdentitySeed, real: u16) -> u16 {
    let fitting = COMMON_CORES.iter().filter(|cores| **cores <= real).count();
    if fitting == 0 {
        return real;
    }
    COMMON_CORES[Draw::new(seed, "hardware").below(fitting)]
}
