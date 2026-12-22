//! Sizes (07 §16.9). Cells stand edge to edge, so sizes are heights of bars and rows rather
//! than spaces around things.

use gpui_kit::{Pixels, px};

/// The bar with the sections of the program.
pub const SECTION_BAR: Pixels = px(52.);
pub const CAPTION_BUTTON: Pixels = px(46.);
/// The bar of a page, its main action, a line of a list of sections.
pub const PAGE_BAR: Pixels = px(60.);
pub const ROW: Pixels = px(66.);
pub const SIDE_LIST: Pixels = px(230.);
/// A row of one line, the names of its columns, and the place of its picture.
pub const ROW_DENSE: Pixels = px(44.);
pub const ROW_HEADER: Pixels = px(36.);
pub const ROW_HEAD_DENSE: Pixels = px(60.);
/// The panel at the right edge of a page, and the least the page keeps beside it.
pub const SIDE_PANEL: Pixels = px(396.);
pub const BESIDE_PANEL: Pixels = px(600.);
/// A line of a form in a panel.
pub const FORM_ROW: Pixels = px(52.);
/// The width of the names in a form, so that the values line up.
pub const FORM_NAME: Pixels = px(128.);
/// The cell at the end of a row that does something with it.
pub const ROW_ACTION: Pixels = px(156.);
pub const SETTINGS_WIDTH: Pixels = px(800.);
pub const DIALOG: Pixels = px(520.);
pub const PALETTE: Pixels = px(640.);
pub const TOAST: Pixels = px(380.);

/// Space inside a cell, on the left and on the right.
pub const CELL: Pixels = px(24.);
pub const CELL_SMALL: Pixels = px(18.);

/// The line that shows how far something is.
pub const PROGRESS: Pixels = px(4.);

/// Pixel icons keep their pixels square at multiples of twelve.
pub const ICON_SMALL: Pixels = px(12.);
pub const ICON: Pixels = px(24.);

/// Flags keep their pixels square at multiples of eight.
pub const FLAG_SMALL: Pixels = px(16.);
pub const FLAG_ROW: Pixels = px(32.);
pub const FLAG_LARGE: Pixels = px(48.);

/// Beasts keep their pixels square at multiples of ten.
pub const BEAST_SMALL: Pixels = px(30.);
pub const BEAST: Pixels = px(50.);
/// In a row of a list.
pub const BEAST_ROW: Pixels = px(40.);
pub const BEAST_LARGE: Pixels = px(80.);
