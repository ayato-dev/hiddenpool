//! The masked beasts: every profile has its own, drawn from the profile's id (07 §16.5). A
//! beast sleeps while its profile is stopped and looks around while it works. The yellow one
//! is the mark of HiddenPool.

use gpui_kit::{
    App, Bounds, Hsla, IntoElement, Pixels, RenderOnce, Styled as _, Window, canvas, rgb,
};
use sha2::{Digest as _, Sha256};

use crate::{pixels, tokens};

/// Pixels on each side of the picture.
const SIDE: u8 = 10;
/// The rows of the mask.
const MASK: [u8; 2] = [4, 5];
/// The columns of the eyes.
const EYES: [u8; 4] = [2, 3, 6, 7];

/// Body and shade.
const DARK: u32 = 0x13_1313;
const COATS: [(u32, u32); 8] = [
    (0xFF_7A45, 0xE8_5A24),
    (0xFF_C21A, 0xE5_A400),
    (0x3E_7BFA, 0x22_59D6),
    (0x17_B26A, 0x0E_8F53),
    (0xF0_6BB0, 0xD3_4791),
    (0x8B_6CF0, 0x6D_4CD8),
    (0x25_B7D3, 0x14_95AF),
    (0xE5_484D, 0xC2_2F35),
];
const MARK_COAT: (u32, u32) = (0xFF_D21F, 0xF0_C000);

type Cells = &'static [(u8, u8)];

/// Pixels above and beside the head: a cat, a stem, horns, a crown, a hare.
const EARS: [Cells; 5] = [
    &[(1, 0), (8, 0), (1, 1), (2, 1), (7, 1), (8, 1)],
    &[(4, 0), (5, 0), (4, 1)],
    &[(0, 1), (9, 1), (0, 2), (9, 2)],
    &[(2, 1), (4, 1), (5, 1), (7, 1)],
    &[(2, 0), (7, 0), (2, 1), (3, 1), (6, 1), (7, 1)],
];
const MOUTHS: [Cells; 4] = [
    &[(4, 7), (5, 7)],
    &[(3, 7), (4, 8), (5, 8), (6, 7)],
    &[(3, 7), (4, 7), (5, 7), (6, 7)],
    &[(5, 7)],
];
/// Pixels cut off the corners of the head.
const CUTS: [Cells; 3] = [
    &[],
    &[(1, 2), (8, 2), (1, 9), (8, 9)],
    &[(1, 2), (2, 2), (7, 2), (8, 2), (1, 9), (8, 9)],
];

/// How one beast looks. The same id always gives the same beast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Beast {
    coat: (u32, u32),
    ears: Cells,
    mouth: Cells,
    cut: Cells,
    cheeks: bool,
    looks_right: bool,
}

/// What a pixel of the picture is part of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Body,
    Shade,
    Mask,
    ClosedEye,
    OpenEye,
    Pupil,
}

fn pick<T: Copy, const N: usize>(from: [T; N], byte: u8) -> T {
    from[usize::from(byte) % N]
}

impl Beast {
    /// The mark of HiddenPool.
    pub const MARK: Self = Self {
        coat: MARK_COAT,
        ears: EARS[0],
        mouth: &[],
        cut: CUTS[0],
        cheeks: false,
        looks_right: false,
    };

    #[must_use]
    pub fn from_id(id: &str) -> Self {
        let hash = Sha256::digest(id.as_bytes());
        Self {
            coat: pick(COATS, hash[0]),
            cut: pick(CUTS, hash[1]),
            ears: pick(EARS, hash[2]),
            looks_right: hash[3].is_multiple_of(2),
            mouth: pick(MOUTHS, hash[4]),
            cheeks: hash[5].is_multiple_of(2),
        }
    }

    fn part(&self, column: u8, row: u8, awake: bool) -> Option<Part> {
        let at = (column, row);
        if MASK.contains(&row) {
            return Some(match (awake, EYES.contains(&column)) {
                (true, true) if row == MASK[1] && self.is_pupil(column) => Part::Pupil,
                (true, true) => Part::OpenEye,
                (false, true) if row == MASK[1] => Part::ClosedEye,
                _ => Part::Mask,
            });
        }
        if self.ears.contains(&at) {
            return Some(Part::Body);
        }
        let on_head = (1..=8).contains(&column) && (2..=9).contains(&row);
        if !on_head || self.cut.contains(&at) {
            return None;
        }
        let on_cheek = self.cheeks && row == 7 && (column == 1 || column == 8);
        Some(if row == 9 || on_cheek || self.mouth.contains(&at) {
            Part::Shade
        } else {
            Part::Body
        })
    }

    fn is_pupil(&self, column: u8) -> bool {
        let shift = u8::from(self.looks_right);
        column == EYES[0] + shift || column == EYES[2] + shift
    }

    /// The colour of a part as `0xRRGGBB`. The mask has none of its own: it follows the theme.
    fn hex(&self, part: Part) -> Option<u32> {
        match part {
            Part::Body => Some(self.coat.0),
            Part::Shade => Some(self.coat.1),
            Part::Mask => None,
            Part::ClosedEye => Some(0x8E_8E88),
            Part::OpenEye => Some(0xFF_FFFF),
            Part::Pupil => Some(DARK),
        }
    }

    /// Paints the beast with open eyes, in the colours of any theme.
    pub(crate) fn paint(self, bounds: Bounds<Pixels>, mask: Hsla, window: &mut Window) {
        self.paint_as(bounds, mask, true, window);
    }

    fn paint_as(self, bounds: Bounds<Pixels>, mask: Hsla, awake: bool, window: &mut Window) {
        let runs = pixels::runs(SIDE, |column, row| {
            let part = self.part(column, row, awake)?;
            Some(self.hex(part).map_or(mask, |hex| rgb(hex).into()))
        });
        pixels::paint(bounds, SIDE, runs, window);
    }

    /// The beast as RGBA rows of `size`×`size` pixels, for the tray.
    #[must_use]
    pub fn rgba(&self, size: u32) -> Vec<u8> {
        let side = u32::from(SIDE);
        // The largest whole scale that fits, centred: fractions would blur the pixels.
        let scale = (size / side).max(1);
        let margin = size.saturating_sub(side * scale) / 2;
        let cell = |at: u32| u8::try_from(at.checked_sub(margin)? / scale).ok();
        (0..size)
            .flat_map(|y| (0..size).map(move |x| (x, y)))
            .flat_map(|(x, y)| {
                let part = cell(x)
                    .zip(cell(y))
                    .filter(|&(column, row)| column < SIDE && row < SIDE)
                    .and_then(|(column, row)| self.part(column, row, true));
                part.map_or([0; 4], |part| {
                    let hex = self.hex(part).unwrap_or(DARK);
                    (hex << 8 | 0xFF).to_be_bytes()
                })
            })
            .collect()
    }
}

/// A beast on screen. It is a picture for the eyes only: a screen reader hears the name of the
/// profile instead.
#[derive(Debug, IntoElement)]
pub struct BeastPicture {
    beast: Beast,
    size: Pixels,
    awake: bool,
}

impl BeastPicture {
    /// Sizes that are multiples of ten keep the pixels square.
    #[must_use]
    pub fn new(beast: Beast, size: Pixels, awake: bool) -> Self {
        Self { beast, size, awake }
    }
}

impl RenderOnce for BeastPicture {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let mask = tokens(cx).beast_mask;
        let Self { beast, size, awake } = self;
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| beast.paint_as(bounds, mask, awake, window),
        )
        .flex_none()
        .size(size)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn face(beast: Beast, awake: bool) -> Vec<Option<Part>> {
        (0..SIDE)
            .flat_map(|row| (0..SIDE).map(move |column| beast.part(column, row, awake)))
            .collect()
    }

    #[test]
    fn a_profile_keeps_its_beast_and_most_profiles_differ() {
        assert_eq!(Beast::from_id("shop-de-001"), Beast::from_id("shop-de-001"));
        let looks: HashSet<String> = (0..200)
            .map(|ix| format!("{:?}", Beast::from_id(&format!("profile-{ix}"))))
            .collect();
        assert!(looks.len() > 150, "only {} looks", looks.len());
    }

    #[test]
    fn a_beast_opens_its_eyes_and_changes_nothing_else() {
        let beast = Beast::from_id("shop-de-001");
        let (asleep, awake) = (face(beast, false), face(beast, true));
        assert!(!asleep.contains(&Some(Part::OpenEye)));
        assert!(awake.contains(&Some(Part::OpenEye)) && awake.contains(&Some(Part::Pupil)));
        for (cell, (before, after)) in asleep.iter().zip(&awake).enumerate() {
            let in_mask = MASK.contains(&u8::try_from(cell / usize::from(SIDE)).unwrap());
            assert!(before == after || in_mask, "cell {cell} changed");
        }
    }

    #[test]
    fn the_tray_picture_has_the_asked_size_and_a_clear_edge() {
        for size in [16, 20, 32, 48] {
            let picture = Beast::MARK.rgba(size);
            assert_eq!(picture.len(), (size * size * 4) as usize);
            let opaque = picture.chunks(4).filter(|pixel| pixel[3] == 255).count();
            assert!(opaque > 0 && opaque < (size * size) as usize);
        }
        let yellow = [0xFF, 0xD2, 0x1F, 0xFF];
        assert!(Beast::MARK.rgba(20).chunks(4).any(|pixel| pixel == yellow));
    }
}
