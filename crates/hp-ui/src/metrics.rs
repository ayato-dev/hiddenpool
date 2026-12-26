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
/// Where two lines of one group meet.
pub const RADIUS_JOINT: Pixels = px(5.);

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
/// From the side of a field, or of anything else with words on a ground of its own, to the
/// words: they begin on one line in whatever lies one below the other.
pub const FIELD_SPACE: Pixels = px(14.);
/// From its top to the first line. A ground with one line of words is as high as a field.
pub const FIELD_TOP: Pixels = px(13.);
/// Round the answers in a row with a ground of their own. With it their corners go along
/// with those of the row.
pub const TRACK_SPACE: Pixels = px(4.);
/// The glow round a field with the keyboard. A list that scrolls leaves room for it, and so do
/// the lines of a group.
pub const GLOW: Pixels = px(3.);

/// A row of a list, and one of a single line.
pub const ROW: Pixels = px(72.);
pub const ROW_DENSE: Pixels = px(52.);
/// A bar over the page: a message, or what to do with the chosen rows.
pub const BAR: Pixels = px(64.);
/// The names of the columns above the rows.
pub const ROW_HEADER: Pixels = px(36.);
/// The place of the picture of a row.
pub const ROW_HEAD: Pixels = px(76.);
pub const ROW_HEAD_DENSE: Pixels = px(60.);
/// The button at the end of a row, with the space after it.
pub const ROW_ACTION: Pixels = px(160.);
pub const ROW_ACTION_SPACE: Pixels = px(12.);
/// One of the two lines of a row, and the space between them.
pub const ROW_LINE: Pixels = px(20.);
pub const ROW_LINE_SPACE: Pixels = px(2.);
/// Between two values of a row, and between the last of them and the button.
pub const ROW_VALUE_SPACE: Pixels = px(24.);

/// Space inside an island and inside a window.
pub const ISLAND_SPACE: Pixels = px(8.);
pub const WINDOW_SPACE: Pixels = px(26.);

/// From top to bottom in a window: below its heading, between its parts, between the lines of
/// one part, above its buttons.
pub const TITLE_SPACE: Pixels = px(16.);
pub const PART_SPACE: Pixels = px(14.);
/// Above the name of a group of lines.
pub const SECTION_SPACE: Pixels = px(24.);
pub const LINE_SPACE: Pixels = px(8.);
pub const FOOT_SPACE: Pixels = px(22.);
/// How high the parts of a dialog are before they scroll.
pub const WINDOW_PARTS: Pixels = px(560.);

/// Windows in the middle of the screen.
pub const WINDOW: Pixels = px(600.);
pub const WINDOW_WIDE: Pixels = px(760.);
pub const TOAST: Pixels = px(400.);
/// What a dialog needs besides the list in it: the space round it and at its edges, the heading
/// or the search, and the buttons.
pub const DIALOG_REST: Pixels = px(200.);

/// The place of a picture before the words of a value: as wide as the widest of them, a flag.
pub const SIGN: Pixels = px(24.);

/// From the edge of a line of a form to its value: the values stand one below the other.
pub const FORM_NAME: Pixels = px(150.);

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

/// Flags keep their pixels square at multiples of eight.
pub const FLAG_SMALL: Pixels = px(16.);
pub const FLAG_ROW: Pixels = px(24.);
pub const FLAG_LARGE: Pixels = px(48.);

/// The picture of a profile: its tile, and the pixels in it, square at multiples of ten.
pub const PICTURE_SMALL: Pixels = px(36.);
pub const PICTURE: Pixels = px(50.);
pub const PICTURE_LARGE: Pixels = px(88.);
/// Where one is chosen: six of them fill a window from edge to edge.
pub const PICTURE_OFFERED: Pixels = px(78.);
