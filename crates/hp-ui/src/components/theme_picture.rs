//! A small picture of the window in a theme, to choose the theme by.

use gpui_kit::{
    App, Div, IntoElement, ParentElement as _, RenderOnce, Styled as _, Window, div, px,
};

use crate::{ThemeMode, Tone};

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
            .w_full()
            .h(px(104.))
            .gap(px(4.))
            .children(self.modes.into_iter().map(window_in))
    }
}

/// The menu and the list, as islands on their ground.
fn window_in(mode: ThemeMode) -> Div {
    let t = mode.tokens();
    let bar = |height: f32| div().h(px(height)).rounded(px(height / 2.));
    let row = |tone: Tone, words: f32| {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .flex_none()
                    .size(px(14.))
                    .rounded(px(5.))
                    .bg(tone.color()),
            )
            .child(bar(5.).w(px(words)).bg(t.text.tertiary.opacity(0.5)))
    };
    let island = || div().rounded(px(8.)).bg(t.bg.island).p(px(8.));
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .gap(px(5.))
        .p(px(6.))
        .rounded(px(10.))
        .bg(t.bg.ground)
        .child(
            island()
                .flex()
                .flex_col()
                .flex_none()
                .w(px(34.))
                .gap(px(6.))
                .children([Tone::Lilac, Tone::Mint, Tone::Sky].map(|tone| row(tone, 0.))),
        )
        .child(
            island()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .gap(px(7.))
                .child(bar(12.).w(px(44.)).bg(t.accent.fill))
                .children([Tone::Peach, Tone::Rose, Tone::Teal].map(|tone| row(tone, 60.))),
        )
}
