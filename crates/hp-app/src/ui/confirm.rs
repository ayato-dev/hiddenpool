//! The question before something that cannot be undone (07 §2.3). The safe answer has the
//! focus.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::WindowExt;
use gpui_kit::{
    App, AppContext as _, Entity, Global, ParentElement as _, SharedString, WeakEntity, Window,
};
use hp_ui::components::Callback;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::dialog::{self, Contents};
use hp_ui::metrics;

use super::card::words;
use super::i18n;

/// The questions that are never asked twice at once, by their names.
#[derive(Default)]
struct Asked(HashMap<&'static str, WeakEntity<Place>>);

impl Global for Asked {}

/// The place of a question. Its dialog holds it for as long as it is open.
pub struct Place;

/// `None`: this question is open already.
pub fn once(name: &'static str, cx: &mut App) -> Option<Entity<Place>> {
    let asked = cx.default_global::<Asked>();
    if asked.0.get(name).and_then(WeakEntity::upgrade).is_some() {
        return None;
    }
    let place = cx.new(|_| Place);
    let open = place.downgrade();
    cx.default_global::<Asked>().0.insert(name, open);
    Some(place)
}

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
        let no = Action::new(
            "confirm-no",
            i18n::text("confirm.cancel", cx),
            ActionLook::Main,
            WindowExt::close_dialog,
        );
        let yes = Action::new(
            "confirm-yes",
            question.yes.clone(),
            ActionLook::Quiet,
            move |window, cx| {
                window.close_dialog(cx);
                on_yes(window, cx);
            },
        );
        let contents = Contents::new().child(words(question.text.clone(), cx));
        dialog::titled(dialog, question.title.clone(), metrics::WINDOW, cx)
            .child(contents.buttons([no, yes]))
    });
}
