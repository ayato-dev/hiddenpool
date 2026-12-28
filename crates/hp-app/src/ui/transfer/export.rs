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
use crate::ui::profiles::{Changed, entries};
use crate::ui::{Ui, card, files, i18n};

struct Export {
    awaited: Awaited,
    ids: Vec<ProfileId>,
    /// How many of them are open now, and how many have a password.
    open: usize,
    sealed: usize,
    without: BTreeSet<FilePart>,
    fields: Entity<PasswordFields>,
    _subscriptions: [Subscription; 2],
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
        let store = Ui::global(cx).profiles.clone();
        let subscriptions = [
            cx.subscribe_in(&fields, window, |this, _, event, window, cx| match event {
                PasswordEvent::Changed => {
                    this.awaited.forgive();
                    cx.notify();
                }
                PasswordEvent::Done => this.go_on(window, cx),
            }),
            cx.subscribe(&store, |this, _, _: &Changed, cx| {
                this.count(cx);
                cx.notify();
            }),
        ];
        let mut export = Self {
            awaited: Awaited::default(),
            ids,
            open: 0,
            sealed: 0,
            without: BTreeSet::new(),
            fields,
            _subscriptions: subscriptions,
        };
        export.count(cx);
        export
    }

    /// There may be thousands of them: no frame looks through them all.
    fn count(&mut self, cx: &App) {
        let lists = entries::lists(cx);
        let is_open = |id: &&ProfileId| lists.session(**id).is_some_and(SessionState::is_active);
        let cards = self.ids.iter().filter_map(|id| lists.profile(*id));
        self.open = self.ids.iter().filter(is_open).count();
        self.sealed = cards.filter(|card| card.seal.is_some()).count();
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
            let mut texts = vec![exported];
            let left = done.without_data.len();
            if left > 0 {
                texts.push(i18n::text_counted("transfer.without_data", left, cx));
            }
            let names = done.lost_extensions.join(", ");
            if !names.is_empty() {
                texts.push(i18n::text_with(
                    "transfer.lost_extensions",
                    "names",
                    &names,
                    cx,
                ));
            }
            // Whatever there is to do about it must not leave by itself.
            let kind = if texts.len() > 1 {
                ToastKind::Error
            } else {
                ToastKind::Info
            };
            toast::show(kind, texts.join(" "), show, window, cx);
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
        let mut warnings = Vec::new();
        if self.has_data() && self.open > 0 {
            warnings.push(i18n::text_counted("transfer.export.open", self.open, cx));
        }
        if self.sealed > 0 && parts::stay_under_a_password(&self.without) {
            warnings.push(i18n::text("transfer.stay_sealed", cx));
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
        let parts = FilePart::ALL.into_iter();
        let parts = parts
            .filter(|part| parts::is_offered(*part, &self.without))
            .map(|part| parts::row(part, &self.without, Self::take_along, cx));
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
