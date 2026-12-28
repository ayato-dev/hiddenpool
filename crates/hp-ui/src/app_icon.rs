//! The icon of an open browser outside our windows: in the taskbar and in the Dock. The picture of
//! the profile fills it, the logo of the browser stands in a corner, and a number may stand in the
//! other one.

use std::fmt::Write as _;
use std::sync::{Arc, LazyLock};

use gpui_kit::{Hsla, Rgba, white};
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Options, Tree, fontdb};

use crate::picture::Part;
use crate::pixels::{self, Letters, letter};
use crate::theme::blend;
use crate::{Logo, Picture, fonts, icns};

/// Where everything is. A unit is half a pixel of the picture.
struct Grid {
    side: f32,
    /// Left, top, side and radius.
    plate: [f32; 4],
    picture: [f32; 2],
    logo: [f32; 2],
    number: [f32; 2],
    digits: Digits,
}

/// What a number is written in.
#[derive(Clone, Copy)]
enum Digits {
    /// In squares: they stay what they are where Windows makes the icon 16 pixels small, and the digits
    /// of a typeface turn into others. There is room for two.
    Squares,
    Typeface,
}

/// Windows shows the icon small, so nothing is left around it.
const TASKBAR: Grid = Grid {
    side: 24.,
    plate: [0., 0., 24., 6.],
    picture: [2., 1.],
    logo: [13., 13.],
    number: [0., 13.5],
    digits: Digits::Squares,
};
/// The plate has the size and the place that every program of a Mac has: 824 of 1024.
const DOCK: Grid = Grid {
    side: 32.,
    plate: [3.125, 3.125, 25.75, 6.6],
    picture: [6., 5.],
    logo: [17.5, 17.5],
    number: [4.5, 19.],
    digits: Digits::Typeface,
};
const LOGO: f32 = 10.;
/// Between the picture and what stands on it.
const RING: f32 = 1.;
/// How light the plate is behind every picture. A lighter one would be lost on a light bar, and the
/// picture on a darker one.
const GROUND: f32 = 0.85;
/// Behind a gray picture, which has nothing but its shade to tell it from a bar.
const GRAY_GROUND: f32 = 0.8;

/// A pixel of the smallest icon.
const SQUARE: f32 = 24. / 16.;
const NUMBERS: [Letters<5>; 10] = [
    ["###", "#.#", "#.#", "#.#", "###"],
    [".#.", "##.", ".#.", ".#.", "###"],
    ["###", "..#", "###", "#..", "###"],
    ["###", "..#", "###", "..#", "###"],
    ["#.#", "#.#", "###", "..#", "..#"],
    ["###", "#..", "###", "..#", "###"],
    ["###", "#..", "###", "#.#", "###"],
    ["###", "..#", "..#", "..#", "..#"],
    ["###", "#.#", "###", "#.#", "###"],
    ["###", "#.#", "###", "..#", "###"],
];
/// The Dock never shows a larger one, and the file is a quarter of a whole one.
const LARGEST_IN_DOCK: u32 = 256;

#[derive(Debug, Clone)]
pub struct AppIcon {
    pub picture: Picture,
    pub logo: Option<Logo>,
    /// Up to three digits. In the taskbar there is room for two, and a longer number is left out.
    pub number: Option<String>,
}

impl AppIcon {
    /// For the taskbar: `side` rows of as many pixels, red first. `None`: it cannot be drawn.
    #[must_use]
    pub fn rgba(&self, side: u32) -> Option<Vec<u8>> {
        render(&self.tree(&TASKBAR)?, side)
    }

    /// For the Dock: the file of a Mac. `None`: it cannot be drawn.
    #[must_use]
    pub fn icns(&self) -> Option<Vec<u8>> {
        let tree = self.tree(&DOCK)?;
        icns::file(LARGEST_IN_DOCK, |side| render(&tree, side))
    }

    fn tree(&self, grid: &Grid) -> Option<Tree> {
        static FONTS: LazyLock<Arc<fontdb::Database>> = LazyLock::new(|| {
            let mut fonts = fontdb::Database::new();
            fonts.load_font_data(fonts::BOLD.to_vec());
            Arc::new(fonts)
        });
        let options = Options {
            fontdb: Arc::clone(&FONTS),
            ..Options::default()
        };
        Tree::from_str(&self.drawing(grid), &options).ok()
    }

    fn drawing(&self, grid: &Grid) -> String {
        let body = self.picture.color();
        let ground = ground(body);
        let mut drawing = Drawing::on(grid, ground);
        let [left, top] = grid.picture;
        for (column, row, length, color) in self.picture.runs(true) {
            let [column, row, length] = [column, row, length].map(|cells| f32::from(cells) * 2.);
            drawing.rect([left + column, top + row, length, 2.], 0., color);
        }
        if let Some(number) = &self.number {
            // Black would look bitten off on a dark bar.
            let dark = blend(body, Part::Mask.color(body), 0.5);
            match grid.digits {
                Digits::Squares if number.len() > 2 => {}
                Digits::Squares => drawing.number_in_squares(number, grid.number, dark, ground),
                Digits::Typeface => drawing.number(number, grid.number, dark, ground),
            }
        }
        if let Some(logo) = self.logo {
            drawing.logo(logo, grid.logo, ground);
        }
        drawing.end()
    }
}

/// The colour behind a picture of the color `body`.
fn ground(body: Hsla) -> Hsla {
    let Rgba { r, g, b, .. } = body.into();
    let light = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let wanted = if body.s > 0. { GROUND } else { GRAY_GROUND };
    blend(body, white(), ((1. - wanted) / (1. - light)).min(1.))
}

/// The text of an SVG. Writing into a String cannot fail.
struct Drawing(String);

impl Drawing {
    /// Nothing gets beyond the edge of the plate.
    fn on(grid: &Grid, ground: Hsla) -> Self {
        let (side, [x, y, width, radius]) = (grid.side, grid.plate);
        let mut drawing = Self(format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {side} {side}"><clipPath id="plate"><rect x="{x}" y="{y}" width="{width}" height="{width}" rx="{radius}"/></clipPath><g clip-path="url(#plate)">"#
        ));
        drawing.rect([x, y, width, width], 0., ground);
        drawing
    }

    /// `place`: left, top, width and height. The edges of one without round corners are whole
    /// pixels, or two of them would leave a line between each other.
    fn rect(&mut self, place: [f32; 4], radius: f32, color: Hsla) {
        let [x, y, width, height] = place;
        let edges = if radius > 0. { "auto" } else { "crispEdges" };
        let _ = write!(
            self.0,
            r#"<rect x="{x}" y="{y}" width="{width}" height="{height}" rx="{radius}" shape-rendering="{edges}" fill="{}"/>"#,
            hex(color)
        );
    }

    /// What a number stands on, apart from the picture.
    fn dark_plate(&mut self, place: [f32; 4], radius: f32, dark: Hsla, ground: Hsla) {
        let [x, y, width, height] = place;
        self.rect([x + RING, y - RING, width, height], radius, ground);
        self.rect(place, radius, dark);
    }

    fn number_in_squares(&mut self, number: &str, [x, y]: [f32; 2], dark: Hsla, ground: Hsla) {
        // Every digit is three squares wide, with one before it and one after the last.
        const STEP: u8 = 4;
        let digits = number.bytes().map(|digit| usize::from(digit - b'0'));
        let digits: Vec<_> = (0..).step_by(usize::from(STEP)).zip(digits).collect();
        let columns = digits.last().map_or(0, |(start, _)| start + STEP + 1);
        let [width, height] = [columns, 7].map(|squares| f32::from(squares) * SQUARE);
        self.dark_plate([x, y, width, height], 0., dark, ground);
        for (start, digit) in digits {
            let color = |column, row| {
                let is_lit = column < STEP - 1 && letter(&NUMBERS[digit], column, row) == b'#';
                is_lit.then(white)
            };
            for (column, row, length, color) in pixels::runs(5, color) {
                let [left, top, length] =
                    [start + column + 1, row + 1, length].map(|at| f32::from(at) * SQUARE);
                self.rect([x + left, y + top, length, SQUARE], 0., color);
            }
        }
    }

    fn number(&mut self, number: &str, [x, y]: [f32; 2], dark: Hsla, ground: Hsla) {
        const HEIGHT: f32 = 8.;
        const RADIUS: f32 = 2.5;
        /// Leaves a unit above the digits and one below.
        const SIZE: f32 = 8.6;
        /// How high a digit is, as a part of the size.
        const DIGIT: f32 = 0.71;
        let (width, size) = match number.len() {
            1 => (8., SIZE),
            2 => (12., SIZE),
            // Three have to do with the room of two.
            _ => (12., SIZE * 0.75),
        };
        self.dark_plate([x, y, width, HEIGHT], RADIUS, dark, ground);
        let (middle, line) = (x + width / 2., y + HEIGHT.midpoint(size * DIGIT));
        let _ = write!(
            self.0,
            r##"<text x="{middle}" y="{line}" font-family="Onest" font-weight="700" font-size="{size}" text-anchor="middle" fill="#fff">{number}</text>"##
        );
    }

    fn logo(&mut self, logo: Logo, [x, y]: [f32; 2], ground: Hsla) {
        let place = format!(r#"x="{x}" y="{y}" width="{LOGO}" height="{LOGO}""#);
        let Some(logo) = logo.drawing(&place) else {
            return;
        };
        let (half, color) = (LOGO / 2., hex(ground));
        let _ = write!(
            self.0,
            r#"<circle cx="{}" cy="{}" r="{}" fill="{color}"/>{logo}"#,
            x + half,
            y + half,
            half + RING
        );
    }

    fn end(self) -> String {
        self.0 + "</g></svg>"
    }
}

fn hex(color: Hsla) -> String {
    format!("#{:06x}", u32::from(Rgba::from(color)) >> 8)
}

fn render(tree: &Tree, side: u32) -> Option<Vec<u8>> {
    let mut pixels = Pixmap::new(side, side)?;
    #[allow(
        clippy::cast_precision_loss,
        reason = "an icon has a few hundred pixels"
    )]
    let scale = side as f32 / tree.size().width();
    let transform = Transform::from_scale(scale, scale);
    resvg::render(tree, transform, &mut pixels.as_mut());
    Some(pixels.take_demultiplied())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows takes every sixth pixel for its smallest icon.
    #[test]
    fn a_number_stays_itself_in_the_smallest_icon() {
        const SMALL: usize = 16;
        const STEP: usize = 6;
        let icon = |number: Option<&str>| {
            let icon = AppIcon {
                picture: Picture::from_id("shop"),
                logo: Some(Logo::Firefox),
                number: number.map(str::to_owned),
            };
            let side = u32::try_from(SMALL * STEP).unwrap();
            let pixels = icon.rgba(side).unwrap();
            let at = |column: usize, row: usize| {
                let [x, y] = [column, row].map(|small| small * STEP + STEP / 2);
                let start = (y * SMALL * STEP + x) * 4;
                pixels[start..start + 4] == [255; 4]
            };
            // The five rows above the last one.
            let rows = (SMALL - 6..SMALL - 1).map(|row| {
                let lit = (1..8).map(|column| if at(column, row) { '#' } else { '.' });
                lit.collect::<String>()
            });
            rows.collect::<Vec<_>>()
        };
        for (first, second) in (0..10).zip([3, 8, 6, 0, 5, 9, 1, 7, 2, 4]) {
            let drawn = icon(Some(&format!("{first}{second}")));
            let [left, right] = [first, second].map(|digit| NUMBERS[digit]);
            let wanted: Vec<_> = (0..5)
                .map(|row| format!("{}.{}", left[row], right[row]))
                .collect();
            assert_eq!(drawn, wanted);
        }
        // Three digits would be a riddle there.
        assert_eq!(icon(Some("104")), icon(None));
    }
}
