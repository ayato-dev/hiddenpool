//! The devices a profile can pass for, as a person sees them.

use gpui_kit::{App, SharedString, Window, px};
use hp_domain::identity::DeviceKind;
use hp_domain::profile::EngineId;
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::{Glyph, Icon};

use crate::ui::i18n;

const PICTURE: gpui_kit::Pixels = px(28.);

/// What the search calls it.
pub fn key(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::This => "this",
        DeviceKind::Windows => "windows",
        DeviceKind::Mac => "mac",
        DeviceKind::Linux => "linux",
        DeviceKind::Android => "android",
    }
}

pub fn name(kind: DeviceKind, cx: &App) -> SharedString {
    i18n::text(&format!("device.name.{}", key(kind)), cx)
}

/// What a person should know before choosing it.
pub fn about(kind: DeviceKind, cx: &App) -> SharedString {
    i18n::text(&format!("device.about.{}", key(kind)), cx)
}

pub fn icon(kind: DeviceKind) -> Icon {
    match kind {
        DeviceKind::This => Icon::Monitor,
        DeviceKind::Windows => Icon::Windows,
        DeviceKind::Mac => Icon::Laptop,
        DeviceKind::Linux => Icon::Terminal,
        DeviceKind::Android => Icon::Phone,
    }
}

/// All devices the browser can pass for, side by side.
pub fn tiles(
    id: &'static str,
    engine: &EngineId,
    chosen: DeviceKind,
    choose: impl Fn(DeviceKind, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> Choices {
    let kinds = DeviceKind::ALL.into_iter().filter(|kind| kind.fits(engine));
    let tiles = kinds.map(|kind| {
        let choose = choose.clone();
        Choice::new(name(kind, cx), kind == chosen, move |window, cx| {
            choose(kind, window, cx);
        })
        .picture(Glyph::new(icon(kind), PICTURE))
        .small()
    });
    Choices::new(id, i18n::text("device.title", cx), tiles).wide()
}
