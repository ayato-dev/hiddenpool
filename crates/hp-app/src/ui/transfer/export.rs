//! The question what to save: everything under a password, or only the settings, which can be
//! given to somebody else.

use std::path::Path;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::dialog::DialogId;
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Window, div,
};
use hp_domain::ProfileId;
use hp_domain::command::seals::ProfileSeal;
use hp_domain::command::transfer::{EXTENSION, ProfileExport, ProfileExportOutput};
use hp_domain::route::Password;
use hp_domain::session::SessionState;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::dialog::{self, Contents};
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::metrics;

use super::{Kind, file_name, is_busy, run, show_file, usual_folder};
use crate::ui::password_fields::{PasswordEvent, PasswordFields};
use crate::ui::profiles::entries;
use crate::ui::{Ui, card, i18n, window};

struct Export {
    ids: Vec<ProfileId>,
    /// With the sign-ins and the passwords, or only the settings.
    is_whole: bool,
    fields: Entity<PasswordFields>,
    is_busy: bool,
    problem: Option<SharedString>,
    /// Its own dialog: another question may have come over it.
    dialog: Option<DialogId>,
    _subscription: Subscription,
}

pub fn ask(ids: Vec<ProfileId>, window: &mut Window, cx: &mut App) {
    if ids.is_empty() || window.has_active_dialog(cx) {
        return;
    }
    let count = ids.len();
    let export = cx.new(|cx| Export::new(ids, window, cx));
    let fields = export.read(cx).fields.clone();
    let shown = export.clone();
    let dialog = window.open_dialog(cx, move |dialog, _, cx| {
        let title = i18n::text_counted("transfer.export.title", count, cx);
        dialog::titled(dialog, title, metrics::WINDOW, cx).child(shown.clone())
    });
    export.update(cx, |export, _| export.dialog = Some(dialog));
    // Only now: the dialog gives the focus back to what had it when the dialog opened.
    fields.update(cx, |fields, cx| fields.focus(0, window, cx));
}

impl Export {
    fn new(ids: Vec<ProfileId>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let names = ["password.password", "password.again"];
        let fields = cx.new(|cx| PasswordFields::new(&names, window, cx));
        let subscription = cx.subscribe_in(&fields, window, |this, _, event, window, cx| {
            match event {
                PasswordEvent::Changed => {
                    // What is being corrected needs no blame.
                    this.problem = None;
                    cx.notify();
                }
                PasswordEvent::Done => this.go_on(window, cx),
            }
        });
        Self {
            ids,
            is_whole: true,
            fields,
            is_busy: false,
            problem: None,
            dialog: None,
            _subscription: subscription,
        }
    }

    /// Asks the core whether the password is good enough, before anybody chooses a place.
    fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_busy {
            return;
        }
        if !self.is_whole {
            self.choose_place(Password::default(), window, cx);
            return;
        }
        let fields = self.fields.read(cx);
        let password = fields.read(0, cx);
        let problem = if fields.is_any_empty(cx) {
            Some("password.empty")
        } else if password != fields.read(1, cx) {
            Some("password.differ")
        } else {
            None
        };
        if let Some(problem) = problem {
            self.problem = Some(i18n::text(problem, cx));
            cx.notify();
            return;
        }
        self.is_busy = true;
        cx.notify();
        // For no profiles it only judges the password.
        let judged = Ui::global(cx).core.call(ProfileSeal {
            profile_ids: Vec::new(),
            password: password.clone(),
        });
        cx.spawn_in(window, async move |this, cx| {
            let judged = judged.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_busy = false;
                match judged {
                    Ok(_) => this.choose_place(password, window, cx),
                    Err(error) => this.problem = Some(window::explain(&error, cx)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn choose_place(&mut self, password: Password, window: &mut Window, cx: &mut Context<Self>) {
        let lists = entries::lists(cx);
        let name = match self.ids[..] {
            [id] => lists.profile(id).map(|card| card.name.to_string()),
            _ => None,
        };
        let name = name.unwrap_or_else(|| {
            i18n::text_counted("transfer.export.file", self.ids.len(), cx).to_string()
        });
        let name = format!("{}.{EXTENSION}", file_name(&name));
        let place = cx.prompt_for_new_path(&usual_folder(), Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            // No answer: the person has closed the window of Windows and is back here.
            let Ok(Ok(Some(path))) = place.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if is_busy(window, cx) {
                    return;
                }
                if let Some(dialog) = this.dialog {
                    window.close_dialog_by_id(dialog, cx);
                }
                begin(this.ids.clone(), &path, password, cx);
            });
        })
        .detach();
    }

    fn choices(&self, cx: &mut Context<Self>) -> Choices {
        let this = cx.entity();
        let choice = |is_whole: bool, key: &str| {
            let this = this.clone();
            Choice::new(
                i18n::text(key, cx),
                self.is_whole == is_whole,
                move |_, cx| {
                    this.update(cx, |this, cx| {
                        (this.is_whole, this.problem) = (is_whole, None);
                        cx.notify();
                    });
                },
            )
        };
        let choices = [
            choice(true, "transfer.export.whole"),
            choice(false, "transfer.export.settings"),
        ];
        Choices::new(
            "export-what",
            i18n::text("transfer.export.what", cx),
            choices,
        )
        .wide()
    }
}

fn begin(ids: Vec<ProfileId>, path: &Path, password: Password, cx: &mut App) {
    let request = ProfileExport {
        path: path.display().to_string(),
        password,
        profile_ids: ids,
    };
    let (count, path) = (request.profile_ids.len(), path.to_path_buf());
    let tell = move |done: ProfileExportOutput, window: &mut Window, cx: &mut App| {
        let text = i18n::text_counted("transfer.exported", done.count, cx);
        let show = Some(show_file(&path, cx));
        toast::show(ToastKind::Info, text, show, window, cx);
    };
    run(Kind::Export, count, request, cx, tell);
}

impl Render for Export {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lists = entries::lists(cx);
        let is_open = |id: &&ProfileId| lists.session(**id).is_some_and(SessionState::is_active);
        let open = self.ids.iter().filter(is_open).count();
        let about = if self.is_whole {
            "transfer.export.whole_about"
        } else {
            "transfer.export.settings_about"
        };
        let warning = (self.is_whole && open > 0)
            .then(|| i18n::text_counted("transfer.export.open", open, cx));
        let label = if self.is_busy {
            "password.busy"
        } else {
            "transfer.export.go_on"
        };
        let this = cx.entity();
        let label = i18n::text(label, cx);
        let go_on = Action::new(
            "export-go-on",
            label,
            ActionLook::Main,
            move |window, cx| {
                this.update(cx, |this, cx| this.go_on(window, cx));
            },
        );
        Contents::new()
            .child(div().flex().child(self.choices(cx)))
            .child(card::words(i18n::text(about, cx), cx))
            .children(self.is_whole.then(|| self.fields.clone()))
            .children(warning.map(|text| card::trouble(text, cx)))
            .children(self.problem.clone().map(|text| card::trouble(text, cx)))
            .buttons([card::cancel("export-cancel", cx), go_on])
    }
}
