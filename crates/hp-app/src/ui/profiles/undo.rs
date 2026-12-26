//! The way back from a change of profiles.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::{App, SharedString};
use hp_domain::ProfileId;
use hp_domain::command::profiles::{ProfileRestore, ProfileRevert};
use hp_domain::profile::ProfileCard;
use hp_ui::components::Callback;

use super::send;
use crate::ui::i18n;

enum Way {
    Revert(Vec<ProfileCard>),
    Restore(Vec<ProfileId>),
}

/// Takes one change back, once: by the button of its toast or by the keys, whichever comes first.
#[derive(Clone, Default)]
pub struct Undo(Rc<Cell<Option<Way>>>);

impl Undo {
    fn new(way: Way) -> Self {
        Self(Rc::new(Cell::new(Some(way))))
    }

    /// `before`: the profiles as they were.
    pub fn revert(before: Vec<ProfileCard>) -> Self {
        Self::new(Way::Revert(before))
    }

    /// Out of the bin.
    pub fn restore(ids: Vec<ProfileId>) -> Self {
        Self::new(Way::Restore(ids))
    }

    pub fn run(&self, cx: &mut App) {
        match self.0.take() {
            Some(Way::Revert(profiles)) => send(ProfileRevert { profiles }, cx, |_, _, _| {}),
            Some(Way::Restore(profile_ids)) => {
                send(ProfileRestore { profile_ids }, cx, |_, _, _| {});
            }
            None => {}
        }
    }

    /// The button of the toast that tells of the change.
    pub fn button(self, cx: &App) -> (SharedString, Callback) {
        let run: Callback = Rc::new(move |_, cx| self.run(cx));
        (i18n::text("profiles.undo", cx), run)
    }
}
