//! What to tell the program with the agent. The key in it is shown only here and only once.

use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    App, ClipboardItem, InteractiveElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use hp_domain::command::agents::NewKey;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::dialog;
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::programs::Program;
use crate::ui::{Ui, card, i18n};

pub fn show(new: &NewKey, window: &mut Window, cx: &mut App) {
    let name = new.agent.name.to_string();
    let door = Ui::global(cx).agents.read(cx).list();
    let recipe = Rc::new(Program::of(&name).recipe(door, &new.key));
    window.open_dialog(cx, move |dialog, _, cx| {
        let t = tokens(cx);
        let title = i18n::text_with("agents.connect", "name", &name, cx);
        let place = i18n::text_with(recipe.place, "file", recipe.file.unwrap_or_default(), cx);
        let copied = Rc::clone(&recipe);
        let copy = Action::new(
            "recipe-copy",
            i18n::text("agents.copy", cx),
            ActionLook::Main,
            move |window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copied.text.clone()));
                let text = i18n::text("agents.copied", cx);
                toast::show(ToastKind::Info, text, None, window, cx);
            },
        );
        let done = Action::new(
            "recipe-done",
            i18n::text("agents.done", cx),
            ActionLook::Quiet,
            gpui_kit::Window::close_dialog,
        );
        dialog::titled(dialog, title, metrics::WINDOW_WIDE, cx).child(
            div()
                .flex()
                .flex_col()
                .gap(px(14.))
                .child(card::words(place, cx))
                .child(
                    div()
                        .id("recipe")
                        .max_h(px(260.))
                        .overflow_y_scroll()
                        .p(px(18.))
                        .rounded(metrics::RADIUS_ROW)
                        .bg(t.bg.field)
                        .text_role(TextRole::Mono)
                        .child(SharedString::from(recipe.text.clone())),
                )
                .child(card::words(i18n::text("agents.once", cx), cx))
                .child(
                    dialog::foot()
                        .pt(px(8.))
                        .child(done)
                        .child(copy.icon(Icon::Copy).wide()),
                ),
        )
    });
}

/// For pictures.
#[cfg(feature = "test-support")]
pub fn pretend_new_key(window: &mut Window, cx: &mut App) {
    let agent = Ui::global(cx)
        .agents
        .read(cx)
        .list()
        .agents
        .first()
        .cloned();
    if let Some(agent) = agent {
        let key = format!("hpmcp_{}", "Xk7Qp2Lm9".repeat(5));
        show(&NewKey { agent, key }, window, cx);
    }
}
