//! The question before profiles are deleted for good. It is asked at once and tells how much
//! space their data take as soon as that is known: files are counted for as long as it takes.

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    App, AppContext as _, Context, IntoElement, ParentElement as _, Render, Task, Window,
};
use hp_domain::ProfileId;
use hp_domain::command::profiles::{ProfileDataSize, ProfilePurge, Purged};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::dialog::{self, Contents};
use hp_ui::metrics;

use super::send;
use crate::ui::card::words;
use crate::ui::{Ui, i18n, window};

struct Purge {
    ids: Vec<ProfileId>,
    /// `None`: nobody knows yet.
    size: Option<u64>,
    _counting: Task<()>,
}

pub fn ask(ids: Vec<ProfileId>, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let title = i18n::text_counted("profiles.purge_title", ids.len(), cx);
    let purge = cx.new(|cx| Purge::new(ids, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        dialog::titled(dialog, title.clone(), metrics::WINDOW, cx).child(purge.clone())
    });
}

impl Purge {
    fn new(ids: Vec<ProfileId>, cx: &mut Context<Self>) -> Self {
        let size = Ui::global(cx).core.call(ProfileDataSize {
            profile_ids: ids.clone(),
        });
        Self {
            ids,
            size: None,
            _counting: cx.spawn(async move |this, cx| {
                // Without the size the question is still a question.
                let Ok(size) = size.await else { return };
                let _ = this.update(cx, |this, cx| {
                    this.size = Some(size.bytes);
                    cx.notify();
                });
            }),
        }
    }
}

impl Render for Purge {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = match self.size {
            Some(size) => {
                let size = i18n::file_size(size, cx);
                i18n::text_with("profiles.purge_text", "size", &size, cx)
            }
            None => i18n::text("profiles.purge_text_only", cx),
        };
        let no = Action::new(
            "confirm-no",
            i18n::text("confirm.cancel", cx),
            ActionLook::Main,
            Window::close_dialog,
        );
        let ids = self.ids.clone();
        let yes = Action::new(
            "confirm-yes",
            i18n::text("profiles.purge_yes", cx),
            ActionLook::Quiet,
            move |window, cx| {
                window.close_dialog(cx);
                // Only what the person was asked about, whatever has come into the bin since.
                let profile_ids = ids.clone();
                send(ProfilePurge { profile_ids }, cx, tell_about_kept);
            },
        );
        Contents::new().child(words(text, cx)).buttons([no, yes])
    }
}

/// Profiles whose files are in use stay; the person should know why they are still there.
fn tell_about_kept(purged: Purged, _: &mut Window, cx: &mut App) {
    if purged.kept > 0 {
        let text = i18n::text_counted("profiles.purge_kept", purged.kept, cx);
        // Not from inside the window: telling an error opens it by itself.
        cx.defer(move |cx| window::tell_error(&text, cx));
    }
}
