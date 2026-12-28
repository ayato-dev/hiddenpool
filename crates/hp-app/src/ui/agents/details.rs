//! The window about one agent: how much it may do, and what it need not ask about any more.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Context, Div, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div, px,
};
use hp_domain::AgentId;
use hp_domain::agent::{AgentCard, Allowed, Area, Rights, Rule};
use hp_domain::command::agents::{AgentDelete, AgentRenew, AgentUpdate};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::form::{FormGroup, FormRow};
use hp_ui::components::icon_button::IconButton;
use hp_ui::components::menu::{Entries, MenuButton, MenuEntry};
use hp_ui::components::{Callback, named, spoken};
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::store::{AgentsStore, Changed};
use super::{connect, programs, words};
use crate::connect::Program;
use crate::ui::confirm::{self, Question};
use crate::ui::core_link::send;
use crate::ui::profiles::chosen;
use crate::ui::{Ui, card, format, i18n};

pub struct Details {
    pub id: AgentId,
    close: Callback,
    /// It has been connected a moment ago.
    is_fresh: bool,
    /// Its program is on this computer.
    is_here: bool,
    /// It is getting another key; a second press must not make two of them.
    is_busy: bool,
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
        let agent = store.read(cx).agent(id);
        let program = agent.map(|agent| Program::of(agent.name.as_str()));
        let is_here = program.is_some_and(|program| program.is_here(&Ui::global(cx).places));
        Self {
            id,
            close,
            is_fresh: false,
            is_here,
            is_busy: false,
            _changes: cx.subscribe(&store, |_, _, _: &Changed, cx| cx.notify()),
            store,
        }
    }

    pub fn has_joined(&mut self, cx: &mut Context<Self>) {
        self.is_fresh = true;
        cx.notify();
    }

    fn connect_again(&mut self, program: Program, cx: &mut Context<Self>) {
        if self.is_busy {
            return;
        }
        self.is_busy = true;
        cx.notify();
        let joining = connect::renew(self.id, program, cx);
        cx.spawn(async move |this, cx| {
            let joined = joining.await;
            let _ = this.update(cx, |this, cx| {
                this.is_busy = false;
                cx.notify();
                if joined.is_some() {
                    this.has_joined(cx);
                }
            });
        })
        .detach();
    }

    /// Its program reads its settings only at the start.
    fn news(&self, card: &AgentCard, cx: &App) -> Option<Div> {
        let program = programs::name(Program::of(card.name.as_str()), cx);
        let text = i18n::text_with("agents.ready", "name", &program, cx);
        self.is_fresh.then(|| card::note(text, cx))
    }

    fn head(card: &AgentCard, cx: &App) -> impl IntoElement {
        let picture = programs::picture(Program::of(card.name.as_str()), px(56.));
        card::subject(picture, card.name.to_string(), last_seen(card, cx), cx)
    }

    /// The whole of it at once: everything, nothing, or the person chooses below.
    fn modes(card: &AgentCard, cx: &App) -> impl IntoElement {
        let id = card.id;
        let own = card.rights.only_rule();
        let choice = |(name, is_chosen, rights): (&str, bool, Rights)| {
            let label = i18n::text(&format!("agents.mode.{name}"), cx);
            Choice::new(label, is_chosen, move |_, cx| {
                if !is_chosen {
                    let rights = rights.clone();
                    give(id, |_| rights, cx);
                }
            })
        };
        let all = Rule::ALL.map(|rule| (rule.as_str(), own == Some(rule), Rights::all(rule)));
        let modes = all
            .into_iter()
            .chain([("own", own.is_none(), Rights::default())]);
        let name = i18n::text("agents.may", cx);
        div()
            .flex_none()
            .child(
                div()
                    .flex()
                    .child(Choices::new("agent-mode", name, modes.map(choice)).wide()),
            )
            .child(card::words(words::mode_about(&card.rights, cx), cx).pt(px(14.)))
            .children((own != Some(Rule::Allow)).then(|| {
                let not_covered = i18n::text("agents.not_covered", cx);
                card::hint(not_covered, cx).mt(px(14.))
            }))
    }

    /// Each kind of things with its rule.
    fn areas(card: &AgentCard, cx: &App) -> Vec<AnyElement> {
        const GROUPS: [(&str, &[Area]); 3] = [
            ("profiles", &[Area::See, Area::Open, Area::Edit]),
            (
                "pages",
                &[
                    Area::ReadPages,
                    Area::UsePages,
                    Area::Scripts,
                    Area::Cookies,
                ],
            ),
            (
                "rest",
                &[Area::Proxies, Area::Direct, Area::Programs, Area::Delete],
            ),
        ];
        let t = tokens(cx);
        let row = |area: &Area| {
            let area = *area;
            let words = |key: &str| i18n::text(&format!("agents.{key}.{}", area.as_str()), cx);
            let (name, about) = (words("area"), words("area_about"));
            let (id, present) = (card.id, card.rights.rule(area));
            let entries: Entries = Rc::new(move |cx| {
                let entry = |rule: Rule| {
                    MenuEntry::item(words::rule(rule, cx), move |_, cx| {
                        give(id, move |rights| rights.with(area, rule), cx);
                    })
                    .color(words::rule_color(rule))
                    .chosen(rule == present)
                };
                Rule::ALL.into_iter().map(entry).collect()
            });
            let rule = words::rule(present, cx);
            let told = named(&name, &rule);
            let shown = chosen(rule, Some(words::rule_color(present)));
            let menu = MenuButton::new(area.as_str(), told, shown, entries);
            div()
                .id(area.as_str())
                .flex()
                .items_center()
                .gap(px(16.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_role(TextRole::BodyStrong).child(spoken(name)))
                        .child(
                            div()
                                .text_role(TextRole::Small)
                                .text_color(t.text.tertiary)
                                .child(spoken(about)),
                        ),
                )
                .child(menu.size(px(190.), metrics::CONTROL))
        };
        let group = |(name, areas): (&str, &'static [Area])| {
            let name = i18n::text(&format!("agents.group.{name}"), cx);
            div()
                .flex()
                .flex_none()
                .flex_col()
                .gap(px(12.))
                .pt(px(14.))
                .child(
                    div()
                        .text_role(TextRole::BodyStrong)
                        .text_color(t.text.secondary)
                        .child(spoken(name)),
                )
                .children(areas.iter().map(row))
                .into_any_element()
        };
        GROUPS.map(group).into()
    }

    /// The words "yes, for always" the person can take back.
    fn allowed(card: &AgentCard, cx: &App) -> Option<FormGroup> {
        let id = card.id;
        let line = |(ix, allowed): (usize, &Allowed)| {
            let place = match allowed.profile_id {
                Some(profile) => words::profiles(&[profile], cx),
                None => Some(i18n::text("agents.everywhere", cx)),
            };
            let does = words::does(&allowed.command, cx);
            let text: SharedString = match place {
                Some(place) => format!("{does}: {place}").into(),
                None => does,
            };
            let taken = allowed.clone();
            let take_back = move |_: &mut Window, cx: &mut App| {
                let request = AgentUpdate {
                    agent_id: id,
                    rights: None,
                    forget: Some(taken.clone()),
                };
                send(request, cx, |_, _, _| {});
            };
            let again = i18n::text("agents.ask_again", cx);
            let again =
                IconButton::new(("agent-ask-again", ix), Icon::Close, again, take_back).small();
            FormRow::said(text).end(again)
        };
        let lines = FormGroup::some(card.allowed.iter().enumerate().map(line))?;
        Some(lines.titled(i18n::text("agents.allowed", cx)))
    }

    fn buttons(&self, card: &AgentCard, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let id = card.id;
        let program = Program::of(card.name.as_str());
        let this = cx.entity();
        let again = move |_: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.connect_again(program, cx));
        };
        let by_hand = move |window: &mut Window, cx: &mut App| {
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
        };
        let quiet = |id: &'static str, key: &str| (id, i18n::text(key, cx), ActionLook::Quiet);
        let again = self.is_here.then(|| {
            let (id, label, look) = quiet("agent-again", "agents.again");
            let again = Action::new(id, label, look, again);
            again.wide().busy(self.is_busy)
        });
        let (renew, label, look) = quiet("agent-renew", "agents.new_key");
        let renew = Action::new(renew, label, look, by_hand);
        let (delete, label, look) = quiet("agent-delete", "agents.delete");
        let delete = Action::new(delete, label, look, move |window, cx| {
            ask_to_delete(id, window, cx);
        });
        card::foot(cx)
            .children(again)
            .child(renew.wide())
            .child(delete.icon(Icon::Bin).wide())
    }
}

fn give(id: AgentId, change: impl FnOnce(Rights) -> Rights + 'static, cx: &mut App) {
    let agents = Ui::global(cx).agents.clone();
    agents.update(cx, |agents, cx| agents.give(id, change, cx));
}

pub fn ask_to_delete(id: AgentId, window: &mut Window, cx: &mut App) {
    let Some(card) = Ui::global(cx).agents.read(cx).agent(id).cloned() else {
        return;
    };
    let question = Question {
        title: i18n::text_with("agents.delete_title", "name", card.name.as_str(), cx),
        text: i18n::text("agents.delete_text", cx),
        yes: i18n::text("agents.delete", cx),
    };
    let delete = move |_: &mut Window, cx: &mut App| {
        let gone = card.clone();
        send(AgentDelete { agent_id: id }, cx, move |_, _, cx| {
            connect::forget(&gone, cx);
        });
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
                    .children(self.news(&card, cx))
                    .child(Self::modes(&card, cx))
                    .children(Self::areas(&card, cx))
                    .children(Self::allowed(&card, cx)),
            )
            .child(self.buttons(&card, cx))
            .into_any_element()
    }
}
