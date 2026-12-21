//! Sizes, spacing and corner radii (07 §16.9, §16.10).

use gpui_kit::{Pixels, px};

pub const SIDE_NAV: Pixels = px(232.);
pub const NAV_ITEM: Pixels = px(44.);
/// The brand line at the top of the side menu.
pub const BRAND: Pixels = px(64.);
pub const WINDOW_BAR: Pixels = px(40.);
pub const CAPTION_BUTTON: Pixels = px(46.);

/// Side padding of a page.
pub const PAGE: Pixels = px(32.);
pub const SEARCH: Pixels = px(264.);
pub const SECTION_LIST: Pixels = px(176.);
pub const SETTINGS_WIDTH: Pixels = px(640.);
pub const DIALOG: Pixels = px(520.);
pub const PALETTE: Pixels = px(640.);
pub const TOAST: Pixels = px(380.);

/// How deep the water at the bottom of the window is while nothing works.
pub const WATER: Pixels = px(100.);

/// Buttons, fields and lists of choices.
pub const CONTROL: Pixels = px(40.);
pub const ICON: Pixels = px(20.);
pub const ICON_SMALL: Pixels = px(18.);
/// The icon in front of a setting.
pub const ICON_LARGE: Pixels = px(22.);

/// Corners are small, like those of pool tiles: controls, then dialogs and everything that
/// floats.
pub const RADIUS: Pixels = px(6.);
pub const RADIUS_LARGE: Pixels = px(8.);
