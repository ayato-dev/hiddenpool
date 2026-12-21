//! The question at the first closing of the window (07 §8.2): two big cells with a beast that
//! looks and a beast that sleeps. The answer is remembered; `Esc` keeps the window open.

use gpui_kit::component::WindowExt as _;
use gpui_kit::{App, IntoElement, ParentElement as _, Styled as _, Window, div, px};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::dialog;
use hp_ui::{Beast, BeastPicture, metrics, tokens};

use super::{Ui, i18n};

pub fn ask(window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    window.open_dialog(cx, |dialog, _, cx| {
        dialog::titled(dialog, i18n::text("closing.title", cx), metrics::DIALOG, cx).child(
            div()
                .flex()
                .border_t_1()
                .border_color(tokens(cx).line.cell)
                .child(answer(true, cx))
                .child(div().w(px(1.)).bg(tokens(cx).line.cell))
                .child(answer(false, cx)),
        )
    });
}

fn answer(keep_working: bool, cx: &App) -> impl IntoElement {
    let (id, look, key) = if keep_working {
        ("closing-keep", ActionLook::Main, "closing.keep")
    } else {
        ("closing-quit", ActionLook::Quiet, "closing.quit")
    };
    div()
        .flex_1()
        .child(
            div()
                .flex()
                .justify_center()
                .py(px(28.))
                .child(BeastPicture::new(
                    Beast::MARK,
                    metrics::BEAST_LARGE,
                    keep_working,
                )),
        )
        .child(div().h(metrics::PAGE_BAR).child(Action::new(
            id,
            i18n::text(key, cx),
            look,
            move |window, cx| {
                let settings = Ui::global(cx).settings.clone();
                settings.update(cx, |settings, cx| {
                    settings.set_keep_working(Some(keep_working), cx);
                });
                window.close_dialog(cx);
                if keep_working {
                    window.remove_window();
                } else {
                    super::quit(cx);
                }
            },
        )))
}
