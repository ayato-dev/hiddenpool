//! The devices a browser can pass for, in pixels like the beasts and the flags (07 §16.5).
//! They are drawings of our own and not the logos of the systems: one body with its shade
//! below and light on it, so that all of them read as one set.

use std::sync::LazyLock;

use gpui_kit::{
    App, Hsla, IntoElement, Pixels, RenderOnce, Styled as _, Window, canvas, rgb, white,
};

use crate::pixels::{self, Letters, Run};
use crate::theme::blend;

/// Pixels on each side of a picture. An odd number has a middle: for a beak, for the bar of a
/// window.
const SIDE: u8 = 9;
/// The beak and the feet of the penguin.
const ORANGE: u32 = 0xFF_8A2B;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Device {
    /// The very computer the program runs on.
    This,
    Windows,
    Mac,
    Linux,
    Android,
    Iphone,
}

/// The letters of [`Letters`], and `*` for what is [`ORANGE`].
type Drawing = Letters<{ SIDE as usize }>;

const MONITOR: Drawing = [
    "#########",
    "#ooooooo#",
    "#ooooooo#",
    "#ooooooo#",
    "#ooooooo#",
    "#########",
    "+++++++++",
    "...###...",
    "..+++++..",
];
const WINDOW: Drawing = [
    "#########",
    "#ooo#ooo#",
    "#ooo#ooo#",
    "#ooo#ooo#",
    "#########",
    "#ooo#ooo#",
    "#ooo#ooo#",
    "#ooo#ooo#",
    "+++++++++",
];
const LAPTOP: Drawing = [
    ".........",
    ".#######.",
    ".#ooooo#.",
    ".#ooooo#.",
    ".#ooooo#.",
    ".#ooooo#.",
    ".#######.",
    "###+++###",
    "+++++++++",
];
const PENGUIN: Drawing = [
    "..#####..",
    ".#######.",
    ".#o###o#.",
    ".##***##.",
    ".#ooooo#.",
    "##ooooo##",
    "+#ooooo#+",
    ".#ooooo#.",
    ".***.***.",
];
const ROBOT: Drawing = [
    ".#.....#.",
    "..#...#..",
    "..#####..",
    ".#######.",
    "##o###o##",
    "#########",
    ".........",
    "#########",
    "+++++++++",
];
const PHONE: Drawing = [
    "..#####..",
    "..#o#o#..",
    "..#ooo#..",
    "..#ooo#..",
    "..#ooo#..",
    "..#ooo#..",
    "..#ooo#..",
    "..#####..",
    "..+++++..",
];

impl Device {
    /// In the order they are declared in.
    const ALL: [Self; 6] = [
        Self::This,
        Self::Windows,
        Self::Mac,
        Self::Linux,
        Self::Android,
        Self::Iphone,
    ];

    /// The picture and the colour of its body, the same in both themes.
    fn look(self) -> (&'static Drawing, u32) {
        match self {
            Self::This => (&MONITOR, 0xF2_B705),
            Self::Windows => (&WINDOW, 0x3F_8CFF),
            Self::Mac => (&LAPTOP, 0x9B_9B9B),
            Self::Linux => (&PENGUIN, 0x5B_6680),
            Self::Android => (&ROBOT, 0x35_C25E),
            Self::Iphone => (&PHONE, 0xA6_78F5),
        }
    }

    fn draw(self) -> Vec<Run> {
        let (drawing, body) = self.look();
        let body: Hsla = rgb(body).into();
        let shade = pixels::shade(body);
        // Not quite white: a screen has to be seen on a white island too.
        let light = blend(white(), body, 0.8);
        pixels::runs(SIDE, |column, row| {
            match pixels::letter(drawing, column, row) {
                b'#' => Some(body),
                b'+' => Some(shade),
                b'o' => Some(light),
                b'*' => Some(rgb(ORANGE).into()),
                _ => None,
            }
        })
    }

    /// Drawn once: a list shows the same few pictures in all its rows.
    fn runs(self) -> &'static [Run] {
        static DRAWN: LazyLock<[Vec<Run>; Device::ALL.len()]> =
            LazyLock::new(|| Device::ALL.map(Device::draw));
        &DRAWN[self as usize]
    }
}

/// A device on screen. It is for the eyes only: its name always stands beside it.
#[derive(Debug, IntoElement)]
pub struct DevicePicture {
    device: Device,
    size: Pixels,
}

impl DevicePicture {
    /// The pixels are square at sizes that are multiples of nine.
    #[must_use]
    pub fn new(device: Device, size: Pixels) -> Self {
        Self { device, size }
    }
}

impl RenderOnce for DevicePicture {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let runs = self.device.runs();
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                pixels::paint(bounds, SIDE, runs.iter().copied(), window);
            },
        )
        .flex_none()
        .size(self.size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics;

    #[test]
    fn every_picture_is_whole_and_stands_in_the_middle() {
        for device in Device::ALL {
            let (drawing, _) = device.look();
            for row in drawing {
                assert_eq!(row.len(), usize::from(SIDE), "{device:?}: {row}");
                assert!(
                    row.chars().all(|c| "#+o*.".contains(c)),
                    "{device:?}: {row}"
                );
                assert!(row.chars().eq(row.chars().rev()), "{device:?}: {row}");
            }
        }
    }

    #[test]
    fn every_device_has_a_shape_and_a_colour_of_its_own() {
        for (ix, device) in Device::ALL.into_iter().enumerate() {
            assert_eq!(device as usize, ix, "{device:?} is out of order");
            let (drawing, body) = device.look();
            for other in &Device::ALL[..ix] {
                let (other_drawing, other_body) = other.look();
                assert_ne!(drawing, other_drawing, "{device:?} and {other:?}");
                assert_ne!(body, other_body, "{device:?} and {other:?}");
            }
        }
    }

    #[test]
    fn the_pixels_are_whole_on_every_usual_screen() {
        for size in [metrics::DEVICE, metrics::DEVICE_LARGE] {
            for scale in [1., 1.5, 2.] {
                let pixel = size / gpui_kit::px(1.) * scale / f32::from(SIDE);
                assert_eq!(pixel.fract(), 0., "{size:?} at {scale}");
            }
        }
    }
}
