//! What lies behind the icons when somebody opens the disk image for a Mac: the pool, and an arrow
//! from the program to the folder it goes into. It is drawn with the parts of the interface and
//! saved by `examples/shots.rs` into `installer/macos`; `installer/macos/image.py` puts it there.

use gpui_kit::{
    Context, IntoElement, ParentElement as _, Pixels, Render, Styled as _, Window, div, px,
};
use hp_ui::components::pool::Pool;
use hp_ui::tokens;

/// The size of the window of the image, and where the icons stand in it, as in `image.py`.
pub const SIZE: (f32, f32) = (660., 440.);
const ICONS_AT: f32 = 288.;

/// The arrow, pixel by pixel.
const ARROW: [&str; 7] = [
    ".....#...",
    ".....##..",
    "########.",
    "#########",
    "########.",
    ".....##..",
    ".....#...",
];

pub struct DiskPicture {
    /// 2 for a sharp screen.
    pub scale: f32,
}

impl DiskPicture {
    fn scaled(&self, length: f32) -> Pixels {
        px(length * self.scale)
    }

    fn arrow(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let pixel = self.scaled(7.);
        let ink = tokens(cx).text.primary;
        let rows = ARROW.map(|row| {
            let cells = row.chars().map(|cell| {
                let cell_is_on = cell == '#';
                div()
                    .size(pixel)
                    .bg(ink.opacity(if cell_is_on { 1. } else { 0. }))
            });
            div().flex().children(cells.collect::<Vec<_>>())
        });
        let height = self.scaled(7. * 7.);
        div()
            .absolute()
            .top(self.scaled(ICONS_AT) - height / 2.)
            .left_0()
            .right_0()
            .flex()
            .flex_col()
            .items_center()
            .children(rows)
    }
}

impl Render for DiskPicture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .size_full()
            .bg(tokens(cx).bg.island)
            .child(
                div()
                    .absolute()
                    .top(self.scaled(16.))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(Pool::new(1.).still().size(self.scaled(32.))),
            )
            .child(self.arrow(cx))
    }
}
