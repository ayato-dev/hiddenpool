//! Pictures made of square pixels, painted without blurred edges.

use gpui_kit::{Bounds, Hsla, Pixels, Window, black, fill, point, px, size};

use crate::theme::blend;

/// A horizontal run of equal pixels: column, row, length and colour.
pub(crate) type Run = (u8, u8, u8, Hsla);

/// A picture written in letters, so that the code shows what it draws: `#` is the body, `+`
/// its shade, `o` is light and `.` is empty.
pub(crate) type Letters<const SIDE: usize> = [&'static str; SIDE];

pub(crate) fn letter(picture: &[&str], column: u8, row: u8) -> u8 {
    picture[usize::from(row)].as_bytes()[usize::from(column)]
}

/// The side of a body the light does not reach.
pub(crate) fn shade(body: Hsla) -> Hsla {
    blend(black(), body, 0.18)
}

/// Paints runs of a picture with `side`×`side` pixels so that it fills `bounds`.
pub(crate) fn paint(
    bounds: Bounds<Pixels>,
    side: u8,
    runs: impl IntoIterator<Item = Run>,
    window: &mut Window,
) {
    let pixel = bounds.size.width / f32::from(side);
    for (column, row, length, color) in runs {
        let origin = bounds.origin + point(pixel * f32::from(column), pixel * f32::from(row));
        // A hair of overlap downwards keeps the page from shining through between rows.
        let extent = size(pixel * f32::from(length), pixel + px(0.25));
        window.paint_quad(fill(Bounds::new(origin, extent), color));
    }
}

/// The runs of cells for which `color` gives the same colour next to each other.
pub(crate) fn runs(side: u8, color: impl Fn(u8, u8) -> Option<Hsla>) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for row in 0..side {
        for column in 0..side {
            let Some(color) = color(column, row) else {
                continue;
            };
            match runs.last_mut() {
                Some((start, last_row, length, last_color))
                    if *last_row == row && *start + *length == column && *last_color == color =>
                {
                    *length += 1;
                }
                _ => runs.push((column, row, 1, color)),
            }
        }
    }
    runs
}

#[cfg(test)]
mod tests {
    use gpui_kit::white;

    use super::*;

    #[test]
    fn equal_neighbours_become_one_run_and_rows_never_join() {
        // A full row of black, then black, a hole and white.
        let runs = runs(3, |column, row| match (column, row) {
            (_, 0) | (0, 1) => Some(black()),
            (2, 1) => Some(white()),
            _ => None,
        });
        let expected = vec![(0, 0, 3, black()), (0, 1, 1, black()), (2, 1, 1, white())];
        assert_eq!(runs, expected);
    }
}
