//! The question before something that cannot be undone (07 §2.3). The safe answer has the
//! focus.

use std::rc::Rc;

use gpui_kit::component::WindowExt;
use gpui_kit::{App, ParentElement as _, SharedString, Styled as _, Window, div, px};
use hp_ui::components::Callback;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::dialog;
use hp_ui::{TextRole, TextStyled as _, metrics, tokens};

use super::i18n;

pub struct Question {
    pub title: SharedString,
    pub text: SharedString,
    /// Says what will happen, not "Yes".
    pub yes: SharedString,
}

pub fn ask(
    question: Question,
    on_yes: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let on_yes: Callback = Rc::new(on_yes);
    window.open_dialog(cx, move |dialog, _, cx| {
        let t = tokens(cx);
        let on_yes = Rc::clone(&on_yes);
        dialog::titled(dialog, question.title.clone(), metrics::DIALOG, cx).child(
            div()
                .child(
                    div()
                        .px(metrics::CELL)
                        .pb(px(26.))
                        .text_role(TextRole::Body)
                        .text_color(t.text.secondary)
                        .child(question.text.clone()),
                )
                .child(
                    div()
                        .flex()
                        .h(metrics::PAGE_BAR)
                        .border_t_1()
                        .border_color(t.line.cell)
                        .child(div().flex_1().child(Action::new(
                            "confirm-no",
                            i18n::text("confirm.cancel", cx),
                            ActionLook::Quiet,
                            WindowExt::close_dialog,
                        )))
                        .child(div().w(px(1.)).bg(t.line.cell))
                        .child(div().flex_1().child(Action::new(
                            "confirm-yes",
                            question.yes.clone(),
                            ActionLook::Quiet,
                            move |window, cx| {
                                window.close_dialog(cx);
                                on_yes(window, cx);
                            },
                        ))),
                ),
        )
    });
}
