//! The icon of an open browser outside our windows: in the taskbar and in the Dock. The picture of
//! the profile fills it, the logo of the browser stands in a corner, and a number may stand in the
//! other one.

use std::fmt::Write as _;
use std::sync::{Arc, LazyLock};

use gpui_kit::{Hsla, Rgba, white};
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Options, Tree, fontdb};

use crate::picture::Part;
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
}

/// Windows shows the icon small, so nothing is left around it.
const TASKBAR: Grid = Grid {
    side: 24.,
    plate: [0., 0., 24., 6.],
    picture: [1., 1.],
    logo: [13., 13.],
    number: [0., 16.],
};
/// The plate has the size and the place that every program of a Mac has: 824 of 1024.
const DOCK: Grid = Grid {
    side: 32.,
    plate: [3.125, 3.125, 25.75, 6.6],
    picture: [6., 5.],
    logo: [17.5, 17.5],
    number: [4.5, 19.],
};
const LOGO: f32 = 10.;
const NUMBER_HEIGHT: f32 = 8.;
const NUMBER_RADIUS: f32 = 2.5;
/// Between the picture and what stands on it.
const RING: f32 = 1.;
/// The Dock never shows a larger one, and the file is a quarter of a whole one.
const LARGEST_IN_DOCK: u32 = 256;

#[derive(Debug, Clone)]
pub struct AppIcon {
    pub picture: Picture,
    pub logo: Option<Logo>,
    /// Up to three digits.
    pub number: Option<String>,
}

impl AppIcon {
    /// For the taskbar: `side` rows of as many pixels, red first. `None`: it cannot be drawn.
    #[must_use]
    pub fn rgba(&self, side: u32) -> Option<Vec<u8>> {
        pixels(&self.tree(&TASKBAR)?, side)
    }

    /// For the Dock: the file of a Mac. `None`: it cannot be drawn.
    #[must_use]
    pub fn icns(&self) -> Option<Vec<u8>> {
        let tree = self.tree(&DOCK)?;
        icns::file(LARGEST_IN_DOCK, |side| pixels(&tree, side))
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
        let ground = blend(self.picture.color(), white(), 0.3);
        let mut drawing = Drawing::new(grid.side);
        let [x, y, side, radius] = grid.plate;
        drawing.rect([x, y, side, side], radius, ground);
        let [left, top] = grid.picture;
        for (column, row, length, color) in self.picture.runs(true) {
            let [column, row, length] = [column, row, length].map(|cells| f32::from(cells) * 2.);
            drawing.rect([left + column, top + row, length, 2.], 0., color);
        }
        if let Some(number) = &self.number {
            drawing.number(number, grid.number, ground);
        }
        if let Some(logo) = self.logo {
            drawing.logo(logo, grid.logo, ground);
        }
        drawing.end()
    }
}

/// The text of an SVG. Writing into a String cannot fail.
struct Drawing(String);

impl Drawing {
    fn new(side: f32) -> Self {
        Self(format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {side} {side}">"#
        ))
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

    fn number(&mut self, number: &str, [x, y]: [f32; 2], ground: Hsla) {
        let (width, size) = match number.len() {
            1 => (8., 8.6),
            2 => (12., 8.6),
            _ => (12., 6.4),
        };
        let place = [x + RING, y - RING, width, NUMBER_HEIGHT];
        self.rect(place, NUMBER_RADIUS, ground);
        self.rect(
            [x, y, width, NUMBER_HEIGHT],
            NUMBER_RADIUS,
            Part::Mask.color(ground),
        );
        // Digits have no tails: their middle is that of the letters above the line.
        let (middle, line) = (x + width / 2., y + NUMBER_HEIGHT / 2. + size * 0.355);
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
        self.0 + "</svg>"
    }
}

fn hex(color: Hsla) -> String {
    format!("#{:06x}", u32::from(Rgba::from(color)) >> 8)
}

fn pixels(tree: &Tree, side: u32) -> Option<Vec<u8>> {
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
