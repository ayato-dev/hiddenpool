//! The question at the first closing of the window (07 §8.2): the program goes on next to the
//! clock, or it ends. The answer is remembered; `Esc` keeps the window open.

use gpui_kit::component::WindowExt as _;
use gpui_kit::{App, ParentElement as _, Styled as _, Window, div, px};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::dialog::{self, Contents};
use hp_ui::{Mark, metrics};

use super::card::words;
use super::{Ui, confirm, i18n};

pub fn ask(window: &mut Window, cx: &mut App) {
    let Some(place) = confirm::once("closing", cx) else {
        return;
    };
    window.open_dialog(cx, move |dialog, _, cx| {
        let _held = &place;
        let title = i18n::text("closing.title", cx);
        let about = words(i18n::text("closing.about", cx), cx);
        let about = div()
            .flex()
            .items_center()
            .gap(metrics::WINDOW_SPACE)
            .child(Mark::new(px(80.)))
            .child(about.flex_1().min_w_0());
        dialog::titled(dialog, title, metrics::WINDOW, cx).child(
            Contents::new()
                .child(about)
                .buttons([false, true].map(|keep_working| answer(keep_working, cx))),
        )
    });
}

fn answer(keep_working: bool, cx: &App) -> Action {
    let (id, look, key) = if keep_working {
        ("closing-keep", ActionLook::Main, "closing.keep")
    } else {
        ("closing-quit", ActionLook::Quiet, "closing.quit")
    };
    Action::new(id, i18n::text(key, cx), look, move |window, cx| {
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
    })
}
