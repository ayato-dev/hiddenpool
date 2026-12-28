//! The window with the sets: extensions that go to profiles together (07 §5.2).

use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div, px,
};
use hp_domain::command::extensions::{ExtensionSetCreate, ExtensionSetDelete};
use hp_domain::extension::ExtensionSet;
use hp_domain::profile::GroupName;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::form::TextField;
use hp_ui::components::{Callback, spoken};
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::choice::{self, Gift};
use super::store::{Changed, ExtensionsStore};
use super::words;
use crate::ui::card;
use crate::ui::confirm::{self, Question};
use crate::ui::core_link::send;
use crate::ui::profiles::explain_text;
use crate::ui::{Ui, exchange, i18n, window};

pub struct Sets {
    close: Callback,
    store: Entity<ExtensionsStore>,
    /// The name of the next one.
    name: Entity<InputState>,
    problem: Option<SharedString>,
    is_busy: bool,
    _changes: [Subscription; 2],
}

impl Sets {
    pub fn new(close: Callback, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).extensions.clone();
        let placeholder = i18n::text("extensions.sets.name", cx);
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        Self {
            close,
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
            is_busy: false,
        }
    }

    /// The name of a new set can be written at once.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |name, cx| name.focus(window, cx));
    }

    /// The new set is empty, so the next thing is to fill it.
    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_busy {
            return;
        }
        let sent = self.name.read(cx).value();
        let name = match GroupName::new(&sent) {
            Ok(name) => name,
            Err(problem) => {
                self.problem = Some(explain_text(problem, "form.name_empty", cx));
                return cx.notify();
            }
        };
        let request = ExtensionSetCreate {
            name,
            extension_ids: Vec::new(),
        };
        self.is_busy = true;
        cx.notify();
        let created = Ui::global(cx).core.call(request);
        exchange::hear(created, window, cx, move |this, created, window, cx| {
            this.is_busy = false;
            match created {
                Ok(set) => {
                    // What was written since then is the name of the next one.
                    if this.name.read(cx).value() == sent {
                        this.name
                            .update(cx, |name, cx| name.set_value("", window, cx));
                    }
                    choice::for_set(&set, window, cx);
                    this.store.update(cx, |store, cx| store.learn_set(set, cx));
                }
                Err(error) => this.problem = Some(window::explain(&error, cx)),
            }
        });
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
            Action::new(id, i18n::text(label, cx), ActionLook::Nested, press).small()
        };
        div()
            .id(SharedString::from(id.to_string()))
            .flex_none()
            .p(metrics::FIELD_SPACE)
            .rounded(metrics::RADIUS_ROW)
            .bg(t.bg.field)
            .child(
                div()
                    .truncate()
                    .text_role(TextRole::Heading)
                    .child(spoken(set.name.to_string())),
            )
            .child(card::words(inside, cx).pt(px(4.)))
            .child(
                div()
                    .flex()
                    .gap(metrics::GAP)
                    .pt(px(14.))
                    .child(button(
                        "fill-set",
                        "extensions.sets.fill",
                        Box::new(move |window, cx| choice::for_set(&filled, window, cx)),
                    ))
                    .child(button(
                        "give-set",
                        "extensions.give_short",
                        Box::new(move |window, cx| choice::give(Gift::Set(id), window, cx)),
                    ))
                    .child(button("delete-set", "extensions.delete", Box::new(delete))),
            )
            .into_any_element()
    }
}

type Press = Box<dyn Fn(&mut Window, &mut App)>;

impl Render for Sets {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let title = card::title(i18n::text("extensions.sets.title", cx));
        let about = blocks
            .is_empty()
            .then(|| card::words(i18n::text("extensions.sets.about", cx), cx));
        let problem = self.problem.clone().map(|text| card::alert(text, cx));
        let name = i18n::text("extensions.sets.name", cx);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(card::head(title, Rc::clone(&self.close), cx))
            .child(
                card::body("extension-sets")
                    .children(about)
                    .children(blocks)
                    .children(problem),
            )
            .child(
                card::foot(cx)
                    .child(TextField::new(&self.name, name))
                    .child(create.icon(Icon::Plus).busy(self.is_busy)),
            )
    }
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use gpui_kit::TestAppContext;

    use super::*;
    use crate::ui::testing::Page;

    /// The page goes with the window of the program.
    #[gpui_kit::test]
    fn a_refusal_is_told_when_the_page_is_gone(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        page.ask(ExtensionSetCreate {
            name: GroupName::new("Shop").unwrap(),
            extension_ids: Vec::new(),
        });
        page.window.update(|window, cx| {
            let sets = cx.new(|cx| Sets::new(Rc::new(|_, _| {}), window, cx));
            sets.update(cx, |sets, cx| {
                sets.name
                    .update(cx, |name, cx| name.set_value("Shop", window, cx));
                sets.create(window, cx);
            });
        });
        page.settle();
        assert_eq!(page.toasts(), 1);
    }

    #[gpui_kit::test]
    fn a_name_that_cannot_be_is_told(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        page.window.update(|window, cx| {
            let sets = cx.new(|cx| Sets::new(Rc::new(|_, _| {}), window, cx));
            sets.update(cx, |sets, cx| {
                let long = "a".repeat(1000);
                sets.name
                    .update(cx, |name, cx| name.set_value(long, window, cx));
                sets.create(window, cx);
                assert!(sets.problem.is_some());
            });
        });
    }
}
