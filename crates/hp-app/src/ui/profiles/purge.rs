//! The question before profiles are deleted for good. It is asked at once and tells how much
//! space their data take as soon as that is known: files are counted for as long as it takes.

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    App, AppContext as _, AsyncApp, Context, IntoElement, ParentElement as _, Render, Task, Window,
};
use hp_domain::ProfileId;
use hp_domain::command::profiles::{ProfileDataSize, ProfilePurge, Purged};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::dialog::Contents;

use super::undo;
use crate::ui::awaited::{self, Awaited, Awaits};
use crate::ui::card::{trouble, words};
use crate::ui::{Ui, i18n, window};

struct Purge {
    awaited: Awaited,
    ids: Vec<ProfileId>,
    /// `None`: nobody knows yet.
    size: Option<u64>,
    _counting: Task<()>,
}

impl Awaits for Purge {
    fn awaited(&mut self) -> &mut Awaited {
        &mut self.awaited
    }
}

pub fn ask(ids: Vec<ProfileId>, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let title = i18n::text_counted("profiles.purge_title", ids.len(), cx);
    let purge = cx.new(|cx| Purge::new(ids, cx));
    awaited::open(&purge, move |_, _| title.clone(), window, cx);
}

impl Purge {
    fn new(ids: Vec<ProfileId>, cx: &mut Context<Self>) -> Self {
        let size = Ui::global(cx).core.call(ProfileDataSize {
            profile_ids: ids.clone(),
        });
        Self {
            awaited: Awaited::default(),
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

    fn purge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.awaited.begin() {
            return;
        }
        cx.notify();
        // Only what the person was asked about, whatever has come into the bin since.
        let answer = Ui::global(cx).core.call(ProfilePurge {
            profile_ids: self.ids.clone(),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(purged) = awaited::hear(&this, answer, cx).await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| this.awaited.close(window, cx));
            AsyncApp::update(cx, |cx| {
                undo::forget(cx);
                tell_about_kept(purged, cx);
            });
        })
        .detach();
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
        let this = cx.entity();
        let yes = Action::new(
            "confirm-yes",
            i18n::text("profiles.purge_yes", cx),
            ActionLook::Quiet,
            move |window, cx| this.update(cx, |this, cx| this.purge(window, cx)),
        );
        Contents::new()
            .child(words(text, cx))
            .children(self.awaited.problem().map(|text| trouble(text, cx)))
            .buttons([no, yes.busy(self.awaited.is_busy())])
    }
}

/// Profiles whose files are in use stay; the person should know why they are still there.
fn tell_about_kept(purged: Purged, cx: &mut App) {
    if purged.kept > 0 {
        let text = i18n::text_counted("profiles.purge_kept", purged.kept, cx);
        window::tell_error(&text, cx);
    }
}
