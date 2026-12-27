//! The question what to save: everything for another computer of one's own, or less for somebody
//! else.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, SharedString,
    Subscription, Task, Window,
};
use hp_domain::ProfileId;
use hp_domain::command::seals::PasswordCheck;
use hp_domain::command::transfer::{EXTENSION, FilePart, ProfileExport, ProfileExportOutput};
use hp_domain::route::Password;
use hp_domain::session::SessionState;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::dialog::Contents;
use hp_ui::components::form::FormGroup;
use hp_ui::components::toast::{self, ToastKind};

use super::{Kind, file_name, is_busy, parts, run, show_file};
use crate::ui::awaited::{self, Awaited, Awaits};
use crate::ui::password_fields::{PasswordEvent, PasswordFields};
use crate::ui::profiles::entries;
use crate::ui::{Ui, card, files, i18n};

struct Export {
    awaited: Awaited,
    ids: Vec<ProfileId>,
    without: BTreeSet<FilePart>,
    fields: Entity<PasswordFields>,
    _subscription: Subscription,
}

impl Awaits for Export {
    fn awaited(&mut self) -> &mut Awaited {
        &mut self.awaited
    }
}

pub fn ask(ids: Vec<ProfileId>, window: &mut Window, cx: &mut App) {
    if ids.is_empty() || window.has_active_dialog(cx) {
        return;
    }
    let export = cx.new(|cx| Export::new(ids, window, cx));
    let fields = export.read(cx).fields.clone();
    let title = |export: &Export, cx: &App| {
        i18n::text_counted("transfer.export.title", export.ids.len(), cx)
    };
    awaited::open(&export, title, window, cx);
    // Only now: the dialog gives the focus back to what had it when the dialog opened.
    fields.update(cx, |fields, cx| fields.focus(0, window, cx));
}

impl Export {
    fn new(ids: Vec<ProfileId>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let names = ["password.password", "password.again"];
        let fields = cx.new(|cx| PasswordFields::new(&names, window, cx));
        let subscription =
            cx.subscribe_in(&fields, window, |this, _, event, window, cx| match event {
                PasswordEvent::Changed => {
                    this.awaited.forgive();
                    cx.notify();
                }
                PasswordEvent::Done => this.go_on(window, cx),
            });
        Self {
            awaited: Awaited::default(),
            ids,
            without: BTreeSet::new(),
            fields,
            _subscription: subscription,
        }
    }

    /// Asks the core whether the password is good enough, and then the person for a place. The window
    /// is busy until they have chosen one.
    fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.awaited.is_busy() {
            return;
        }
        let fields = self.fields.read(cx);
        let password = fields.read(0, cx);
        let problem = if password != fields.read(1, cx) {
            Some("password.differ")
        } else if password.is_empty() && self.has_data() {
            Some("password.empty")
        } else {
            None
        };
        if let Some(problem) = problem {
            self.awaited.blame(i18n::text(problem, cx));
            cx.notify();
            return;
        }
        self.awaited.begin();
        cx.notify();
        let judged = (!password.is_empty()).then(|| {
            Ui::global(cx).core.call(PasswordCheck {
                profile_ids: self.ids.clone(),
                password: password.clone(),
            })
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Some(judged) = judged
                && awaited::hear(&this, judged, cx).await.is_none()
            {
                return;
            }
            let Ok(place) = this.update(cx, |this, cx| this.choose_place(cx)) else {
                return;
            };
            let path = place.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.awaited.end();
                cx.notify();
                if let Some(path) = path
                    && !is_busy(window, cx)
                {
                    this.awaited.close(window, cx);
                    this.begin(&path, password, cx);
                }
            });
        })
        .detach();
    }

    fn choose_place(&self, cx: &mut App) -> Task<Option<PathBuf>> {
        let lists = entries::lists(cx);
        let name = match self.ids[..] {
            [id] => lists.profile(id).map(|card| card.name.to_string()),
            _ => None,
        };
        let name = name.unwrap_or_else(|| {
            i18n::text_counted("transfer.export.file", self.ids.len(), cx).to_string()
        });
        files::choose_place(&format!("{}.{EXTENSION}", file_name(&name)), cx)
    }

    fn begin(&self, path: &Path, password: Password, cx: &mut App) {
        let request = ProfileExport {
            path: path.display().to_string(),
            password,
            profile_ids: self.ids.clone(),
            without: self.without.clone(),
        };
        let (count, path) = (request.profile_ids.len(), path.to_path_buf());
        let tell = move |done: ProfileExportOutput, window: &mut Window, cx: &mut App| {
            let exported = i18n::text_counted("transfer.exported", done.count, cx);
            let show = Some(show_file(&path, cx));
            let left = done.without_data.len();
            if left == 0 {
                return toast::show(ToastKind::Info, exported, show, window, cx);
            }
            let left = i18n::text_counted("transfer.without_data", left, cx);
            let text = format!("{exported} {left}");
            toast::show(ToastKind::Error, text, show, window, cx);
        };
        run(Kind::Export(count), request, cx, tell);
    }

    fn take_along(&mut self, part: FilePart, is_on: bool) {
        parts::put(&mut self.without, part, is_on);
        // It may be about the password, and that may not be needed any more.
        self.awaited.forgive();
    }

    fn has_data(&self) -> bool {
        !self.without.contains(&FilePart::BrowserData)
    }

    /// What the person would not expect.
    fn warnings(&self, cx: &App) -> Vec<SharedString> {
        let lists = entries::lists(cx);
        let count = |is_so: &dyn Fn(&ProfileId) -> bool| {
            let found = self.ids.iter().filter(|id| is_so(id));
            found.count()
        };
        let open = count(&|id| lists.session(*id).is_some_and(SessionState::is_active));
        let sealed = count(&|id| lists.profile(*id).is_some_and(|card| card.seal.is_some()));
        let mut warnings = Vec::new();
        if self.has_data() && open > 0 {
            warnings.push(i18n::text_counted("transfer.export.open", open, cx));
        }
        if self.without.contains(&FilePart::Labels) && sealed > 0 {
            warnings.push(i18n::text("transfer.export.sealed_labels", cx));
        }
        warnings
    }
}

impl Render for Export {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let about = if self.has_data() {
            "transfer.export.remember"
        } else if self.without.contains(&FilePart::Proxies) {
            "transfer.export.unlocked"
        } else {
            "transfer.export.unlocked_proxies"
        };
        let this = cx.entity();
        let go_on = Action::new(
            "export-go-on",
            i18n::text("transfer.export.go_on", cx),
            ActionLook::Main,
            move |window, cx| {
                this.update(cx, |this, cx| this.go_on(window, cx));
            },
        );
        let row = |part| parts::row(part, &self.without, Self::take_along, cx);
        let parts = FilePart::ALL.map(row);
        let warnings = self.warnings(cx).into_iter();
        let problem = self.awaited.problem();
        Contents::new()
            .child(FormGroup::new(parts))
            .child(self.fields.clone())
            .child(card::words(i18n::text(about, cx), cx))
            .children(warnings.map(|text| card::trouble(text, cx)))
            .children(problem.map(|text| card::trouble(text, cx)))
            .buttons([
                card::cancel("export-cancel", cx),
                go_on.busy(self.awaited.is_busy()),
            ])
    }
}
