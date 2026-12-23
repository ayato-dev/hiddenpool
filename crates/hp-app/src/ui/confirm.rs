//! The question before something that cannot be undone (07 §2.3). The safe answer has the
//! focus.

use std::rc::Rc;

use gpui_kit::component::WindowExt;
use gpui_kit::{App, ParentElement as _, SharedString, Window};
use hp_ui::components::Callback;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::dialog;
use hp_ui::metrics;

use super::card::words;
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
        let on_yes = Rc::clone(&on_yes);
        dialog::titled(dialog, question.title.clone(), metrics::WINDOW, cx)
            .child(words(question.text.clone(), cx))
            .child(
                dialog::foot()
                    .child(
                        Action::new(
                            "confirm-no",
                            i18n::text("confirm.cancel", cx),
                            ActionLook::Main,
                            WindowExt::close_dialog,
                        )
                        .wide(),
                    )
                    .child(
                        Action::new(
                            "confirm-yes",
                            question.yes.clone(),
                            ActionLook::Quiet,
                            move |window, cx| {
                                window.close_dialog(cx);
                                on_yes(window, cx);
                            },
                        )
                        .wide(),
                    ),
            )
    });
}
