//! Draws the identities of profiles (04 §5).
//!
//! A profile shows the real computer wherever the truth is safest: the graphics card, the
//! screen and the system. What differs from profile to profile is drawn from the seed, and what
//! would give the person away, such as rare fonts, is left out.

mod draw;
mod edit;
mod fonts;
mod geo;
mod languages;
mod place;
#[cfg(feature = "test-support")]
pub mod sample;
mod selfcheck;

use hp_domain::identity::{Computer, Geo, Geolocation, Identity, IdentitySeed, Machine, WebRtc};
use hp_domain::profile::EngineId;

pub use draw::Draw;
pub use edit::{choices, edited, grown_into, outgrown};
pub use fonts::stock_fonts;
pub use geo::{GeoBase, GeoError};
pub use languages::languages;
pub use place::{agreed, around, fitted, main_language, question};
pub use selfcheck::{compare, probe};

/// Changes when the same seed begins to give another identity.
pub const DATA_VERSION: &str = "base-1";

/// Numbers of cores that ordinary computers have (04 §7.2, R8).
const COMMON_CORES: [u16; 8] = [4, 6, 8, 12, 16, 20, 24, 32];

/// The identity of a new profile on `computer`. The same seed gives the same identity.
#[must_use]
pub fn generate(
    engine: &EngineId,
    computer: &Computer,
    seed: IdentitySeed,
    now_ms: i64,
) -> Identity {
    let machine = if *engine == EngineId::ALIASMODE {
        Machine::ALIASMODE
    } else {
        Machine::Camoucat {
            cores: cores(&seed, computer.cores),
            fonts: stock_fonts(&computer.os, &computer.fonts),
        }
    };
    let geo = computer
        .language
        .as_deref()
        .zip(computer.time_zone.clone())
        .map(|(language, time_zone)| Geo {
            languages: languages(language, &seed),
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
