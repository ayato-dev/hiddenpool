//! The window about one agent: how much it may do, and what it need not ask about any more.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Window, div, px,
};
use hp_domain::AgentId;
use hp_domain::agent::{AgentCard, AgentLevel, Allowed};
use hp_domain::command::agents::{AgentDelete, AgentRenew, AgentUpdate};
use hp_ui::components::Callback;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::form::FormRow;
use hp_ui::components::icon_button::IconButton;
use hp_ui::{Icon, TextRole, TextStyled as _, tokens};

use super::programs::Program;
use super::store::{AgentsStore, Changed};
use super::{connect, words};
use crate::ui::confirm::{self, Question};
use crate::ui::core_link::send;
use crate::ui::{Ui, card, format, i18n};

pub struct Details {
    pub id: AgentId,
    close: Callback,
    store: Entity<AgentsStore>,
    _changes: Subscription,
}

/// When an agent has been here the last time.
pub fn last_seen(card: &AgentCard, cx: &App) -> SharedString {
    match card.last_used_at {
        Some(at) => i18n::text_with("agents.last_seen", "at", &format::moment(at, cx), cx),
        None => i18n::text("agents.never_seen", cx),
    }
}

impl Details {
    pub fn new(id: AgentId, close: Callback, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).agents.clone();
        Self {
            id,
            close,
            _changes: cx.subscribe(&store, |_, _, _: &Changed, cx| cx.notify()),
            store,
        }
    }

    fn head(card: &AgentCard, cx: &App) -> impl IntoElement {
        let t = tokens(cx);
        div()
            .flex()
            .items_center()
            .gap(px(16.))
            .child(Program::of(card.name.as_str()).picture(px(56.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(card::title(card.name.to_string()).line_clamp(2))
                    .child(
                        div()
                            .pt(px(4.))
                            .text_role(TextRole::Small)
                            .text_color(t.text.tertiary)
                            .child(last_seen(card, cx)),
                    ),
            )
    }

    fn level(card: &AgentCard, cx: &App) -> impl IntoElement {
        let id = card.id;
        let choice = |level: AgentLevel| {
            let label = words::level(level, cx);
            Choice::new(label, card.level == level, move |_, cx| {
                let request = AgentUpdate {
                    agent_id: id,
                    name: None,
                    level: Some(level),
                    forget: None,
                };
                send(request, cx, |_, _, _| {});
            })
        };
        let name = i18n::text("agents.may", cx);
        let about = format!("agents.level_about.{}", card.level.as_str());
        div()
            .flex_none()
            .child(
                div()
                    .flex()
                    .child(Choices::new("agent-level", name, AgentLevel::ALL.map(choice)).wide()),
            )
            .child(card::words(i18n::text(&about, cx), cx).py(px(14.)))
    }

    /// The words "yes, for always" the person can take back.
    fn allowed(card: &AgentCard, cx: &App) -> Option<AnyElement> {
        if card.allowed.is_empty() {
            return None;
        }
        let id = card.id;
        let line = |(ix, allowed): (usize, &Allowed)| {
            let place = match allowed.profile_id {
                Some(profile) => words::profiles(&[profile], cx),
                None => Some(i18n::text("agents.everywhere", cx)),
            };
            let does = words::does(&allowed.command, cx);
            let text = match place {
                Some(place) => format!("{does}: {place}").into(),
                None => does,
            };
            let taken = allowed.clone();
            let take_back = move |_: &mut Window, cx: &mut App| {
                let request = AgentUpdate {
                    agent_id: id,
                    name: None,
                    level: None,
                    forget: Some(taken.clone()),
                };
                send(request, cx, |_, _, _| {});
            };
            div()
                .flex()
                .items_center()
                .h(px(48.))
                .child(div().flex_1().min_w_0().truncate().child(text))
                .child(
                    IconButton::new(
                        ("agent-ask-again", ix),
                        Icon::Close,
                        i18n::text("agents.ask_again", cx),
                        take_back,
                    )
                    .small(),
                )
        };
        let lines = card.allowed.iter().enumerate().map(line);
        let lines = div().text_role(TextRole::Body).children(lines);
        let row = FormRow::new(i18n::text("agents.allowed", cx)).stacked();
        Some(row.child(lines).into_any_element())
    }

    fn buttons(card: &AgentCard, cx: &App) -> impl IntoElement {
        let id = card.id;
        let renew = Action::new(
            "agent-renew",
            i18n::text("agents.new_key", cx),
            ActionLook::Quiet,
            move |window, cx| {
                let question = Question {
                    title: i18n::text("agents.new_key_title", cx),
                    text: i18n::text("agents.new_key_text", cx),
                    yes: i18n::text("agents.new_key", cx),
                };
                let renew = move |_: &mut Window, cx: &mut App| {
                    let request = AgentRenew { agent_id: id };
                    send(request, cx, |new, window, cx| {
                        connect::show(&new, window, cx);
                    });
                };
                confirm::ask(question, renew, window, cx);
            },
        );
        let delete = Action::new(
            "agent-delete",
            i18n::text("agents.delete", cx),
            ActionLook::Quiet,
            move |window, cx| ask_to_delete(id, window, cx),
        );
        card::foot()
            .child(renew.wide())
            .child(delete.icon(Icon::Bin).wide())
    }
}

pub fn ask_to_delete(id: AgentId, window: &mut Window, cx: &mut App) {
    let Some(card) = Ui::global(cx).agents.read(cx).agent(id) else {
        return;
    };
    let question = Question {
        title: i18n::text_with("agents.delete_title", "name", card.name.as_str(), cx),
        text: i18n::text("agents.delete_text", cx),
        yes: i18n::text("agents.delete", cx),
    };
    let delete = move |_: &mut Window, cx: &mut App| {
        send(AgentDelete { agent_id: id }, cx, |_, _, _| {});
    };
    confirm::ask(question, delete, window, cx);
}

impl Render for Details {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // It may have been shown out while its window was open.
        let Some(card) = self.store.read(cx).agent(self.id).cloned() else {
            return div().into_any_element();
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(card::head(
                Self::head(&card, cx),
                Rc::clone(&self.close),
                cx,
            ))
            .child(
                card::body("agent-details")
                    .child(Self::level(&card, cx))
                    .children(Self::allowed(&card, cx)),
            )
            .child(Self::buttons(&card, cx))
            .into_any_element()
    }
}
