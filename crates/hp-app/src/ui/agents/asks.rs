//! Questions of agents (07 §7.3, §13): a bar over every page, so that nobody has to look for
//! them, and a dialog for whoever wants to know more. Nothing opens by itself.

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    px,
};
use hp_domain::agent::{Ask, Remember};
use hp_domain::command::agents::AgentAnswer;
use hp_domain::command::pages::ProfileTake;
use hp_domain::session::Hold;
use hp_domain::{AskId, ProfileId};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::banner::Banner;
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::dialog;
use hp_ui::components::form::{FormRow, Value};
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::{journal, words};
use crate::ui::core_link::send;
use crate::ui::{Ui, i18n};

/// Whatever waits for the person: the oldest question, and the profiles handed over to them.
pub fn bars(cx: &App) -> Vec<Banner> {
    let asks = &Ui::global(cx).agents.read(cx).list().asks;
    let mut bars: Vec<Banner> = Vec::new();
    if let Some(ask) = asks.first() {
        bars.push(question(ask, asks.len() - 1, cx));
    }
    let lists = Ui::global(cx).profiles.read(cx).lists();
    let mut handed: Vec<(ProfileId, &str)> = lists
        .holds
        .iter()
        .filter_map(|(id, hold)| match hold {
            Hold::Person {
                reason: Some(reason),
            } => Some((*id, reason.as_str())),
            _ => None,
        })
        .collect();
    handed.sort_unstable();
    bars.extend(
        handed
            .first()
            .map(|(id, reason)| handed_over(*id, reason, cx)),
    );
    bars
}

fn cell(action: Action, cx: &App) -> impl IntoElement {
    div()
        .flex_none()
        .border_l_1()
        .border_color(tokens(cx).line.cell)
        .child(action)
}

fn question(ask: &Ask, more: usize, cx: &App) -> Banner {
    let (id, shown) = (ask.id, ask.clone());
    let mut text = format!(
        "{}: {}",
        words::asks_title(ask, cx),
        words::asks_about(ask, cx)
    );
    if more > 0 {
        let more = i18n::text_with("agents.more_asks", "more", &i18n::number(more, cx), cx);
        text = format!("{text} ({more})");
    }
    let button = |id, key: &str, look, run: Box<dyn Fn(&mut Window, &mut App)>| {
        Action::new(id, i18n::text(key, cx), look, run)
    };
    let details = button(
        "ask-details",
        "agents.details",
        ActionLook::Quiet,
        Box::new(move |window, cx| show(shown.clone(), window, cx)),
    );
    let no = button(
        "ask-no",
        "agents.no",
        ActionLook::Quiet,
        Box::new(move |_, cx| answer(id, false, Remember::No, cx)),
    );
    let yes = button(
        "ask-yes",
        "agents.yes",
        ActionLook::Quiet,
        Box::new(move |_, cx| answer(id, true, Remember::No, cx)),
    );
    Banner::new("agent-ask", text)
        .calm(Icon::Robot)
        .child(cell(details, cx))
        .child(cell(no, cx))
        .child(cell(yes, cx))
}

fn handed_over(id: ProfileId, reason: &str, cx: &App) -> Banner {
    let name = words::profiles(&[id], cx).unwrap_or_default();
    let values = [("name", &*name), ("reason", reason)];
    let text = i18n::locale(cx).fill("agents.waits_for_you", &values);
    let back = Action::new(
        "profile-give-back",
        i18n::text("agents.give_back", cx),
        ActionLook::Quiet,
        move |_, cx| take(id, false, cx),
    );
    Banner::new("profile-handed-over", text)
        .calm(Icon::Robot)
        .child(cell(back, cx))
}

/// The person takes a profile from agents or gives it back.
pub fn take(profile_id: ProfileId, is_taken: bool, cx: &mut App) {
    let request = ProfileTake {
        profile_id,
        is_taken,
    };
    send(request, cx, |_, _, _| {});
}

fn answer(ask_id: AskId, is_allowed: bool, remember: Remember, cx: &mut App) {
    let request = AgentAnswer {
        ask_id,
        is_allowed,
        remember,
    };
    send(request, cx, |_, _, _| {});
}

/// What exactly an agent wants.
pub fn show(ask: Ask, window: &mut Window, cx: &mut App) {
    let remember: Entity<Remember> = cx.new(|_| Remember::No);
    window.open_dialog(cx, move |dialog, _, cx| {
        let t = tokens(cx);
        let row = |key: &str, value: Option<SharedString>| {
            value.map(|value| FormRow::new(i18n::text(key, cx)).child(Value::new(value)))
        };
        let rows = [
            row("section.profiles", words::profiles(&ask.profile_ids, cx)),
            row("agents.site", ask.site.clone().map(Into::into)),
        ];
        // The text of a script is what the person says yes to.
        let params = match ask.params["script"].as_str() {
            Some(script) => script.to_owned(),
            None => journal::readable(&ask.params.to_string()),
        };
        let params = (!params.is_empty()).then(|| {
            div()
                .id("ask-params")
                .max_h(px(220.))
                .overflow_y_scroll()
                .px(metrics::CELL)
                .py(px(14.))
                .border_t_1()
                .border_color(t.line.cell)
                .text_role(TextRole::Mono)
                .child(SharedString::from(params))
        });
        let id = ask.id;
        let answers = [
            ("ask-details-no", "agents.no", false),
            ("ask-details-yes", "agents.yes", true),
        ];
        let answers = answers.map(|(button, key, is_allowed)| {
            let remember = remember.clone();
            let action = Action::new(
                button,
                i18n::text(key, cx),
                ActionLook::Quiet,
                move |window, cx| {
                    window.close_dialog(cx);
                    let remember = *remember.read(cx);
                    answer(id, is_allowed, remember, cx);
                },
            );
            div()
                .flex_1()
                .border_l_1()
                .border_color(t.line.cell)
                .child(action)
        });
        dialog::titled(dialog, words::asks_title(&ask, cx), px(620.), cx).child(
            div()
                .child(
                    div()
                        .px(metrics::CELL)
                        .pb(px(20.))
                        .text_role(TextRole::Name)
                        .child(words::wants(&ask, cx)),
                )
                .child(
                    div()
                        .border_t_1()
                        .border_color(t.line.cell)
                        .children(rows.into_iter().flatten()),
                )
                .children(params)
                .children(ask.can_remember.then(|| how_long(&ask, &remember, cx)))
                .child(
                    div()
                        .flex()
                        .h(metrics::PAGE_BAR)
                        .border_t_1()
                        .border_color(t.line.cell)
                        .children(answers),
                ),
        )
    });
}

fn how_long(ask: &Ask, remember: &Entity<Remember>, cx: &App) -> AnyElement {
    let chosen = *remember.read(cx);
    let choice = |(value, key): (Remember, &str)| {
        let remember = remember.clone();
        Choice::new(i18n::text(key, cx), chosen == value, move |_, cx| {
            remember.update(cx, |remember, cx| {
                *remember = value;
                cx.notify();
            });
        })
    };
    let once = (Remember::No, "agents.only_now");
    let here = (Remember::Profiles, "agents.with_these");
    let always = (Remember::Everywhere, "agents.always");
    let choices = if ask.profile_ids.is_empty() {
        vec![once, always]
    } else {
        vec![once, here, always]
    };
    let name = i18n::text("agents.how_long", cx);
    div()
        .flex()
        .h(metrics::FORM_ROW)
        .border_t_1()
        .border_color(tokens(cx).line.cell)
        .child(Choices::new("ask-remember", name, choices.into_iter().map(choice)).wide())
        .into_any_element()
}
