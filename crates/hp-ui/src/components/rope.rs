//! The line between rows: a lane rope seen from afar.

use gpui_kit::{
    App, Bounds, IntoElement, RenderOnce, Styled as _, Window, canvas, fill, point, px, size,
};

use crate::tokens;

const FLOAT: f32 = 3.;
const GAP: f32 = 12.;

#[derive(Debug, IntoElement)]
pub struct Rope;

impl RenderOnce for Rope {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = tokens(cx).line.rope;
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let mut x = bounds.left();
                while x + px(FLOAT) <= bounds.right() {
                    let float = Bounds::new(point(x, bounds.top()), size(px(FLOAT), px(FLOAT)));
                    window.paint_quad(fill(float, color).corner_radii(px(FLOAT / 2.)));
                    x += px(GAP);
                }
            },
        )
        .w_full()
        .h(px(FLOAT))
    }
}
