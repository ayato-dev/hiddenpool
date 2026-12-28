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
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::form::{FormGroup, FormRow};
use hp_ui::components::menu::{Entries, MenuButton, MenuEntry};
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::components::{Callback, spoken};
use hp_ui::{Icon, metrics};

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
    /// How many profiles have it.
    used: usize,
    _changes: [Subscription; 2],
}

impl Details {
    pub fn new(id: ExtensionId, close: Callback, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).extensions.clone();
        let of_profiles = Ui::global(cx).profiles.clone();
        let mut this = Self {
            id,
            close,
            used: 0,
            _changes: [
                cx.subscribe(&store, |this, _, _: &Changed, cx| this.count(cx)),
                cx.subscribe(&of_profiles, |this, _, _: &profiles::Changed, cx| {
                    this.count(cx);
                }),
            ],
            store,
        };
        this.count(cx);
        this
    }

    fn count(&mut self, cx: &mut Context<Self>) {
        self.used = uses(cx).get(&self.id).copied().unwrap_or(0);
        cx.notify();
    }

    fn head(card: &ExtensionCard, cx: &App) -> impl IntoElement {
        let at = format::moment(card.updated_at, cx);
        let updated = i18n::text_with("extensions.updated", "at", &at, cx);
        let picture = words::picture(card.icon.as_deref(), metrics::FLAG_LARGE);
        card::subject(picture, words::name(card, cx), updated, cx)
    }

    /// A new version wants more than the person has agreed to.
    fn question(card: &ExtensionCard, cx: &App) -> Option<AnyElement> {
        let waiting = card.waiting.as_ref()?;
        let request = ExtensionAcceptUpdate {
            extension_id: card.id,
            version: Some(waiting.version.clone()),
        };
        let text = i18n::text_with("extensions.wants", "version", &waiting.version, cx);
        let wants = words::rights(&waiting.wants, cx);
        let agree = Action::new(
            "extension-agree",
            i18n::text("extensions.agree", cx),
            ActionLook::Main,
            move |_, cx| {
                send(request.clone(), cx, |_, window, cx| {
                    let text = i18n::text("extensions.agreed", cx);
                    toast::show(ToastKind::Info, text, None, window, cx);
                });
            },
        );
        let line = |text: SharedString| div().child(spoken(text));
        Some(
            card::alert(text, cx)
                .children(wants.into_iter().map(line))
                .child(div().flex().pt(px(12.)).child(agree.small()))
                .into_any_element(),
        )
    }

    /// What it is, and what it may do.
    fn about(card: &ExtensionCard, count: usize, cx: &App) -> Vec<FormGroup> {
        let row = |key: &str, value: SharedString| FormRow::told(i18n::text(key, cx), value);
        let is = FormGroup::new([
            row("profiles.browser", words::browser(card.description.family)),
            row(
                "extensions.version",
                card.description.version.clone().into(),
            ),
            row("extensions.origin", words::origin(card, cx)),
            row("section.profiles", words::used(count, cx)),
        ]);
        let rights = words::rights(&card.description.rights, cx).into_iter();
        let may = FormGroup::some(rights.map(FormRow::said));
        let may = may.map(|may| may.titled(i18n::text("extensions.may", cx)));
        std::iter::once(is).chain(may).collect()
    }

    /// What is seldom done with an extension.
    fn menu(card: &ExtensionCard, count: usize, cx: &App) -> Entries {
        let (id, name, page) = (card.id, words::name(card, cx), words::page(card, cx));
        Rc::new(move |cx| {
            let text = |key: &str| i18n::text(key, cx);
            let name = name.clone();
            let show = MenuEntry::item(text("proxies.show_profiles"), move |_, cx| {
                profiles::show_with("ext", &name, cx);
            });
            let mut entries = vec![show.icon(Icon::Users).enabled(count > 0)];
            entries.extend(page.clone().map(|(label, page)| {
                MenuEntry::item(label, move |_, cx| cx.open_url(&page)).icon(Icon::Site)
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
        let (id, count) = (self.id, self.used);
        let trouble = words::trouble_in_full(&card, cx);
        let about = card.description.about.in_language(i18n::locale(cx).code());
        let about = (!about.is_empty()).then(|| card::words(about.to_owned(), cx).flex_none());
        let notice = words::ready(&card, cx).and_then(|ready| words::notice(ready, cx));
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
                    .children(notice.map(|notice| card::hint(notice, cx)))
                    .children(Self::about(&card, count, cx)),
            )
            .child(
                card::foot(cx)
                    .child(more)
                    .child(give.icon(Icon::Plus).wide()),
            )
            .into_any_element()
    }
}
