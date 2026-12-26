//! Passwords of profiles (09 §12): given, asked for, changed and taken away. One small dialog
//! with the fields each of them needs.

use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::dialog::DialogId;
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, SharedString,
    Subscription, Window,
};
use hp_domain::ProfileId;
use hp_domain::command::seals::{
    ProfileLock, ProfilePassword, ProfileSeal, ProfileUnlock, ProfileUnseal,
};
use hp_domain::error::CommandError;
use hp_domain::profile::ProfileCard;
use hp_domain::route::Password;
use hp_domain::session::SessionState;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::check::CheckRow;
use hp_ui::components::dialog::{self, Contents};
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::metrics;

use super::{entries, gate, send};
use crate::ui::password_fields::{PasswordEvent, PasswordFields};
use crate::ui::{Ui, card, i18n, window};

/// What to do with the passwords of profiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    Unlock,
    Lock,
    Give,
    Change,
    Take,
}

pub fn run(work: Work, ids: Vec<ProfileId>, window: &mut Window, cx: &mut App) {
    let purpose = match work {
        Work::Lock => return send(ProfileLock { profile_ids: ids }, cx, |_, _, _| {}),
        Work::Unlock => Purpose::Unlock { launch: Vec::new() },
        Work::Give => Purpose::Give,
        Work::Change => Purpose::Change,
        Work::Take => Purpose::Take,
    };
    let lists = entries::lists(cx);
    let is_active = |id: &ProfileId| lists.session(*id).is_some_and(SessionState::is_active);
    if work != Work::Unlock && ids.iter().any(is_active) {
        let text = i18n::text("password.close_first", cx);
        toast::show(ToastKind::Info, text, None, window, cx);
        return;
    }
    open(purpose, ids, window, cx);
}

/// Everything that is unlocked is locked; what is open is locked when it closes.
pub fn lock_all(cx: &mut App) {
    send(ProfileLock::default(), cx, |_, window, cx| {
        let lists = entries::lists(cx);
        let stays_open = |card: &ProfileCard| {
            let session = lists.session(card.id);
            card.seal.is_some() && session.is_some_and(SessionState::is_active)
        };
        if lists.profiles.iter().any(stays_open) {
            let text = i18n::text("password.locked_later", cx);
            toast::show(ToastKind::Info, text, None, window, cx);
        }
    });
}

/// Asks for the password of the `locked` ones and opens all of `launch` after that.
pub fn unlock_and_launch(
    locked: Vec<ProfileId>,
    launch: Vec<ProfileId>,
    window: &mut Window,
    cx: &mut App,
) {
    open(Purpose::Unlock { launch }, locked, window, cx);
}

/// For profiles that are not there yet.
pub fn for_new(ready: impl Fn(Password, &mut App) + 'static, window: &mut Window, cx: &mut App) {
    open(Purpose::New(Rc::new(ready)), Vec::new(), window, cx);
}

type Ready = dyn Fn(Password, &mut App);

#[derive(Clone)]
enum Purpose {
    /// `launch`: the profiles the person has wanted to open.
    Unlock {
        launch: Vec<ProfileId>,
    },
    Give,
    New(Rc<Ready>),
    Change,
    Take,
}

impl Purpose {
    /// The part of the keys of its texts.
    fn key(&self) -> &'static str {
        match self {
            Self::Unlock { .. } => "unlock",
            Self::Give | Self::New(_) => "give",
            Self::Change => "change",
            Self::Take => "take",
        }
    }

    /// What the person should know before going on.
    fn about(&self) -> Option<&'static str> {
        match self {
            Self::Give | Self::New(_) => Some("password.give.about"),
            Self::Take => Some("password.take.about"),
            Self::Unlock { .. } | Self::Change => None,
        }
    }

    /// The names of its fields, from the first to the last.
    fn fields(&self) -> &'static [&'static str] {
        match self {
            Self::Unlock { .. } | Self::Take => &["password.password"],
            Self::Give | Self::New(_) => &["password.password", "password.again"],
            Self::Change => &["password.old", "password.new", "password.again"],
        }
    }

    fn asks_for_old(&self) -> bool {
        matches!(self, Self::Unlock { .. } | Self::Change | Self::Take)
    }

    fn asks_for_new(&self) -> bool {
        matches!(self, Self::Give | Self::New(_) | Self::Change)
    }

    /// Nobody can bring a forgotten password back: whoever gives the first one has to know.
    fn warns(&self) -> bool {
        matches!(self, Self::Give | Self::New(_))
    }
}

struct Form {
    /// The one it stands in: another may be open over it when the answer comes.
    dialog: Option<DialogId>,
    purpose: Purpose,
    ids: Vec<ProfileId>,
    fields: Entity<PasswordFields>,
    understands: bool,
    is_busy: bool,
    problem: Option<SharedString>,
    _subscription: Subscription,
}

fn open(purpose: Purpose, ids: Vec<ProfileId>, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let form = cx.new(|cx| Form::new(purpose, ids, window, cx));
    let fields = form.read(cx).fields.clone();
    let shown = form.clone();
    let dialog = window.open_dialog(cx, move |dialog, _, cx| {
        let title = shown.read(cx).title(cx);
        dialog::titled(dialog, title, metrics::WINDOW, cx).child(shown.clone())
    });
    form.update(cx, |form, _| form.dialog = Some(dialog));
    // Only now: the dialog gives the focus back to what had it when the dialog opened.
    fields.update(cx, |fields, cx| fields.focus(0, window, cx));
}

impl Form {
    fn new(
        purpose: Purpose,
        ids: Vec<ProfileId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let fields = cx.new(|cx| PasswordFields::new(purpose.fields(), window, cx));
        let subscription = cx.subscribe_in(&fields, window, |this, _, event, window, cx| {
            match event {
                PasswordEvent::Changed if this.problem.is_some() => {
                    // What is being corrected needs no blame.
                    this.problem = None;
                    cx.notify();
                }
                PasswordEvent::Changed => {}
                PasswordEvent::Done => this.submit(window, cx),
            }
        });
        Self {
            dialog: None,
            purpose,
            ids,
            fields,
            understands: false,
            is_busy: false,
            problem: None,
            _subscription: subscription,
        }
    }

    fn title(&self, cx: &App) -> SharedString {
        let key = format!("password.{}.title", self.purpose.key());
        let lists = entries::lists(cx);
        match (&self.purpose, &self.ids[..]) {
            (Purpose::Unlock { .. }, [id]) => {
                let name = lists.profile(*id).map(|card| card.name.to_string());
                let name = name.unwrap_or_default();
                i18n::text_with("password.unlock.title_of", "name", &name, cx)
            }
            (Purpose::Unlock { .. }, ids) => i18n::text_counted(&key, ids.len(), cx),
            _ => i18n::text(&key, cx),
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_busy {
            return;
        }
        let fields = self.fields.read(cx);
        let is_empty = fields.is_any_empty(cx);
        // The old one comes first, where there is one, and the new one twice after it.
        let of_new = usize::from(self.purpose.asks_for_old());
        let (old, new) = (fields.read(0, cx), fields.read(of_new, cx));
        let again = fields.read(of_new + 1, cx);
        let problem = if is_empty {
            Some("password.empty")
        } else if self.purpose.asks_for_new() && new != again {
            Some("password.differ")
        } else if self.purpose.warns() && !self.understands {
            Some("password.must_understand")
        } else {
            None
        };
        if let Some(problem) = problem {
            self.problem = Some(i18n::text(problem, cx));
            cx.notify();
            return;
        }
        self.is_busy = true;
        self.problem = None;
        cx.notify();
        let (core, profile_ids) = (Ui::global(cx).core.clone(), self.ids.clone());
        let purpose = self.purpose.clone();
        cx.spawn_in(window, async move |this, cx| {
            let answer = match &purpose {
                Purpose::Unlock { .. } => {
                    let request = ProfileUnlock {
                        profile_ids,
                        password: old,
                    };
                    core.call(request).await.map(|output| output.profiles)
                }
                Purpose::Give | Purpose::New(_) => {
                    let password = new.clone();
                    let request = ProfileSeal {
                        profile_ids,
                        password,
                    };
                    core.call(request).await.map(|_| Vec::new())
                }
                Purpose::Change => {
                    let new = new.clone();
                    let request = ProfilePassword {
                        profile_ids,
                        old,
                        new,
                    };
                    core.call(request).await.map(|_| Vec::new())
                }
                Purpose::Take => {
                    let request = ProfileUnseal {
                        profile_ids,
                        password: old,
                    };
                    core.call(request).await.map(|_| Vec::new())
                }
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_busy = false;
                this.take(answer, &new, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn take(
        &mut self,
        answer: Result<Vec<ProfileCard>, CommandError>,
        new: &Password,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opened = match answer {
            Ok(opened) => opened,
            Err(error) => {
                self.problem = Some(window::explain(&error, cx));
                return;
            }
        };
        match self.purpose.clone() {
            Purpose::Unlock { launch } => {
                let before = self.ids.len();
                self.ids
                    .retain(|id| opened.iter().all(|card| card.id != *id));
                let store = Ui::global(cx).profiles.clone();
                store.update(cx, |store, cx| store.learn(opened, cx));
                if self.ids.is_empty() {
                    self.close(window, cx);
                    // The next question cannot open while this one is still there.
                    window.defer(cx, move |_, cx| {
                        if !launch.is_empty() {
                            gate::launch(launch, cx);
                        }
                    });
                    return;
                }
                let is_wrong = self.ids.len() == before;
                self.problem = Some(if is_wrong {
                    i18n::text("refusals.password_wrong", cx)
                } else {
                    i18n::text_counted("password.others", self.ids.len(), cx)
                });
                self.fields.update(cx, |fields, cx| {
                    fields.clear(0, window, cx);
                    fields.focus(0, window, cx);
                });
            }
            Purpose::New(ready) => {
                ready(new.clone(), cx);
                self.close(window, cx);
            }
            Purpose::Give | Purpose::Change | Purpose::Take => self.close(window, cx),
        }
    }

    fn close(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.dialog {
            window.close_dialog_by_id(dialog, cx);
        }
    }

    fn understand(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let label = i18n::text("password.understand", cx);
        CheckRow::new(
            "password-understand",
            label,
            self.understands,
            move |is_on, _, cx| {
                this.update(cx, |this, cx| {
                    this.understands = is_on;
                    this.problem = None;
                    cx.notify();
                });
            },
        )
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let key = self.purpose.key();
        let about = self.purpose.about().map(|key| i18n::text(key, cx));
        let understand = self.purpose.warns().then(|| self.understand(cx));
        let label = if self.is_busy {
            i18n::text("password.busy", cx)
        } else {
            i18n::text(&format!("password.{key}.yes"), cx)
        };
        let yes = Action::new(
            "password-yes",
            label,
            ActionLook::Main,
            move |window, cx| {
                this.update(cx, |this, cx| this.submit(window, cx));
            },
        );
        Contents::new()
            .children(about.map(|text| card::words(text, cx)))
            .child(self.fields.clone())
            .children(understand)
            .children(self.problem.clone().map(|text| card::trouble(text, cx)))
            .buttons([card::cancel("password-cancel", cx), yes])
    }
}
