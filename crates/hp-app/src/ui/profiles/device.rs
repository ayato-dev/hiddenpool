//! The devices a profile can pass for, as a person sees them.

use gpui_kit::{AnyElement, App, IntoElement as _, Pixels, SharedString, Window, px};
use hp_domain::identity::DeviceKind;
use hp_domain::profile::EngineId;
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::{Glyph, Icon, Logo, LogoPicture};

use crate::ui::i18n;

const PICTURE: Pixels = px(28.);
/// The icon of this very computer.
pub const THIS: Icon = Icon::Monitor;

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

/// What a person should know before choosing it.
pub fn about(kind: DeviceKind, cx: &App) -> SharedString {
    i18n::text(&format!("device.about.{}", key(kind)), cx)
}

/// The logo of the system. This very computer has none: it is not about the system there.
pub fn logo(kind: DeviceKind) -> Option<Logo> {
    match kind {
        DeviceKind::This => None,
        DeviceKind::Windows => Some(Logo::Windows),
        DeviceKind::Mac | DeviceKind::Iphone => Some(Logo::Apple),
        DeviceKind::Linux => Some(Logo::Linux),
        DeviceKind::Android => Some(Logo::Android),
    }
}

/// The logo, or a monitor for this computer.
pub fn sign(kind: DeviceKind, size: Pixels) -> AnyElement {
    match logo(kind) {
        Some(logo) => LogoPicture::new(logo, size).into_any_element(),
        None => Glyph::new(THIS, size).into_any_element(),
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
        .picture(sign(kind, PICTURE))
        .small()
    });
    Choices::new(id, i18n::text("device.title", cx), tiles).wide()
}
