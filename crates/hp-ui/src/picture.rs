//! The pictures people know profiles by: pixels on a coloured plate (07 §16.5). A profile has
//! a masked beast drawn from its id until the person chooses something else. A beast sleeps
//! while its profile is stopped and looks around while it works. The yellow one is the
//! mark of HiddenPool.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Hsla, IntoElement, ParentElement as _, Pixels, RenderOnce, Styled as _, Window, canvas,
    div, px, rgb,
};
use sha2::{Digest as _, Sha256};

use crate::pixels::{self, Letters};
use crate::theme::blend;
use crate::tokens;

/// Pixels on each side of a picture.
const SIDE: u8 = 10;
/// The rows of the mask.
const MASK: [u8; 2] = [4, 5];
/// The columns of the eyes.
const EYES: [u8; 4] = [2, 3, 6, 7];

/// The colours of beasts nobody has chosen a colour for.
const COATS: [u32; 8] = [
    0xFF_7A45, 0xFF_C21A, 0x3E_7BFA, 0x17_B26A, 0xF0_6BB0, 0x8B_6CF0, 0x25_B7D3, 0xE5_484D,
];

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

/// What can be on a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Figure {
    Cat,
    Sprout,
    Horns,
    Crown,
    Hare,
    Mail,
    Cart,
    Megaphone,
    Coin,
    Chat,
    Star,
    Heart,
    Bolt,
    Game,
    Music,
    Camera,
    House,
    Globe,
}

type Sign = Letters<{ SIDE as usize }>;

impl Figure {
    /// The ears of a beast, or the picture of a thing.
    fn drawing(self) -> Result<Cells, &'static Sign> {
        let sign: &'static Sign = match self {
            Self::Cat => return Ok(EARS[0]),
            Self::Sprout => return Ok(EARS[1]),
            Self::Horns => return Ok(EARS[2]),
            Self::Crown => return Ok(EARS[3]),
            Self::Hare => return Ok(EARS[4]),
            Self::Mail => &MAIL,
            Self::Cart => &CART,
            Self::Megaphone => &MEGAPHONE,
            Self::Coin => &COIN,
            Self::Chat => &CHAT,
            Self::Star => &STAR,
            Self::Heart => &HEART,
            Self::Bolt => &BOLT,
            Self::Game => &GAME,
            Self::Music => &MUSIC,
            Self::Camera => &CAMERA,
            Self::House => &HOUSE,
            Self::Globe => &GLOBE,
        };
        Err(sign)
    }
}

const MAIL: Sign = [
    "..........",
    ".########.",
    ".#+####+#.",
    ".##+##+##.",
    ".###++###.",
    ".########.",
    ".########.",
    ".########.",
    ".++++++++.",
    "..........",
];
const CART: Sign = [
    "..........",
    "##........",
    ".#........",
    ".########.",
    ".########.",
    ".#######..",
    ".+++++++..",
    "..........",
    "..##..##..",
    "..##..##..",
];
const MEGAPHONE: Sign = [
    "........#.",
    "......###.",
    "....#####.",
    ".########.",
    ".########.",
    ".########.",
    "....#####.",
    "..+...###.",
    "..++....#.",
    "..........",
];
const COIN: Sign = [
    "...####...",
    ".########.",
    ".###++###.",
    "####++####",
    "####++####",
    "####++####",
    "####++####",
    ".###++###.",
    ".########.",
    "...++++...",
];
const CHAT: Sign = [
    "..........",
    ".########.",
    "##########",
    "##o#oo#o##",
    "##########",
    "##########",
    ".++++++++.",
    "...##.....",
    "...#......",
    "..........",
];
const STAR: Sign = [
    "....##....",
    "....##....",
    "...####...",
    "##########",
    ".########.",
    "..######..",
    "..######..",
    ".###++###.",
    ".##....##.",
    ".+......+.",
];
const HEART: Sign = [
    "..........",
    ".###..###.",
    "#o########",
    "#o########",
    "##########",
    ".########.",
    "..######..",
    "...####...",
    "....++....",
    "..........",
];
const BOLT: Sign = [
    ".....###..",
    "....###...",
    "...###....",
    "..######..",
    ".######...",
    "....###...",
    "...###....",
    "..###.....",
    "..++......",
    "..........",
];
const GAME: Sign = [
    "..........",
    "..........",
    ".########.",
    "##########",
    "##+####o##",
    "#+++##o#o#",
    "##+####o##",
    "##########",
    "###....###",
    ".+......+.",
];
const MUSIC: Sign = [
    "...######.",
    "...######.",
    "...#....#.",
    "...#....#.",
    "...#....#.",
    "...#....#.",
    ".###..###.",
    ".###..###.",
    ".+++..+++.",
    "..........",
];
const CAMERA: Sign = [
    "..........",
    "...####...",
    ".########.",
    "###oooo###",
    "###o++o###",
    "###o++o###",
    "###oooo###",
    ".########.",
    ".++++++++.",
    "..........",
];
const HOUSE: Sign = [
    "....##....",
    "...####...",
    "..######..",
    ".########.",
    "##########",
    ".########.",
    ".##o##+##.",
    ".#####+##.",
    ".#####+##.",
    "..........",
];
const GLOBE: Sign = [
    "...####...",
    ".##+##+##.",
    ".#+####+#.",
    "##+####+##",
    "++++++++++",
    "##+####+##",
    ".#+####+#.",
    ".##+##+##.",
    "...####...",
    "..........",
];

/// How one beast looks. The same id always gives the same beast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Beast {
    ears: Cells,
    mouth: Cells,
    cut: Cells,
    cheeks: bool,
    looks_right: bool,
}

/// What a pixel of a picture is part of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    Body,
    Shade,
    Mask,
    ClosedEye,
    Light,
    Pupil,
}

impl Part {
    /// `body`: the colour of the whole picture.
    pub(crate) fn color(self, body: Hsla) -> Hsla {
        match self {
            Self::Body => body,
            Self::Shade => pixels::shade(body),
            Self::Mask | Self::Pupil => rgb(0x13_1313).into(),
            Self::ClosedEye => rgb(0x8E_8E88).into(),
            Self::Light => gpui_kit::white(),
        }
    }
}

fn pick<T: Copy, const N: usize>(from: [T; N], byte: u8) -> T {
    from[usize::from(byte) % N]
}

impl Beast {
    const MARK: Self = Self {
        ears: EARS[0],
        mouth: &[],
        cut: CUTS[0],
        cheeks: false,
        looks_right: false,
    };

    fn from_hash(hash: &[u8]) -> Self {
        Self {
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
                (true, true) => Part::Light,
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
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Drawing {
    Beast(Beast),
    Sign(&'static Sign),
}

/// The picture of one profile.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Picture {
    drawing: Drawing,
    color: Hsla,
}

impl Picture {
    /// The beast of a profile whose picture nobody has chosen.
    #[must_use]
    pub fn from_id(id: &str) -> Self {
        let hash = Sha256::digest(id.as_bytes());
        Self {
            drawing: Drawing::Beast(Beast::from_hash(&hash)),
            color: rgb(pick(COATS, hash[0])).into(),
        }
    }

    /// What the person has chosen. Beasts of one kind still differ in their faces by `id`.
    #[must_use]
    pub fn chosen(figure: Figure, color: Hsla, id: &str) -> Self {
        let drawing = match figure.drawing() {
            Ok(ears) => Drawing::Beast(Beast {
                ears,
                ..Beast::from_hash(&Sha256::digest(id.as_bytes()))
            }),
            Err(sign) => Drawing::Sign(sign),
        };
        Self { drawing, color }
    }

    #[cfg(test)]
    pub(crate) fn color(&self) -> Hsla {
        self.color
    }

    pub(crate) fn part(&self, column: u8, row: u8, awake: bool) -> Option<Part> {
        match self.drawing {
            Drawing::Beast(beast) => beast.part(column, row, awake),
            Drawing::Sign(sign) => match pixels::letter(sign, column, row) {
                b'#' => Some(Part::Body),
                b'+' => Some(Part::Shade),
                b'o' => Some(Part::Light),
                _ => None,
            },
        }
    }
}

/// A picture on its plate. It is for the eyes only: a screen reader hears the name of the
/// profile instead.
#[derive(Debug, IntoElement)]
pub struct Portrait {
    picture: Picture,
    size: Pixels,
    awake: bool,
    works: bool,
}

impl Portrait {
    /// `size` is that of the plate.
    #[must_use]
    pub fn new(picture: Picture, size: Pixels) -> Self {
        Self {
            picture,
            size,
            awake: false,
            works: false,
        }
    }

    /// The colour of the plate under a picture of the colour `body`.
    pub(crate) fn plate(body: Hsla, ground: Hsla) -> Hsla {
        blend(body, ground, 0.2)
    }

    /// How round the corners of a plate of this size are.
    #[must_use]
    pub fn radius(size: Pixels) -> Pixels {
        size * 0.3
    }

    /// The same for this one.
    #[must_use]
    pub fn corners(&self) -> Pixels {
        Self::radius(self.size)
    }

    /// Opens the eyes of a beast.
    #[must_use]
    pub fn awake(mut self, awake: bool) -> Self {
        self.awake = awake;
        self
    }

    /// The profile is open: eyes, and a green light in the corner.
    #[must_use]
    pub fn works(mut self, works: bool) -> Self {
        self.works = works;
        self
    }
}

/// The largest picture that leaves the plate an edge and keeps its pixels square.
pub(crate) fn drawn(plate: Pixels) -> Pixels {
    px((plate / px(1.) * 0.7 / f32::from(SIDE)).floor().max(1.) * f32::from(SIDE))
}

impl RenderOnce for Portrait {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let Self {
            picture,
            size,
            awake,
            works,
        } = self;
        let body = picture.color;
        let light = (size * 0.26).max(px(10.));
        div()
            .relative()
            .flex()
            .flex_none()
            .size(size)
            .items_center()
            .justify_center()
            .rounded(Self::radius(size))
            .bg(Self::plate(body, t.bg.island))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        let runs = pixels::runs(SIDE, |column, row| {
                            let part = picture.part(column, row, awake || works)?;
                            Some(part.color(body))
                        });
                        pixels::paint(bounds, SIDE, runs, window);
                    },
                )
                .flex_none()
                .size(drawn(size)),
            )
            .when(works, |this| {
                this.child(
                    div()
                        .absolute()
                        .right(px(-3.))
                        .bottom(px(-3.))
                        .size(light)
                        .rounded(light / 2.)
                        .border(px(3.))
                        .border_color(t.bg.island)
                        .bg(t.label.green),
                )
            })
    }
}

/// The mark of HiddenPool: the yellow beast in its mask.
#[derive(Debug, IntoElement)]
pub struct Mark {
    size: Pixels,
    awake: bool,
    looks_right: bool,
}

impl Mark {
    const BODY: u32 = 0xFF_D21F;
    const SHADE: u32 = 0xF0_C000;
    const DARK: u32 = 0x13_1313;

    /// Sizes that are multiples of ten keep the pixels square.
    #[must_use]
    pub fn new(size: Pixels) -> Self {
        Self {
            size,
            awake: true,
            looks_right: false,
        }
    }

    #[must_use]
    pub fn awake(mut self, awake: bool) -> Self {
        self.awake = awake;
        self
    }

    #[must_use]
    pub fn looks_right(mut self, looks_right: bool) -> Self {
        self.looks_right = looks_right;
        self
    }

    /// The colour of a part as `0xRRGGBB`. The mask has none of its own: it follows the theme.
    fn hex(part: Part) -> Option<u32> {
        match part {
            Part::Body => Some(Self::BODY),
            Part::Shade => Some(Self::SHADE),
            Part::Mask => None,
            Part::ClosedEye => Some(0x8E_8E88),
            Part::Light => Some(0xFF_FFFF),
            Part::Pupil => Some(Self::DARK),
        }
    }

    /// The mark as RGBA rows of `size`×`size` pixels, for the tray and the file of the program.
    #[must_use]
    pub fn rgba(size: u32) -> Vec<u8> {
        Self::raster(size, true, false)
    }

    pub(crate) fn raster(size: u32, awake: bool, looks_right: bool) -> Vec<u8> {
        let beast = Beast {
            looks_right,
            ..Beast::MARK
        };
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
                    .and_then(|(column, row)| beast.part(column, row, awake));
                part.map_or([0; 4], |part| {
                    let hex = Self::hex(part).unwrap_or(Self::DARK);
                    (hex << 8 | 0xFF).to_be_bytes()
                })
            })
            .collect()
    }
}

impl RenderOnce for Mark {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let mask = tokens(cx).text.primary;
        let beast = Beast {
            looks_right: self.looks_right,
            ..Beast::MARK
        };
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let runs = pixels::runs(SIDE, |column, row| {
                    let part = beast.part(column, row, self.awake)?;
                    Some(Self::hex(part).map_or(mask, |hex| rgb(hex).into()))
                });
                pixels::paint(bounds, SIDE, runs, window);
            },
        )
        .flex_none()
        .size(self.size)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn face(picture: Picture, awake: bool) -> Vec<Option<Part>> {
        (0..SIDE)
            .flat_map(|row| (0..SIDE).map(move |column| picture.part(column, row, awake)))
            .collect()
    }

    #[test]
    fn a_profile_keeps_its_beast_and_most_profiles_differ() {
        assert_eq!(Picture::from_id("shop"), Picture::from_id("shop"));
        let looks: HashSet<String> = (0..200)
            .map(|ix| format!("{:?}", Picture::from_id(&format!("profile-{ix}"))))
            .collect();
        assert!(looks.len() > 150, "only {} looks", looks.len());
    }

    #[test]
    fn a_beast_opens_its_eyes_and_changes_nothing_else() {
        let beast = Picture::from_id("shop");
        let (asleep, awake) = (face(beast, false), face(beast, true));
        assert!(!asleep.contains(&Some(Part::Light)));
        assert!(awake.contains(&Some(Part::Light)) && awake.contains(&Some(Part::Pupil)));
        for (cell, (before, after)) in asleep.iter().zip(&awake).enumerate() {
            let in_mask = MASK.contains(&u8::try_from(cell / usize::from(SIDE)).unwrap());
            assert!(before == after || in_mask, "cell {cell} changed");
        }
    }

    #[test]
    fn a_chosen_beast_has_the_chosen_ears_and_a_face_of_its_own() {
        let red = gpui_kit::red();
        let hares: HashSet<String> = (0..20)
            .map(|ix| Picture::chosen(Figure::Hare, red, &ix.to_string()))
            .map(|hare| {
                assert_eq!(hare.part(2, 0, false), Some(Part::Body));
                format!("{hare:?}")
            })
            .collect();
        assert!(hares.len() > 5);
        let mail = |id| Picture::chosen(Figure::Mail, red, id);
        assert_eq!(mail("one"), mail("two"));
    }

    #[test]
    fn the_mark_has_the_asked_size_and_a_clear_edge() {
        for size in [16, 20, 32, 48] {
            let picture = Mark::rgba(size);
            assert_eq!(picture.len(), (size * size * 4) as usize);
            let opaque = picture.chunks(4).filter(|pixel| pixel[3] == 255).count();
            assert!(opaque > 0 && opaque < (size * size) as usize);
        }
        let yellow = [0xFF, 0xD2, 0x1F, 0xFF];
        assert!(Mark::rgba(20).chunks(4).any(|pixel| pixel == yellow));
    }
}
