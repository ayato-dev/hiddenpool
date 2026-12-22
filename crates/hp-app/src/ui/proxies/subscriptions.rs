//! The panel with the subscriptions: what each has given, and what is left of the plan
//! (07 §4.6).

use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    px,
};
use hp_domain::command::subscriptions::{SubscriptionDelete, SubscriptionRefresh};
use hp_domain::subscription::{FetchProblem, SubscriptionCard};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::{TextRole, TextStyled as _, metrics, tokens};

use super::store::{Changed, ProxiesStore};
use crate::ui::confirm::{self, Question};
use crate::ui::core_link::send;
use crate::ui::{Ui, format, i18n};

pub struct Subscriptions {
    store: Entity<ProxiesStore>,
    _changes: Subscription,
}

impl Subscriptions {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).proxies.clone();
        Self {
            _changes: cx.subscribe(&store, |_, _, _: &Changed, cx| cx.notify()),
            store,
        }
    }

    fn block(card: &SubscriptionCard, refreshing: bool, cx: &App) -> AnyElement {
        let t = tokens(cx);
        let id = card.id;
        let line = |text: SharedString, wrong: bool| {
            div()
                .text_role(TextRole::Body)
                .text_color(if wrong { t.signal.fg } else { t.text.secondary })
                .child(text)
        };
        let delete = {
            let name = card.name.to_string();
            move |window: &mut Window, cx: &mut App| {
                let question = Question {
                    title: i18n::text_with("proxies.subs.delete_title", "name", &name, cx),
                    text: i18n::text("proxies.subs.delete_text", cx),
                    yes: i18n::text("proxies.delete", cx),
                };
                let delete = move |_: &mut Window, cx: &mut App| {
                    let request = SubscriptionDelete {
                        subscription_id: id,
                    };
                    send(request, cx, |_, _, _| {});
                };
                confirm::ask(question, delete, window, cx);
            }
        };
        let refresh = move |_: &mut Window, cx: &mut App| {
            let request = SubscriptionRefresh {
                subscription_ids: vec![id],
            };
            send(request, cx, |_, _, _| {});
        };
        let label = if refreshing {
            "proxies.subs.refreshing"
        } else {
            "proxies.subs.refresh"
        };
        let button = |what: &str, label: &str, press| {
            let id = SharedString::from(format!("{what}-{id}"));
            Action::new(id, i18n::text(label, cx), ActionLook::Quiet, press)
        };
        div()
            .border_b_1()
            .border_color(t.line.cell)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .px(metrics::CELL)
                    .py(px(16.))
                    .child(
                        div()
                            .truncate()
                            .text_role(TextRole::BodyStrong)
                            .child(card.name.to_string()),
                    )
                    .children(lines(card, cx).into_iter().map(|text| line(text, false)))
                    .children(card.problem.map(|found| line(problem(found, cx), true))),
            )
            .child(
                div()
                    .flex()
                    .h(metrics::FORM_ROW)
                    .border_t_1()
                    .border_color(t.line.cell)
                    .child(button("refresh", label, Box::new(refresh) as Press))
                    .child(div().border_l_1().border_color(t.line.cell).child(button(
                        "delete",
                        "proxies.delete",
                        Box::new(delete),
                    ))),
            )
            .into_any_element()
    }
}

type Press = Box<dyn Fn(&mut Window, &mut App)>;

/// What there is to tell about a subscription, one thing a line.
fn lines(card: &SubscriptionCard, cx: &App) -> Vec<SharedString> {
    let count = |number: u32| usize::try_from(number).unwrap_or(usize::MAX);
    let mut lines = vec![i18n::text_counted(
        "proxies.subs.servers",
        count(card.routes),
        cx,
    )];
    if card.gone > 0 {
        lines.push(i18n::text_counted(
            "proxies.subs.gone",
            count(card.gone),
            cx,
        ));
    }
    let usage = card.usage;
    if let Some(used) = usage.used {
        let used = i18n::file_size(used, cx);
        lines.push(match usage.total {
            Some(total) => {
                let total = i18n::file_size(total, cx);
                let values = [("used", &*used), ("total", &*total)];
                i18n::locale(cx)
                    .fill("proxies.subs.used_of", &values)
                    .into()
            }
            None => i18n::text_with("proxies.subs.used", "used", &used, cx),
        });
    }
    for (key, at) in [
        ("proxies.subs.ends", usage.ends_at),
        ("proxies.subs.updated", card.fetched_at),
    ] {
        lines.extend(at.map(|at| i18n::text_with(key, "at", &format::moment(at, cx), cx)));
    }
    lines
}

fn problem(problem: FetchProblem, cx: &App) -> SharedString {
    let key = match problem {
        FetchProblem::Address => "refusals.subscription_address",
        FetchProblem::AddressLost => "refusals.subscription_address_lost",
        FetchProblem::Network => "refusals.subscription_network",
        FetchProblem::Proxy => "refusals.subscription_proxy",
        FetchProblem::Refused { .. } => "refusals.subscription_refused",
        FetchProblem::TooLarge => "refusals.subscription_too_large",
        FetchProblem::Nothing => "refusals.subscription_nothing",
    };
    i18n::text(key, cx)
}

impl Render for Subscriptions {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let store = self.store.read(cx);
        let cards = store.subscriptions().iter();
        let blocks: Vec<_> = cards
            .map(|card| Self::block(card, store.is_refreshing(card.id), cx))
            .collect();
        div()
            .id("subscriptions")
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .px(metrics::CELL)
                    .py(px(20.))
                    .border_b_1()
                    .border_color(t.line.cell)
                    .text_role(TextRole::Panel)
                    .child(i18n::text("proxies.subs.title", cx)),
            )
            .children(blocks)
    }
}
