//! Sizes (07 §16.9). One place, so that everything a person presses is equally easy to hit.

use gpui_kit::{Pixels, px};

/// Around the window and between the islands.
pub const GAP: Pixels = px(10.);

/// Corners, from the largest thing to the smallest.
pub const RADIUS_WINDOW: Pixels = px(26.);
pub const RADIUS_ISLAND: Pixels = px(22.);
pub const RADIUS_ROW: Pixels = px(16.);
pub const RADIUS: Pixels = px(14.);
pub const RADIUS_SMALL: Pixels = px(10.);

/// The menu with the sections of the program, and one of its lines.
pub const MENU: Pixels = px(232.);
pub const MENU_ROW: Pixels = px(52.);
/// The strip the window is dragged by.
pub const CAPTION: Pixels = px(38.);
/// Above the name of the program on a Mac: the buttons of the window stand there.
pub const TRAFFIC_LIGHTS: Pixels = px(36.);
pub const CAPTION_BUTTON: Pixels = px(44.);

/// A button or a field, and a small one.
pub const CONTROL: Pixels = px(48.);
pub const CONTROL_SMALL: Pixels = px(40.);

/// A row of a list, and one of a single line.
pub const ROW: Pixels = px(72.);
pub const ROW_DENSE: Pixels = px(52.);
/// The names of the columns above the rows.
pub const ROW_HEADER: Pixels = px(36.);
/// The place of the picture of a row.
pub const ROW_HEAD: Pixels = px(76.);
pub const ROW_HEAD_DENSE: Pixels = px(60.);
/// The button at the end of a row.
pub const ROW_ACTION: Pixels = px(148.);

/// Space inside an island and inside a window.
pub const ISLAND_SPACE: Pixels = px(8.);
pub const WINDOW_SPACE: Pixels = px(26.);

/// Windows in the middle of the screen.
pub const WINDOW: Pixels = px(600.);
pub const WINDOW_WIDE: Pixels = px(760.);
pub const TOAST: Pixels = px(400.);

/// The names in a form, so that the values line up, and the values themselves.
pub const FORM_NAME: Pixels = px(140.);
pub const FORM_VALUE: Pixels = px(600. - 2. * 26. - 140.);

/// Tiles with icons: in the menu and in rows, in settings, at the head of a page.
pub const TILE_SMALL: Pixels = px(36.);
pub const TILE: Pixels = px(44.);
pub const TILE_LARGE: Pixels = px(52.);

pub const ICON_SMALL: Pixels = px(16.);
pub const ICON: Pixels = px(20.);

/// The logo of a browser: in a row, and where one is chosen.
pub const LOGO: Pixels = px(24.);
pub const LOGO_LARGE: Pixels = px(48.);

/// The line that shows how far something is.
pub const PROGRESS: Pixels = px(6.);

/// The picture of a device: in a line of words, and where one is chosen. Its pixels are square
/// at multiples of nine.
pub const DEVICE: Pixels = px(18.);
pub const DEVICE_LARGE: Pixels = px(36.);

/// Flags keep their pixels square at multiples of eight.
pub const FLAG_SMALL: Pixels = px(16.);
pub const FLAG_ROW: Pixels = px(24.);
pub const FLAG_LARGE: Pixels = px(48.);

/// The picture of a profile: its tile, and the pixels in it, square at multiples of ten.
pub const PICTURE_SMALL: Pixels = px(36.);
pub const PICTURE: Pixels = px(50.);
pub const PICTURE_LARGE: Pixels = px(88.);
