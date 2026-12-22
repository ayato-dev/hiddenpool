//! The panel with the sets: extensions that go to profiles together (07 §5.2).

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, px,
};
use hp_domain::command::extensions::{ExtensionSetCreate, ExtensionSetDelete};
use hp_domain::extension::ExtensionSet;
use hp_domain::profile::GroupName;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::form::TextField;
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::choice::{self, Gift};
use super::store::{Changed, ExtensionsStore};
use super::words;
use crate::ui::confirm::{self, Question};
use crate::ui::core_link::send;
use crate::ui::{Ui, i18n, window};

pub struct Sets {
    store: Entity<ExtensionsStore>,
    /// The name of the next one.
    name: Entity<InputState>,
    problem: Option<SharedString>,
    _changes: [Subscription; 2],
}

impl Sets {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).extensions.clone();
        let placeholder = i18n::text("extensions.sets.name", cx);
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        Self {
            _changes: [
                cx.subscribe(&store, |_, _, _: &Changed, cx| cx.notify()),
                cx.subscribe_in(
                    &name,
                    window,
                    |this, _, event: &InputEvent, window, cx| match event {
                        InputEvent::Change => {
                            this.problem = None;
                            cx.notify();
                        }
                        InputEvent::PressEnter { .. } => this.create(window, cx),
                        _ => {}
                    },
                ),
            ],
            store,
            name,
            problem: None,
        }
    }

    /// The name of a new set can be written at once.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |name, cx| name.focus(window, cx));
    }

    /// The new set is empty, so the next thing is to fill it.
    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(name) = GroupName::new(&self.name.read(cx).value()) else {
            return;
        };
        let request = ExtensionSetCreate {
            name,
            extension_ids: Vec::new(),
        };
        let created = Ui::global(cx).core.call(request);
        cx.spawn_in(window, async move |this, cx| {
            let created = created.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match created {
                    Ok(set) => {
                        this.name
                            .update(cx, |name, cx| name.set_value("", window, cx));
                        choice::for_set(&set, window, cx);
                    }
                    Err(error) => this.problem = Some(window::explain(&error, cx)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn block(&self, set: &ExtensionSet, cx: &App) -> AnyElement {
        let t = tokens(cx);
        let (id, name, filled) = (set.id, set.name.to_string(), set.clone());
        let store = self.store.read(cx);
        let cards = set.extensions.iter().filter_map(|id| store.card(*id));
        let names: Vec<SharedString> = cards.map(|card| words::name(card, cx)).collect();
        let inside = if names.is_empty() {
            i18n::text("extensions.sets.empty", cx)
        } else {
            names.join(", ").into()
        };
        let delete = move |window: &mut Window, cx: &mut App| {
            let question = Question {
                title: i18n::text_with("extensions.sets.delete_title", "name", &name, cx),
                text: i18n::text("extensions.sets.delete_text", cx),
                yes: i18n::text("extensions.delete", cx),
            };
            let delete = move |_: &mut Window, cx: &mut App| {
                send(ExtensionSetDelete { set_id: id }, cx, |_, _, _| {});
            };
            confirm::ask(question, delete, window, cx);
        };
        let button = |what: &str, label: &str, press: Press| {
            let id = SharedString::from(format!("{what}-{id}"));
            let button = Action::new(id, i18n::text(label, cx), ActionLook::Quiet, press);
            div().flex_1().child(button)
        };
        let line = || div().w(px(1.)).bg(t.line.cell);
        div()
            .border_b_1()
            .border_color(t.line.cell)
            .child(
                div()
                    .px(metrics::CELL)
                    .py(px(16.))
                    .child(
                        div()
                            .truncate()
                            .text_role(TextRole::BodyStrong)
                            .child(set.name.to_string()),
                    )
                    .child(
                        div()
                            .pt(px(4.))
                            .text_role(TextRole::Body)
                            .text_color(t.text.secondary)
                            .child(inside),
                    ),
            )
            .child(
                div()
                    .flex()
                    .h(metrics::FORM_ROW)
                    .border_t_1()
                    .border_color(t.line.cell)
                    .child(button(
                        "fill-set",
                        "extensions.sets.fill",
                        Box::new(move |window, cx| choice::for_set(&filled, window, cx)),
                    ))
                    .child(line())
                    .child(button(
                        "give-set",
                        "extensions.give_short",
                        Box::new(move |window, cx| choice::give(Gift::Set(id), window, cx)),
                    ))
                    .child(line())
                    .child(button("delete-set", "extensions.delete", Box::new(delete))),
            )
            .into_any_element()
    }
}

type Press = Box<dyn Fn(&mut Window, &mut App)>;

impl Render for Sets {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let this = cx.entity();
        let sets = self.store.read(cx).sets().to_vec();
        let has_name = !self.name.read(cx).value().trim().is_empty();
        let look = if has_name {
            ActionLook::Main
        } else {
            ActionLook::Quiet
        };
        let create = Action::new(
            "create-set",
            i18n::text("extensions.sets.create", cx),
            look,
            move |window, cx| this.update(cx, |this, cx| this.create(window, cx)),
        );
        let blocks: Vec<_> = sets.iter().map(|set| self.block(set, cx)).collect();
        let text = |text: SharedString, color| {
            div()
                .px(metrics::CELL)
                .py(px(16.))
                .border_b_1()
                .border_color(t.line.cell)
                .text_role(TextRole::Body)
                .text_color(color)
                .child(text)
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .id("extension-sets")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .px(metrics::CELL)
                            .py(px(20.))
                            .border_b_1()
                            .border_color(t.line.cell)
                            .text_role(TextRole::Panel)
                            .child(i18n::text("extensions.sets.title", cx)),
                    )
                    .children(
                        blocks.is_empty().then(|| {
                            text(i18n::text("extensions.sets.about", cx), t.text.secondary)
                        }),
                    )
                    .children(blocks),
            )
            .children(
                self.problem
                    .clone()
                    .map(|problem| text(problem, t.signal.fg)),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .h(metrics::PAGE_BAR)
                    .border_t_1()
                    .border_color(t.line.cell)
                    .child(div().flex_1().min_w_0().px(px(12.)).child(TextField::new(
                        &self.name,
                        i18n::text("extensions.sets.name", cx),
                    )))
                    .child(create.icon(Icon::Plus)),
            )
    }
}
