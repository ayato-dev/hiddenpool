//! The window about one extension: what it may do, and who has it (07 §5.1).

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Window, div, px,
};
use hp_domain::ExtensionId;
use hp_domain::command::extensions::{ExtensionAcceptUpdate, ExtensionDelete};
use hp_domain::extension::ExtensionCard;
use hp_ui::components::Callback;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::form::FormRow;
use hp_ui::components::menu::{Entries, MenuButton, MenuEntry};
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::choice::{self, Gift};
use super::store::{Changed, ExtensionsStore};
use super::words;
use crate::ui::card;
use crate::ui::confirm::{self, Question};
use crate::ui::core_link::send;
use crate::ui::{Ui, format, i18n, profiles};

pub struct Details {
    pub id: ExtensionId,
    close: Callback,
    store: Entity<ExtensionsStore>,
    _changes: [Subscription; 2],
}

impl Details {
    pub fn new(id: ExtensionId, close: Callback, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).extensions.clone();
        let profiles = Ui::global(cx).profiles.clone();
        Self {
            id,
            close,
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
            .items_center()
            .gap(px(16.))
            .child(words::picture(card, metrics::FLAG_LARGE))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(card::title(words::name(card, cx)).line_clamp(2))
                    .child(
                        div()
                            .pt(px(4.))
                            .text_role(TextRole::Small)
                            .text_color(t.text.tertiary)
                            .child(updated),
                    ),
            )
    }

    /// A new version wants more than the person has agreed to.
    fn question(card: &ExtensionCard, cx: &App) -> Option<AnyElement> {
        let waiting = card.waiting.as_ref()?;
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
            card::alert(text, cx)
                .children(wants.into_iter().map(line))
                .child(div().flex().pt(px(12.)).child(agree.small()))
                .into_any_element(),
        )
    }

    fn rows(card: &ExtensionCard, count: usize, cx: &App) -> Vec<AnyElement> {
        let row = |key: &str, value: SharedString| {
            FormRow::told(i18n::text(key, cx), value).into_any_element()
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
                .px(px(14.))
                .py(px(12.))
                .text_role(TextRole::Body)
                .children(lines);
            let row = FormRow::new(i18n::text("extensions.may", cx));
            rows.push(row.child(lines).into_any_element());
        }
        rows
    }

    /// What is seldom done with an extension.
    fn menu(card: &ExtensionCard, count: usize, cx: &App) -> Entries {
        let (id, name, page) = (card.id, words::name(card, cx), words::page(card));
        Rc::new(move |cx| {
            let text = |key: &str| i18n::text(key, cx);
            let name = name.clone();
            let show = MenuEntry::item(text("proxies.show_profiles"), move |_, cx| {
                profiles::show_with("ext", &name, cx);
            });
            let mut entries = vec![show.icon(Icon::Users).enabled(count > 0)];
            entries.extend(page.clone().map(|page| {
                MenuEntry::item(text("extensions.in_store"), move |_, cx| cx.open_url(&page))
                    .icon(Icon::Site)
            }));
            entries.push(MenuEntry::separator());
            let delete = MenuEntry::item(text("extensions.delete"), move |window, cx| {
                ask_to_delete(id, window, cx);
            });
            entries.push(delete.icon(Icon::Bin).danger());
            entries
        })
    }
}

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
        // The extension may have been deleted while its window was open.
        let Some(card) = self.store.read(cx).card(self.id).cloned() else {
            return div().into_any_element();
        };
        let id = self.id;
        let count = uses(cx).get(&id).copied().unwrap_or(0);
        let trouble = words::trouble_in_full(&card, cx);
        let about = card.description.about.in_language(i18n::locale(cx).code());
        let about = (!about.is_empty()).then(|| card::words(about.to_owned(), cx).pb(px(8.)));
        let more = MenuButton::icon(
            "extension-more",
            i18n::text("card.more", cx),
            Icon::More,
            Self::menu(&card, count, cx),
        );
        let label = i18n::text("extensions.give", cx);
        let give = Action::new(
            "extension-give",
            label,
            ActionLook::Main,
            move |window, cx| {
                choice::give(Gift::Extension(id), window, cx);
            },
        );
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
                card::body("extension-details")
                    .children(Self::question(&card, cx))
                    .children(trouble.map(|text| card::alert(text, cx)))
                    .children(about)
                    .children(Self::rows(&card, count, cx)),
            )
            .child(card::foot().child(more).child(give.icon(Icon::Plus).wide()))
            .into_any_element()
    }
}
