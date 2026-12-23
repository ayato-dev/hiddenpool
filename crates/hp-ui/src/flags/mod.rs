//! Flags of countries in pixels, in the manner of the pictures of profiles (07 §16.5).

mod table;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Bounds, Hsla, IntoElement, ParentElement as _, Pixels, RenderOnce, SharedString,
    Styled as _, Window, canvas, div, fill, point, px, rgb, size,
};

use crate::{TextRole, TextStyled as _, tokens};
use table::FLAGS;

const COLUMNS: u8 = 12;
const ROWS: u8 = 8;

fn color(letter: char) -> Option<Hsla> {
    let color = match letter {
        'R' => 0x00ce_2b37,
        'W' => 0x00ff_ffff,
        'B' => 0x0000_48a8,
        'b' => 0x0010_2060,
        'L' => 0x006e_b4e8,
        'G' => 0x0000_8048,
        'Y' => 0x00fc_cc18,
        'K' => 0x0014_1414,
        'O' => 0x00ff_8c28,
        'N' => 0x0086_1c38,
        _ => return None,
    };
    Some(rgb(color).into())
}

/// The flag of a country, or its two letters when there is no picture of it.
#[derive(Debug, IntoElement)]
pub struct Flag {
    country: SharedString,
    height: Pixels,
}

impl Flag {
    /// `country` is a code such as `DE`. The pixels are square at heights that are multiples
    /// of eight.
    pub fn new(country: impl Into<SharedString>, height: Pixels) -> Self {
        Self {
            country: country.into(),
            height,
        }
    }
}

impl RenderOnce for Flag {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let width = self.height * (f32::from(COLUMNS) / f32::from(ROWS));
        let place = FLAGS.binary_search_by(|(code, ..)| (*code).cmp(&*self.country));
        let frame = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(width)
            .h(self.height)
            .border_1()
            .border_color(t.bg.pressed);
        match place {
            Ok(place) => {
                let (_, stripes, picture) = FLAGS[place];
                frame.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, _| paint(bounds, stripes, picture, window),
                    )
                    .size_full(),
                )
            }
            Err(_) => frame.bg(t.bg.hover).when(self.height >= px(24.), |frame| {
                frame
                    .text_role(TextRole::Caption)
                    .text_color(t.text.secondary)
                    .child(self.country)
            }),
        }
    }
}

fn paint(bounds: Bounds<Pixels>, stripes: &str, picture: &str, window: &mut Window) {
    let (way, letters) = stripes.split_once(':').unwrap_or(("h", stripes));
    let part = 1. / f32::from(u8::try_from(letters.len()).unwrap_or(1).max(1));
    let all = bounds.size;
    let mut from = 0.;
    for color in letters.chars().filter_map(color) {
        // Every stripe goes on to the end, so no gap is left between two of them.
        let stripe = if way == "h" {
            Bounds::new(
                bounds.origin + point(px(0.), all.height * from),
                size(all.width, all.height * (1. - from)),
            )
        } else {
            Bounds::new(
                bounds.origin + point(all.width * from, px(0.)),
                size(all.width * (1. - from), all.height),
            )
        };
        window.paint_quad(fill(stripe, color));
        from += part;
    }
    let pixel = size(all.width / f32::from(COLUMNS), all.height / f32::from(ROWS));
    for (row, line) in (0_u8..).zip(picture.split('/')) {
        let mut column = 0_u8;
        for run in line.as_bytes().chunk_by(|a, b| a == b) {
            let length = u8::try_from(run.len()).unwrap_or(COLUMNS);
            if let Some(color) = color(char::from(run[0])) {
                let origin = point(
                    pixel.width * f32::from(column),
                    pixel.height * f32::from(row),
                );
                let extent = size(pixel.width * f32::from(length), pixel.height);
                window.paint_quad(fill(Bounds::new(bounds.origin + origin, extent), color));
            }
            column += length;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_flag_is_whole() {
        assert!(
            FLAGS.is_sorted_by(|a, b| a.0 < b.0),
            "the codes are out of order"
        );
        for (code, stripes, picture) in FLAGS {
            let (way, letters) = stripes.split_once(':').unwrap();
            assert!(matches!(way, "h" | "v"), "{code}");
            assert!(
                !letters.is_empty() && letters.chars().all(|c| color(c).is_some()),
                "{code}"
            );
            if picture.is_empty() {
                continue;
            }
            let rows: Vec<&str> = picture.split('/').collect();
            assert_eq!(rows.len(), usize::from(ROWS), "{code}");
            for row in rows {
                assert_eq!(row.len(), usize::from(COLUMNS), "{code}");
                assert!(
                    row.chars().all(|c| c == '.' || color(c).is_some()),
                    "{code}: {row}"
                );
            }
        }
    }
}
