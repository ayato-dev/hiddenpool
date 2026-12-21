//! A small picture of the window in a theme, to choose the theme by.

use gpui_kit::{
    App, Div, IntoElement, ParentElement as _, RenderOnce, Styled as _, Window, canvas, div, px,
};

use crate::{Beast, ThemeMode, metrics};

#[derive(Debug, IntoElement)]
pub struct ThemePicture {
    modes: Vec<ThemeMode>,
}

impl ThemePicture {
    /// Several themes share the picture side by side.
    #[must_use]
    pub fn new(modes: impl IntoIterator<Item = ThemeMode>) -> Self {
        Self {
            modes: modes.into_iter().collect(),
        }
    }
}

impl RenderOnce for ThemePicture {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .flex()
            .size_full()
            .children(self.modes.into_iter().map(window_in))
    }
}

fn window_in(mode: ThemeMode) -> Div {
    let t = mode.tokens();
    let bar = |width: f32, height: f32| div().w(px(width)).h(px(height));
    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .bg(t.bg.page)
        .child(
            div()
                .h(px(20.))
                .bg(t.bg.bar)
                .border_b_1()
                .border_color(t.line.cell)
                .child(
                    bar(44., 20.)
                        .bg(t.bg.page)
                        .child(div().h(px(3.)).bg(t.accent.fill)),
                ),
        )
        .child(
            div()
                .flex()
                .gap(px(12.))
                .p(px(16.))
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, _| {
                            Beast::MARK.paint(bounds, t.beast_mask, window);
                        },
                    )
                    .flex_none()
                    .size(metrics::BEAST),
                )
                .child(
                    div()
                        .pt(px(4.))
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(bar(84., 8.).bg(t.text.primary))
                        .child(bar(110., 6.).bg(t.line.cell))
                        .child(bar(46., 14.).bg(t.accent.fill)),
                ),
        )
}
