//! Passwords of profiles (09 §12): given, asked for, changed and taken away. One small dialog
//! with the fields each of them needs.

use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, SharedString,
    Subscription, Window,
};
use hp_domain::ProfileId;
use hp_domain::command::seals::{
    PasswordCheck, ProfileLock, ProfilePassword, ProfileSeal, ProfileUnlock, ProfileUnlockOutput,
    ProfileUnseal,
};
use hp_domain::profile::ProfileCard;
use hp_domain::route::Password;
use hp_domain::session::{LaunchProblem, SessionState};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::check::CheckRow;
use hp_ui::components::dialog::Contents;
use hp_ui::components::toast::{self, ToastKind};

use super::{entries, gate, opening, send, undo};
use crate::ui::awaited::{self, Awaited, Awaits};
use crate::ui::password_fields::{PasswordEvent, PasswordFields};
use crate::ui::{Ui, card, i18n};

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
        Work::Lock => return lock(ids, cx),
        Work::Unlock => return unlock(ids, window, cx),
        Work::Give => Purpose::Give,
        Work::Change => Purpose::Change,
        Work::Take => Purpose::Take,
    };
    let lists = entries::lists(cx);
    let is_active = |id: &ProfileId| lists.session(*id).is_some_and(SessionState::is_active);
    if ids.iter().any(is_active) {
        let text = i18n::text("password.close_first", cx);
        toast::show(ToastKind::Info, text, None, window, cx);
        return;
    }
    open(purpose, ids, window, cx);
}

/// Everything that is unlocked is locked.
pub fn lock_all(cx: &mut App) {
    lock(Vec::new(), cx);
}

/// `ids`: nobody means everybody. What is open is locked when it closes.
fn lock(ids: Vec<ProfileId>, cx: &mut App) {
    let request = ProfileLock {
        profile_ids: ids.clone(),
    };
    send(request, cx, move |_, window, cx| {
        let lists = entries::lists(cx);
        let stays_open = |card: &ProfileCard| {
            let is_meant = ids.is_empty() || ids.contains(&card.id);
            let session = lists.session(card.id);
            is_meant && card.seal.is_some() && session.is_some_and(SessionState::is_active)
        };
        if lists.profiles.iter().any(stays_open) {
            let text = i18n::text("password.locked_later", cx);
            toast::show(ToastKind::Info, text, None, window, cx);
        }
    });
}

/// Asks for the password of those that are locked: of some of the chosen ones it may be known, or
/// they have none.
fn unlock(ids: Vec<ProfileId>, window: &mut Window, cx: &mut App) {
    let lists = entries::lists(cx);
    let is_locked = |id: &ProfileId| lists.profile(*id).is_some_and(ProfileCard::is_locked);
    let locked: Vec<ProfileId> = ids.into_iter().filter(is_locked).collect();
    if !locked.is_empty() {
        unlock_and_launch(locked, Vec::new(), window, cx);
    }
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
    awaited: Awaited,
    purpose: Purpose,
    ids: Vec<ProfileId>,
    fields: Entity<PasswordFields>,
    understands: bool,
    _subscription: Subscription,
}

impl Awaits for Form {
    fn awaited(&mut self) -> &mut Awaited {
        &mut self.awaited
    }
}

fn open(purpose: Purpose, ids: Vec<ProfileId>, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let form = cx.new(|cx| Form::new(purpose, ids, window, cx));
    let fields = form.read(cx).fields.clone();
    awaited::open(&form, Form::title, window, cx);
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
        let subscription =
            cx.subscribe_in(&fields, window, |this, _, event, window, cx| match event {
                PasswordEvent::Changed => {
                    if this.awaited.forgive() {
                        cx.notify();
                    }
                }
                PasswordEvent::Done => this.submit(window, cx),
            });
        Self {
            awaited: Awaited::default(),
            purpose,
            ids,
            fields,
            understands: false,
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
        if self.awaited.is_busy() {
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
            self.awaited.blame(i18n::text(problem, cx));
            cx.notify();
            return;
        }
        self.awaited.begin();
        cx.notify();
        let (core, profile_ids) = (Ui::global(cx).core.clone(), self.ids.clone());
        let (purpose, password) = (self.purpose.clone(), new.clone());
        let nothing = ProfileUnlockOutput::default();
        let answer = async move {
            match purpose {
                Purpose::Unlock { .. } => {
                    let request = ProfileUnlock {
                        profile_ids,
                        password: old,
                    };
                    core.call(request).await
                }
                Purpose::Give => {
                    let request = ProfileSeal {
                        profile_ids,
                        password,
                    };
                    core.call(request).await.map(|_| nothing)
                }
                Purpose::New(_) => {
                    let request = PasswordCheck {
                        profile_ids,
                        password,
                    };
                    core.call(request).await.map(|_| nothing)
                }
                Purpose::Change => {
                    let request = ProfilePassword {
                        profile_ids,
                        old,
                        new: password,
                    };
                    core.call(request).await.map(|_| nothing)
                }
                Purpose::Take => {
                    let request = ProfileUnseal {
                        profile_ids,
                        password: old,
                    };
                    core.call(request).await.map(|_| nothing)
                }
            }
        };
        cx.spawn_in(window, async move |this, cx| {
            if let Some(opened) = awaited::hear(&this, answer, cx).await {
                let _ = this.update_in(cx, |this, window, cx| this.take(opened, new, window, cx));
            }
        })
        .detach();
    }

    /// `opened`: what has come of [`Purpose::Unlock`].
    fn take(
        &mut self,
        opened: ProfileUnlockOutput,
        new: Password,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.purpose.clone() {
            Purpose::Unlock { launch } => {
                let before = self.ids.len();
                let ProfileUnlockOutput { profiles, failed } = opened;
                self.ids
                    .retain(|id| profiles.iter().all(|card| card.id != *id));
                let store = Ui::global(cx).profiles.clone();
                store.update(cx, |store, cx| store.learn(profiles, cx));
                if self.ids.is_empty() {
                    self.awaited.close(window, cx);
                    // The next question cannot open while this one is still there.
                    window.defer(cx, move |_, cx| {
                        if !launch.is_empty() {
                            gate::launch(launch, cx);
                        }
                    });
                    return;
                }
                let is_wrong = self.ids.len() == before;
                let mut failed = failed.iter();
                let failed = failed.find(|failed| self.ids.contains(&failed.profile_id));
                self.awaited.end();
                self.awaited.blame(if let Some(failed) = failed {
                    opening::explain(&LaunchProblem::NotOpened(failed.problem), cx)
                } else if is_wrong {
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
                ready(new, cx);
                self.awaited.close(window, cx);
            }
            Purpose::Give | Purpose::Change | Purpose::Take => {
                undo::forget(cx);
                self.awaited.close(window, cx);
            }
        }
        cx.notify();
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
                    this.awaited.forgive();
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
        let label = i18n::text(&format!("password.{key}.yes"), cx);
        let yes = Action::new(
            "password-yes",
            label,
            ActionLook::Main,
            move |window, cx| {
                this.update(cx, |this, cx| this.submit(window, cx));
            },
        );
        let problem = self.awaited.problem();
        Contents::new()
            .children(about.map(|text| card::words(text, cx)))
            .child(self.fields.clone())
            .children(understand)
            .children(problem.map(|text| card::trouble(text, cx)))
            .buttons([
                card::cancel("password-cancel", cx),
                yes.busy(self.awaited.is_busy()),
            ])
    }
}
