//! What sites see of the computer behind a profile (07 §3.9.5): a line that opens into the
//! values, a new fingerprint and the way back to an old one.

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, Entity, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Window, div, px,
};
use hp_domain::ProfileId;
use hp_domain::command::fingerprints::{
    FingerprintGet, FingerprintOutput, FingerprintRegenerate, FingerprintRestore,
};
use hp_domain::identity::{Identity, Machine, Os, OsFamily};
use hp_domain::profile::EngineId;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::fold::Fold;
use hp_ui::components::form::{FormRow, Value};
use hp_ui::components::menu::{Entries, MenuCell, MenuEntry};
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{TextRole, TextStyled as _, metrics, tokens};

use super::store::Changed;
use super::{engine_name, entries, send};
use crate::ui::confirm::{self, Question};
use crate::ui::{Ui, format, i18n};

pub struct Fingerprint {
    id: ProfileId,
    shown: Option<FingerprintOutput>,
    /// Shared by all profiles: whoever compares them opens the values once.
    open: Entity<bool>,
    _subscriptions: [Subscription; 2],
}

impl Fingerprint {
    pub fn new(id: ProfileId, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).profiles.clone();
        let open = Ui::global(cx).fingerprint_open.clone();
        let mut this = Self {
            id,
            shown: None,
            _subscriptions: [
                cx.subscribe(&store, |this, _, _: &Changed, cx| this.read(cx)),
                cx.observe(&open, |_, _, cx| cx.notify()),
            ],
            open,
        };
        this.read(cx);
        this
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let answer = Ui::global(cx).core.call(FingerprintGet {
            profile_id: self.id,
        });
        cx.spawn(async move |this, cx| {
            // A profile that has just been deleted has nothing to show.
            let Ok(output) = answer.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.shown = Some(output);
                cx.notify();
            });
        })
        .detach();
    }

    /// The old fingerprints by the moments they were replaced at.
    fn history(&self, output: &FingerprintOutput) -> Entries {
        let profile_id = self.id;
        let history = output.history.clone();
        Rc::new(move |cx| {
            history
                .iter()
                .map(|old| {
                    let request = FingerprintRestore {
                        profile_id,
                        history_id: old.id,
                    };
                    MenuEntry::item(format::moment(old.replaced_at, cx), move |_, cx| {
                        send(request.clone(), cx, |_, window, cx| {
                            tell("profiles.fingerprint.restored", window, cx);
                        });
                    })
                })
                .collect()
        })
    }

    fn buttons(&self, output: &FingerprintOutput, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let id = self.id;
        let half = metrics::SIDE_PANEL / 2.;
        div()
            .flex()
            .h(metrics::FORM_ROW)
            .border_b_1()
            .border_color(t.line.cell)
            .child(div().flex_1().child(Action::new(
                "fingerprint-new",
                i18n::text("profiles.fingerprint.new", cx),
                ActionLook::Quiet,
                move |window, cx| renew(vec![id], window, cx),
            )))
            .when(!output.history.is_empty(), |this| {
                let back = i18n::text("profiles.fingerprint.back", cx);
                this.child(div().w(px(1.)).bg(t.line.cell)).child(
                    MenuCell::new(
                        "fingerprint-back",
                        back.clone(),
                        div().text_role(TextRole::Body).child(back),
                        self.history(output),
                    )
                    .size(half, metrics::FORM_ROW - px(1.)),
                )
            })
    }
}

fn tell(key: &str, window: &mut Window, cx: &mut App) {
    let text = i18n::text(key, cx);
    toast::show(ToastKind::Info, text, None, window, cx);
}

/// Gives the profiles new fingerprints. Asks first when sites already know one of them.
pub fn renew(ids: Vec<ProfileId>, window: &mut Window, cx: &mut App) {
    let known = entries::lists(cx)
        .profiles
        .iter()
        .any(|card| card.last_launch_at.is_some() && ids.contains(&card.id));
    let count = ids.len();
    let run = move |_: &mut Window, cx: &mut App| {
        let request = FingerprintRegenerate {
            profile_ids: ids.clone(),
        };
        send(request, cx, |changed, window, cx| {
            let text = i18n::text_counted("profiles.fingerprint.changed", changed.count, cx);
            toast::show(ToastKind::Info, text, None, window, cx);
        });
    };
    if !known {
        run(window, cx);
        return;
    }
    let question = Question {
        title: i18n::text_counted("profiles.fingerprint.ask", count, cx),
        text: i18n::text("profiles.fingerprint.ask_text", cx),
        yes: i18n::text("profiles.fingerprint.ask_yes", cx),
    };
    confirm::ask(question, run, window, cx);
}

fn system(os: &Os) -> SharedString {
    let family = match os.family {
        OsFamily::Windows => "Windows",
        OsFamily::Macos => "macOS",
        OsFamily::Linux => "Linux",
    };
    format!("{family} {}", os.version)
        .trim_end()
        .to_owned()
        .into()
}

/// The names of the values and the values.
fn values(identity: &Identity, cx: &App) -> Vec<(SharedString, SharedString)> {
    let name = |key: &str| i18n::text(&format!("profiles.fingerprint.{key}"), cx);
    let as_computer = name("as_computer");
    let screen = match identity.screen {
        Some(screen) => format!("{} × {}", screen.width, screen.height).into(),
        None => as_computer.clone(),
    };
    let mut values = vec![(name("screen"), screen), (name("gpu"), as_computer.clone())];
    match &identity.machine {
        Machine::Camoucat { cores, fonts } => {
            let cores = i18n::text_counted("profiles.fingerprint.cores", usize::from(*cores), cx);
            values.push((name("cpu"), cores));
            let fonts = if fonts.is_empty() {
                as_computer.clone()
            } else {
                fonts.len().to_string().into()
            };
            values.push((name("fonts"), fonts));
        }
        Machine::AliasMode { .. } => {
            let browser = engine_name(&EngineId::ALIASMODE);
            let drawn = i18n::text_with("profiles.fingerprint.drawn", "browser", &browser, cx);
            values.push((name("cpu"), drawn.clone()));
            values.push((name("fonts"), drawn));
        }
    }
    let (languages, time_zone) = match &identity.geo {
        Some(geo) => (
            geo.languages.join(", ").into(),
            geo.time_zone.clone().into(),
        ),
        None => (as_computer.clone(), as_computer),
    };
    values.push((name("languages"), languages));
    values.push((name("time_zone"), time_zone));
    values
}

impl Render for Fingerprint {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.open.clone();
        let is_open = *open.read(cx);
        let summary = match &self.shown {
            Some(output) => system(&output.identity.os),
            None => SharedString::default(),
        };
        let details = self.shown.clone().filter(|_| is_open).map(|output| {
            div()
                .children(
                    values(&output.identity, cx)
                        .into_iter()
                        .map(|(name, value)| FormRow::new(name).child(Value::new(value))),
                )
                .child(self.buttons(&output, cx))
        });
        div()
            .child(Fold::new(
                "fingerprint",
                i18n::text("profiles.fingerprint.title", cx),
                summary,
                is_open,
                move |_, cx| {
                    open.update(cx, |open, cx| {
                        *open = !*open;
                        cx.notify();
                    });
                },
            ))
            .children(details)
    }
}
