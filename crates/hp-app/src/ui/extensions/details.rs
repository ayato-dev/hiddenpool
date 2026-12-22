//! The panel of one extension: what it may do, and who has it (07 §5.1).

use std::collections::HashMap;

use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    px, relative,
};
use hp_domain::ExtensionId;
use hp_domain::command::extensions::{ExtensionAcceptUpdate, ExtensionDelete};
use hp_domain::extension::ExtensionCard;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::form::{FormRow, Value};
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::choice::{self, Gift};
use super::store::{Changed, ExtensionsStore};
use super::words;
use crate::ui::confirm::{self, Question};
use crate::ui::core_link::send;
use crate::ui::{Ui, format, i18n, profiles};

pub struct Details {
    pub id: ExtensionId,
    store: Entity<ExtensionsStore>,
    _changes: [Subscription; 2],
}

impl Details {
    pub fn new(id: ExtensionId, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).extensions.clone();
        let profiles = Ui::global(cx).profiles.clone();
        Self {
            id,
            _changes: [
                cx.subscribe(&store, |_, _, _: &Changed, cx| cx.notify()),
                cx.observe(&profiles, |_, _, cx| cx.notify()),
            ],
            store,
        }
    }

    fn head(card: &ExtensionCard, cx: &App) -> impl IntoElement {
        let t = tokens(cx);
        let at = format::moment(card.updated_at, cx);
        let updated = i18n::text_with("extensions.updated", "at", &at, cx);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(16.))
            .h(px(125.))
            .px(metrics::CELL)
            .border_b_1()
            .border_color(t.line.cell)
            .child(words::picture(card, metrics::FLAG_LARGE, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_role(TextRole::Panel)
                            .line_clamp(2)
                            .child(words::name(card, cx)),
                    )
                    .child(
                        div()
                            .pt(px(4.))
                            .text_role(TextRole::Body)
                            .text_color(t.text.secondary)
                            .child(updated),
                    ),
            )
    }

    /// A new version wants more than the person has agreed to.
    fn question(card: &ExtensionCard, cx: &App) -> Option<AnyElement> {
        let waiting = card.waiting.as_ref()?;
        let t = tokens(cx);
        let id = card.id;
        let text = i18n::text_with("extensions.wants", "version", &waiting.version, cx);
        let wants = words::rights(&waiting.wants, cx);
        let agree = Action::new(
            "extension-agree",
            i18n::text("extensions.agree", cx),
            ActionLook::Main,
            move |_, cx| {
                let request = ExtensionAcceptUpdate { extension_id: id };
                send(request, cx, |_, window, cx| {
                    let text = i18n::text("extensions.agreed", cx);
                    toast::show(ToastKind::Info, text, None, window, cx);
                });
            },
        );
        let line = |text: SharedString| div().child(text);
        Some(
            div()
                .border_b_1()
                .border_color(t.line.cell)
                .child(
                    div()
                        .px(metrics::CELL)
                        .py(px(16.))
                        .text_role(TextRole::Body)
                        .text_color(t.signal.fg)
                        .child(line(text))
                        .children(wants.into_iter().map(line)),
                )
                .child(div().h(metrics::FORM_ROW).child(agree))
                .into_any_element(),
        )
    }

    fn rows(card: &ExtensionCard, count: usize, cx: &App) -> Vec<AnyElement> {
        let row = |key: &str, value: SharedString| {
            FormRow::new(i18n::text(key, cx))
                .child(Value::new(value))
                .into_any_element()
        };
        let mut rows = vec![
            row("profiles.browser", words::browser(card.description.family)),
            row(
                "extensions.version",
                card.description.version.clone().into(),
            ),
            row("extensions.origin", words::origin(card, cx)),
            row("section.profiles", words::used(count, cx)),
        ];
        let rights = words::rights(&card.description.rights, cx);
        if !rights.is_empty() {
            let lines = rights
                .into_iter()
                .map(|right| div().pb(px(6.)).child(right));
            let lines = div()
                .px(px(12.))
                .pt(px(4.))
                .pb(px(6.))
                .text_role(TextRole::Body)
                .children(lines);
            let row = FormRow::new(i18n::text("extensions.may", cx)).stacked();
            rows.push(row.child(lines).into_any_element());
        }
        rows
    }

    fn buttons(card: &ExtensionCard, count: usize, cx: &App) -> impl IntoElement {
        let line = tokens(cx).line.cell;
        let (id, name) = (card.id, words::name(card, cx));
        let quiet = |id: &'static str, label: &str, press: Press| {
            Action::new(id, i18n::text(label, cx), ActionLook::Quiet, press)
        };
        let show: Press = Box::new(move |_, cx| profiles::show_with("ext", &name, cx));
        let show = (count > 0).then(|| quiet("extension-profiles", "proxies.show_profiles", show));
        let store = words::page(card).map(|page| {
            let open: Press = Box::new(move |_, cx| cx.open_url(&page));
            quiet("extension-page", "extensions.in_store", open)
        });
        let delete: Press = Box::new(move |window, cx| ask_to_delete(id, window, cx));
        let delete = quiet("extension-delete", "extensions.delete", delete);
        let cells = [show, store, Some(delete)].into_iter().flatten();
        // Two in a line, and a line of its own for the odd one.
        let cells = cells.map(move |action| {
            div()
                .flex_grow(1.)
                .flex_basis(relative(0.5))
                .h(metrics::FORM_ROW)
                .border_b_1()
                .border_r_1()
                .border_color(line)
                .child(action)
        });
        div().flex().flex_wrap().children(cells)
    }
}

type Press = Box<dyn Fn(&mut Window, &mut App)>;

/// How many profiles have each extension.
pub fn uses(cx: &App) -> HashMap<ExtensionId, usize> {
    let store = Ui::global(cx).extensions.read(cx);
    let lists = Ui::global(cx).profiles.read(cx).lists();
    let mut uses = HashMap::new();
    for profile in lists.profiles.iter() {
        for id in profile.extensions.all(store.sets()) {
            *uses.entry(id).or_default() += 1;
        }
    }
    uses
}

pub fn ask_to_delete(id: ExtensionId, window: &mut Window, cx: &mut App) {
    let Some(card) = Ui::global(cx).extensions.read(cx).card(id) else {
        return;
    };
    let question = Question {
        title: i18n::text_with(
            "extensions.delete_title",
            "name",
            &words::name(card, cx),
            cx,
        ),
        text: i18n::text("extensions.delete_text", cx),
        yes: i18n::text("extensions.delete", cx),
    };
    let delete = move |_: &mut Window, cx: &mut App| {
        let request = ExtensionDelete {
            extension_ids: vec![id],
        };
        send(request, cx, |_, _, _| {});
    };
    confirm::ask(question, delete, window, cx);
}

impl Render for Details {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The extension may have been deleted while its panel was open.
        let Some(card) = self.store.read(cx).card(self.id).cloned() else {
            return div().into_any_element();
        };
        let t = tokens(cx);
        let id = self.id;
        let count = uses(cx).get(&id).copied().unwrap_or(0);
        let trouble = words::trouble_in_full(&card, cx);
        let about = card.description.about.in_language(i18n::locale(cx).code());
        let about = (!about.is_empty()).then(|| SharedString::from(about.to_owned()));
        let note = |text: SharedString, color| {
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
                    .id("extension-details")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(Self::head(&card, cx))
                    .children(Self::question(&card, cx))
                    .children(trouble.map(|text| note(text, t.signal.fg)))
                    .children(about.map(|text| note(text, t.text.secondary)))
                    .children(Self::rows(&card, count, cx))
                    .child(Self::buttons(&card, count, cx)),
            )
            .child(
                div()
                    .flex_none()
                    .h(metrics::PAGE_BAR)
                    .border_t_1()
                    .border_color(t.line.cell)
                    .child(
                        Action::new(
                            "extension-give",
                            i18n::text("extensions.give", cx),
                            ActionLook::Main,
                            move |window, cx| choice::give(Gift::Extension(id), window, cx),
                        )
                        .icon(Icon::Plus),
                    ),
            )
            .into_any_element()
    }
}
