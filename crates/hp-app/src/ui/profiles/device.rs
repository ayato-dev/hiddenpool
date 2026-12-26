//! The devices a profile can pass for, as a person sees them.

use gpui_kit::{App, IntoElement, SharedString, Window};
use hp_domain::identity::{DeviceKind, OsFamily};
use hp_domain::profile::EngineId;
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::tile::Tile;
use hp_ui::{Icon, Tone, metrics};

use crate::ui::i18n;

/// What the search calls it.
pub fn key(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::This => "this",
        DeviceKind::Windows => "windows",
        DeviceKind::Mac => "mac",
        DeviceKind::Linux => "linux",
        DeviceKind::Android => "android",
        DeviceKind::Iphone => "iphone",
    }
}

pub fn name(kind: DeviceKind, cx: &App) -> SharedString {
    i18n::text(&format!("device.name.{}", key(kind)), cx)
}

/// The icon of it and its colour.
fn sign(kind: DeviceKind) -> (Icon, Tone) {
    match kind {
        DeviceKind::This => (Icon::Monitor, Tone::Teal),
        DeviceKind::Windows => (Icon::Grid, Tone::Sky),
        DeviceKind::Mac => (Icon::Laptop, Tone::Sand),
        DeviceKind::Linux => (Icon::Terminal, Tone::Peach),
        DeviceKind::Android => (Icon::Robot, Tone::Mint),
        DeviceKind::Iphone => (Icon::Phone, Tone::Lilac),
    }
}

pub fn icon(kind: DeviceKind) -> Icon {
    sign(kind).0
}

pub fn tile(kind: DeviceKind) -> impl IntoElement {
    let (icon, tone) = sign(kind);
    Tile::new(icon, tone).size(metrics::TILE_SMALL)
}

/// Why a site may see through it. `None`: there is nothing to warn of.
pub fn risk(kind: DeviceKind, engine: &EngineId, cx: &App) -> Option<SharedString> {
    let here = OsFamily::HERE;
    let key = match kind {
        DeviceKind::This => return None,
        DeviceKind::Windows if here == OsFamily::Windows => return None,
        DeviceKind::Mac if here == OsFamily::Macos => return None,
        // Firefox brings the letters of Windows along.
        DeviceKind::Windows if *engine == EngineId::ALIASMODE => "letters",
        DeviceKind::Iphone => "engine",
        DeviceKind::Windows | DeviceKind::Mac | DeviceKind::Linux | DeviceKind::Android => "system",
    };
    Some(i18n::text(&format!("device.risk.{key}"), cx))
}

/// All devices the browser can pass for.
pub fn tiles(
    id: &'static str,
    engine: &EngineId,
    chosen: DeviceKind,
    choose: impl Fn(DeviceKind, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> Choices {
    let kinds = DeviceKind::ALL.into_iter().filter(|kind| kind.fits(engine));
    let tiles: Vec<Choice> = kinds
        .map(|kind| {
            let choose = choose.clone();
            Choice::new(name(kind, cx), kind == chosen, move |window, cx| {
                choose(kind, window, cx);
            })
            .picture(tile(kind))
            .beside()
        })
        .collect();
    // Two full rows, however many there are.
    let columns = if tiles.len() > 4 { 3 } else { 2 };
    let title = i18n::text("device.title", cx);
    Choices::new(id, title, tiles).wide().columns(columns)
}
