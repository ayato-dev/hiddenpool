//! Passwords of profiles (09 §12): given, asked for, changed and taken away. One small dialog
//! with the fields each of them needs.

use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div, px,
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
use hp_ui::components::dialog;
use hp_ui::components::form::{FormRow, TextField};
use hp_ui::components::icon_cell::IconCell;
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::{entries, gate, send};
use crate::ui::{Ui, i18n, window};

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
    purpose: Purpose,
    ids: Vec<ProfileId>,
    old: Entity<InputState>,
    new: Entity<InputState>,
    again: Entity<InputState>,
    is_shown: bool,
    understands: bool,
    is_busy: bool,
    problem: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

fn open(purpose: Purpose, ids: Vec<ProfileId>, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let form = cx.new(|cx| Form::new(purpose, ids, window, cx));
    let first = form.read(cx).fields()[0].clone();
    let shown = form.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
        let title = shown.read(cx).title(cx);
        dialog::titled(dialog, title, metrics::DIALOG, cx).child(shown.clone())
    });
    // Only now: the dialog gives the focus back to what had it when the dialog opened.
    first.update(cx, |field, cx| field.focus(window, cx));
}

impl Form {
    fn new(
        purpose: Purpose,
        ids: Vec<ProfileId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut field = || cx.new(|cx| InputState::new(window, cx).masked(true));
        let (old, new, again) = (field(), field(), field());
        let subscriptions = [&old, &new, &again].map(|field| {
            cx.subscribe_in(
                field,
                window,
                |this, field, event, window, cx| match event {
                    InputEvent::Change if this.problem.is_some() => {
                        // What is being corrected needs no blame.
                        this.problem = None;
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.go_on(field, window, cx),
                    _ => {}
                },
            )
        });
        Self {
            purpose,
            ids,
            old,
            new,
            again,
            is_shown: false,
            understands: false,
            is_busy: false,
            problem: None,
            _subscriptions: subscriptions.into(),
        }
    }

    /// In the order they stand in.
    fn fields(&self) -> Vec<Entity<InputState>> {
        let old = self.purpose.asks_for_old().then_some(&self.old);
        let new = self.purpose.asks_for_new();
        let new = new.then_some([&self.new, &self.again]);
        let fields = old.into_iter().chain(new.into_iter().flatten());
        fields.cloned().collect()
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

    /// `Enter` leads from field to field, and from the last one to the answer.
    fn go_on(&mut self, field: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        let fields = self.fields();
        let at = fields.iter().position(|other| other == field);
        match at.and_then(|at| fields.get(at + 1)) {
            Some(next) => next.update(cx, |next, cx| next.focus(window, cx)),
            None => self.submit(window, cx),
        }
    }

    fn password(field: &Entity<InputState>, cx: &App) -> Password {
        Password::new(field.read(cx).value().to_string())
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_busy {
            return;
        }
        let read = |field: &Entity<InputState>| Self::password(field, cx);
        let (old, new, again) = (read(&self.old), read(&self.new), read(&self.again));
        let is_empty = self.fields().iter().any(|field| read(field).is_empty());
        let problem = if is_empty {
            Some("password.empty")
        } else if new != again {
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
                    window.close_dialog(cx);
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
                self.old.update(cx, |old, cx| {
                    old.set_value("", window, cx);
                    old.focus(window, cx);
                });
            }
            Purpose::New(ready) => {
                ready(new.clone(), cx);
                window.close_dialog(cx);
            }
            Purpose::Give | Purpose::Change | Purpose::Take => window.close_dialog(cx),
        }
    }

    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_shown = !self.is_shown;
        let is_masked = !self.is_shown;
        for field in [&self.old, &self.new, &self.again] {
            field.update(cx, |field, cx| field.set_masked(is_masked, window, cx));
        }
        cx.notify();
    }

    fn row(&self, ix: usize, field: &Entity<InputState>, cx: &mut Context<Self>) -> AnyElement {
        let key = if *field == self.again {
            "password.again"
        } else if *field == self.old && self.purpose.asks_for_new() {
            "password.old"
        } else if *field == self.new && self.purpose.asks_for_old() {
            "password.new"
        } else {
            "password.password"
        };
        let name = i18n::text(key, cx);
        let this = cx.entity();
        let label = if self.is_shown {
            "password.hide"
        } else {
            "password.show"
        };
        // One eye is enough for all of the fields.
        let eye = (ix == 0).then(|| {
            let icon = if self.is_shown {
                Icon::EyeClosed
            } else {
                Icon::Eye
            };
            let label = i18n::text(label, cx);
            IconCell::new("password-eye", icon, label, move |window, cx| {
                this.update(cx, |this, cx| this.show(window, cx));
            })
            .large()
        });
        FormRow::new(name.clone())
            .child(TextField::new(field, name))
            .children(eye)
            .into_any_element()
    }

    fn understand(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let label = i18n::text("password.understand", cx);
        CheckRow::new(
            "password-understand",
            label.clone(),
            self.understands,
            move |is_on, _, cx| {
                this.update(cx, |this, cx| {
                    this.understands = is_on;
                    this.problem = None;
                    cx.notify();
                });
            },
        )
        .child(div().flex_1().text_role(TextRole::Body).child(label))
    }
}

impl Render for Form {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let this = cx.entity();
        let key = self.purpose.key();
        let about = (key != "unlock").then(|| i18n::text(&format!("password.{key}.about"), cx));
        let fields = self.fields();
        let rows: Vec<_> = fields
            .iter()
            .enumerate()
            .map(|(ix, field)| self.row(ix, field, cx))
            .collect();
        let understand = self.purpose.warns().then(|| self.understand(cx));
        let is_typing = fields
            .iter()
            .any(|field| field.focus_handle(cx).is_focused(window));
        let caps = is_typing && window.capslock().on;
        let hint = caps.then(|| i18n::text("password.caps_lock", cx));
        let label = if self.is_busy {
            i18n::text("password.busy", cx)
        } else {
            i18n::text(&format!("password.{key}.yes"), cx)
        };
        let line = |text: SharedString, color| {
            div()
                .px(metrics::CELL)
                .py(px(14.))
                .text_role(TextRole::Body)
                .text_color(color)
                .child(text)
        };
        div()
            .children(about.map(|text| line(text, t.text.secondary).pt(px(0.)).pb(px(20.))))
            .child(div().border_t_1().border_color(t.line.cell).children(rows))
            .children(understand)
            .children(hint.map(|text| line(text, t.text.secondary)))
            .children(self.problem.clone().map(|text| line(text, t.signal.fg)))
            .child(
                div()
                    .flex()
                    .h(metrics::PAGE_BAR)
                    .border_t_1()
                    .border_color(t.line.cell)
                    .child(div().flex_1().child(Action::new(
                        "password-cancel",
                        i18n::text("confirm.cancel", cx),
                        ActionLook::Quiet,
                        Window::close_dialog,
                    )))
                    .child(div().flex_1().child(Action::new(
                        "password-yes",
                        label,
                        ActionLook::Main,
                        move |window, cx| this.update(cx, |this, cx| this.submit(window, cx)),
                    ))),
            )
    }
}
