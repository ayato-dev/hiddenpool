//! The panel of one agent: how much it may do, and what it need not ask about any more.

use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    px, relative,
};
use hp_domain::AgentId;
use hp_domain::agent::{AgentCard, AgentLevel, Allowed};
use hp_domain::command::agents::{AgentDelete, AgentRenew, AgentUpdate};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::form::FormRow;
use hp_ui::components::icon_cell::IconCell;
use hp_ui::{Icon, PixelIcon, TextRole, TextStyled as _, metrics, tokens};

use super::store::{AgentsStore, Changed};
use super::{connect, words};
use crate::ui::confirm::{self, Question};
use crate::ui::core_link::send;
use crate::ui::{Ui, format, i18n};

pub struct Details {
    pub id: AgentId,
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
    pub fn new(id: AgentId, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).agents.clone();
        Self {
            id,
            _changes: cx.subscribe(&store, |_, _, _: &Changed, cx| cx.notify()),
            store,
        }
    }

    fn head(card: &AgentCard, cx: &App) -> impl IntoElement {
        let t = tokens(cx);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(16.))
            .h(px(125.))
            .px(metrics::CELL)
            .border_b_1()
            .border_color(t.line.cell)
            .child(
                div()
                    .text_color(t.text.tertiary)
                    .child(PixelIcon::new(Icon::Robot, metrics::FLAG_LARGE)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_role(TextRole::Panel)
                            .line_clamp(2)
                            .child(card.name.to_string()),
                    )
                    .child(
                        div()
                            .pt(px(4.))
                            .text_role(TextRole::Body)
                            .text_color(t.text.secondary)
                            .child(last_seen(card, cx)),
                    ),
            )
    }

    fn level(card: &AgentCard, cx: &App) -> impl IntoElement {
        let t = tokens(cx);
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
            .border_b_1()
            .border_color(t.line.cell)
            .child(
                div()
                    .flex()
                    .h(metrics::FORM_ROW)
                    .border_b_1()
                    .border_color(t.line.cell)
                    .child(Choices::new("agent-level", name, AgentLevel::ALL.map(choice)).wide()),
            )
            .child(
                div()
                    .px(metrics::CELL)
                    .py(px(16.))
                    .text_role(TextRole::Body)
                    .text_color(t.text.secondary)
                    .child(i18n::text(&about, cx)),
            )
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
                .h(px(40.))
                .pl(px(12.))
                .child(div().flex_1().min_w_0().truncate().child(text))
                .child(IconCell::new(
                    ("agent-ask-again", ix),
                    Icon::Close,
                    i18n::text("agents.ask_again", cx),
                    take_back,
                ))
        };
        let lines = card.allowed.iter().enumerate().map(line);
        let lines = div().text_role(TextRole::Body).children(lines);
        let row = FormRow::new(i18n::text("agents.allowed", cx)).stacked();
        Some(row.child(lines).into_any_element())
    }

    fn buttons(card: &AgentCard, cx: &App) -> impl IntoElement {
        let line = tokens(cx).line.cell;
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
        let cell = |action| {
            div()
                .flex_basis(relative(0.5))
                .h(metrics::FORM_ROW)
                .border_b_1()
                .border_r_1()
                .border_color(line)
                .child(action)
        };
        div().flex().child(cell(renew)).child(cell(delete))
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
        // It may have been shown out while its panel was open.
        let Some(card) = self.store.read(cx).agent(self.id).cloned() else {
            return div().into_any_element();
        };
        div()
            .id("agent-details")
            .size_full()
            .overflow_y_scroll()
            .child(Self::head(&card, cx))
            .child(Self::level(&card, cx))
            .children(Self::allowed(&card, cx))
            .child(Self::buttons(&card, cx))
            .into_any_element()
    }
}
