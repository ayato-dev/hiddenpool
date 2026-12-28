//! Changes of profiles that can be taken back: by the button of a toast, and by the keys while the
//! change is the last one.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::{App, SharedString, Window};
use hp_domain::ProfileId;
use hp_domain::command::profiles::{
    ProfileBulkUpdate, ProfilePart, ProfilePatch, ProfileRestore, ProfileRevert,
};
use hp_domain::profile::ProfileCard;
use hp_ui::components::Callback;
use hp_ui::components::toast::{self, ToastKind};

use super::send;
use crate::ui::{Ui, i18n};

/// The keys take a change back for so long. Later the person has something else in mind.
pub const IN_MIND: Duration = Duration::from_secs(10);

enum Way {
    Revert(ProfileRevert),
    Restore(ProfileRestore),
}

/// Takes one change back, once: by the button of its toast or by the keys, whichever comes first.
#[derive(Clone)]
pub struct Undo(Rc<Cell<Option<Way>>>);

impl Undo {
    fn new(way: Way) -> Self {
        Self(Rc::new(Cell::new(Some(way))))
    }

    /// `profiles`: as they were. Only what the change has touched comes back.
    pub fn revert(
        profiles: Vec<ProfileCard>,
        touched: impl IntoIterator<Item = ProfilePart>,
    ) -> Self {
        let parts = touched.into_iter().collect();
        Self::new(Way::Revert(ProfileRevert { profiles, parts }))
    }

    /// Out of the bin.
    pub fn restore(profile_ids: Vec<ProfileId>) -> Self {
        Self::new(Way::Restore(ProfileRestore { profile_ids }))
    }

    /// Makes it the last change: from now on the keys take this one back.
    pub fn keep(&self, cx: &mut App) {
        let profiles = Ui::global(cx).profiles.clone();
        profiles.update(cx, |profiles, cx| profiles.keep(self.clone(), cx));
    }

    pub fn run(&self, cx: &mut App) {
        match self.0.take() {
            Some(Way::Revert(request)) => send(request, cx, |_, _, _| {}),
            Some(Way::Restore(request)) => send(request, cx, |_, _, _| {}),
            None => {}
        }
    }

    /// The button of the toast that tells of the change.
    pub fn button(self, cx: &App) -> (SharedString, Callback) {
        let run: Callback = Rc::new(move |_, cx| self.run(cx));
        (i18n::text("profiles.undo", cx), run)
    }
}

/// What follows a change that cannot be taken back: the keys leave alone what was before it.
pub fn forget(cx: &mut App) {
    let profiles = Ui::global(cx).profiles.clone();
    profiles.update(cx, |profiles, _| profiles.keep_nothing());
}

/// What follows a change: the keys can take it back, and when it has touched many profiles, the
/// button of a toast as well. One change is visible in its row. `before`: the profiles as they were.
pub fn changed(
    before: Vec<ProfileCard>,
    touched: impl IntoIterator<Item = ProfilePart>,
    window: &mut Window,
    cx: &mut App,
) {
    let count = before.len();
    let undo = Undo::revert(before, touched);
    undo.keep(cx);
    if count > 1 {
        let text = i18n::text_counted("profiles.changed", count, cx);
        let undo = Some(undo.button(cx));
        toast::show(ToastKind::Info, text, undo, window, cx);
    }
}

/// The same change to all of `ids`.
pub fn change_all(ids: Vec<ProfileId>, change: ProfileBulkUpdate, cx: &mut App) {
    let touched = touched_by_all(&change);
    let request = ProfileBulkUpdate {
        profile_ids: ids,
        ..change
    };
    send(request, cx, move |before, window, cx| {
        changed(before.profiles, touched, window, cx);
    });
}

fn touched(parts: impl IntoIterator<Item = (bool, ProfilePart)>) -> BTreeSet<ProfilePart> {
    let parts = parts.into_iter().filter(|(is_touched, _)| *is_touched);
    parts.map(|(_, part)| part).collect()
}

/// What a change of one profile touches.
pub fn touched_by(patch: &ProfilePatch) -> BTreeSet<ProfilePart> {
    let ProfilePatch {
        name,
        group_id,
        stage_id,
        pinned,
        tags,
        note,
        picture,
        launch_mode,
        ignores_new_address,
        launch,
        route_id,
        // Answers to questions, and not fields of a profile.
        kind: _,
        skip_direct_prompt: _,
    } = patch;
    touched([
        (name.is_some(), ProfilePart::Name),
        (group_id.is_some(), ProfilePart::Group),
        (stage_id.is_some(), ProfilePart::Stage),
        (pinned.is_some(), ProfilePart::Pin),
        (tags.is_some(), ProfilePart::Tags),
        (note.is_some(), ProfilePart::Note),
        (picture.is_some(), ProfilePart::Picture),
        (launch_mode.is_some(), ProfilePart::LaunchMode),
        (ignores_new_address.is_some(), ProfilePart::NewAddress),
        (launch.is_some(), ProfilePart::Launch),
        (route_id.is_some(), ProfilePart::Route),
    ])
}

/// The same for a change of many.
fn touched_by_all(change: &ProfileBulkUpdate) -> BTreeSet<ProfilePart> {
    let ProfileBulkUpdate {
        profile_ids: _,
        set_group_id,
        set_stage_id,
        set_pinned,
        set_ignores_new_address,
        add_tags,
        remove_tags,
        // An answer to a question.
        set_skip_direct_prompt: _,
    } = change;
    let has_tags = !add_tags.is_empty() || !remove_tags.is_empty();
    touched([
        (set_group_id.is_some(), ProfilePart::Group),
        (set_stage_id.is_some(), ProfilePart::Stage),
        (set_pinned.is_some(), ProfilePart::Pin),
        (set_ignores_new_address.is_some(), ProfilePart::NewAddress),
        (has_tags, ProfilePart::Tags),
    ])
}
