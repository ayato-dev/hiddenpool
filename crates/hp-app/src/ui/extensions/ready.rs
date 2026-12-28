//! The window with ready extensions: one press puts one into the library, for every browser it is
//! made for (07 §5.1).

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle, Pixels, ScrollHandle,
    SharedString, Subscription, Window, div, px,
};
use hp_domain::catalogue::{Category, ReadyBuild, ReadyExtension};
use hp_domain::command::extensions::{ExtensionCatalogueAdd, ExtensionCatalogueAdded};
use hp_domain::error::CommandError;
use hp_ui::components::Callback;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::bare_button::BareButton;
use hp_ui::components::form::{self, FormGroup, FormRow};
use hp_ui::components::icon_button::IconButton;
use hp_ui::components::tile::Tile;
use hp_ui::{Icon, LogoPicture, Tone, metrics, tokens};

use super::store::{Changed, ExtensionsStore};
use super::words;
use crate::ui::card::Refused;
use crate::ui::{Ui, card, i18n, window};

/// Lives as long as the page: what was pressed goes on while its window is closed.
pub struct Ready {
    close: Callback,
    store: Entity<ExtensionsStore>,
    /// Those being added now, by what the list calls them.
    adding: HashSet<String>,
    /// Why one is not in the library, or not for every browser.
    problems: HashMap<String, SharedString>,
    /// The one the window tells more about, in place of the list.
    shown: Option<String>,
    /// Where the list has been left.
    scroll: ScrollHandle,
    /// Holds the keyboard when what it was at gives way to something else.
    focus: FocusHandle,
    _changes: Subscription,
}

impl EventEmitter<Refused> for Ready {}

fn sign(category: Category) -> (Icon, Tone) {
    match category {
        Category::Ads => (Icon::Shield, Tone::Rose),
        Category::Passwords => (Icon::Key, Tone::Sky),
        Category::Cookies => (Icon::Cookie, Tone::Peach),
        Category::Appearance => (Icon::Palette, Tone::Lilac),
        Category::Tools => (Icon::Wrench, Tone::Teal),
    }
}

fn title_of(category: Category, cx: &App) -> SharedString {
    i18n::text(&format!("extensions.ready.{}", category.as_str()), cx)
}

impl Ready {
    pub fn new(close: Callback, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).extensions.clone();
        Self {
            close,
            _changes: cx.subscribe(&store, |_, _, _: &Changed, cx| cx.notify()),
            store,
            adding: HashSet::new(),
            problems: HashMap::new(),
            shown: None,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
        }
    }

    /// Tells more about one of them; `None`: shows them all.
    pub fn show(&mut self, entry: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = entry;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn add(&mut self, entry: &str, cx: &mut Context<Self>) {
        let entry = entry.to_owned();
        if !self.adding.insert(entry.clone()) {
            return;
        }
        self.problems.remove(&entry);
        cx.notify();
        let request = ExtensionCatalogueAdd {
            entry: entry.clone(),
            families: Vec::new(),
        };
        let answer = Ui::global(cx).core.call(request);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let problem = cx.update(|cx| problem_of(&answer, cx));
            // It lives as long as the page.
            let heard = this.update(cx, |this, cx| {
                this.adding.remove(&entry);
                if let Some(problem) = &problem {
                    this.problems.insert(entry.clone(), problem.clone());
                    cx.emit(Refused(problem.clone()));
                }
                if let Ok(ExtensionCatalogueAdded { added, .. }) = answer {
                    this.store
                        .update(cx, |store, cx| store.learn_ready(&entry, added, cx));
                }
                cx.notify();
            });
            if let (Err(_), Some(problem)) = (heard, problem) {
                cx.update(|cx| window::tell_error(&problem, cx));
            }
        })
        .detach();
    }

    /// The button that adds it. It tells what has come of that as well.
    fn button(&self, entry: &ReadyExtension, look: ActionLook, cx: &Context<Self>) -> Action {
        let (this, id) = (cx.entity(), entry.id.clone());
        let is_added = entry.is_added();
        let label = if is_added {
            "extensions.ready.added"
        } else {
            "extensions.add_it"
        };
        let press = move |_: &mut Window, cx: &mut App| {
            // The row under it would open.
            cx.stop_propagation();
            this.update(cx, |this, cx| this.add(&id, cx));
        };
        let button = Action::new(
            format!("add-{}", entry.id),
            i18n::text(label, cx),
            look,
            press,
        );
        button
            .when(is_added, |button| button.icon(Icon::Check))
            .enabled(!is_added)
            .busy(self.adding.contains(&entry.id))
            .wide()
    }

    /// It may have come some other way since.
    fn problem(&self, entry: &ReadyExtension) -> Option<SharedString> {
        let problem = self.problems.get(&entry.id);
        problem.filter(|_| !entry.is_added()).cloned()
    }

    /// As its author has drawn it, once it is here.
    fn picture(&self, entry: &ReadyExtension, cx: &App) -> AnyElement {
        let known = entry.builds.iter().find_map(|build| build.extension_id);
        let store = self.store.read(cx);
        let icon = known.and_then(|id| store.card(id)?.icon.as_deref());
        if icon.is_some() {
            return words::picture(icon, metrics::TILE);
        }
        let (icon, tone) = sign(entry.category);
        Tile::new(icon, tone).into_any_element()
    }

    fn row(&self, entry: &ReadyExtension, cx: &Context<Self>) -> AnyElement {
        let (t, language) = (tokens(cx), i18n::locale(cx).code());
        let about = match self.problem(entry) {
            Some(problem) => card::subtitle(problem, cx).text_color(t.signal.fg),
            None => card::subtitle(entry.about.in_language(language).to_owned().into(), cx),
        };
        let logos = entry.builds.iter();
        let logos = logos.filter_map(|build| words::logo(build.family));
        let logos = logos.map(|logo| LogoPicture::new(logo, metrics::ICON_SMALL));
        let button = self.button(entry, ActionLook::Nested, cx).small();
        let (id, name) = (entry.id.clone(), entry.name.clone());
        let selector = SharedString::from(format!("ready-{id}"));
        let face = card::offer(self.picture(entry, cx), name.clone(), about, cx)
            .hover(|row| row.bg(t.bg.hover))
            .child(div().flex().flex_none().gap(px(6.)).children(logos))
            .child(div().flex().flex_none().w(BUTTON).child(button));
        let this = cx.entity();
        let press = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.show(Some(id.clone()), window, cx));
        };
        BareButton::new(selector, name, face, press)
            .round(metrics::RADIUS_ROW)
            .into_any_element()
    }

    fn part(&self, category: Category, cx: &Context<Self>) -> Option<AnyElement> {
        let entries = self.store.read(cx).ready().iter();
        let entries = entries.filter(|entry| entry.category == category);
        let rows: Vec<_> = entries.map(|entry| self.row(entry, cx)).collect();
        let rows = (!rows.is_empty()).then(|| {
            let lines = div().flex().flex_col().gap(metrics::LINE_SPACE);
            lines.children(rows)
        });
        let part = div().flex().flex_none().flex_col();
        let part = part.child(form::heading(title_of(category, cx), cx));
        rows.map(|rows| part.child(rows).into_any_element())
    }

    /// What is seldom asked about one of them.
    fn details(&self, entry: &ReadyExtension, cx: &Context<Self>) -> Div {
        let language = i18n::locale(cx).code();
        let back = IconButton::new("ready-return", Icon::Back, i18n::text("card.back", cx), {
            let this = cx.entity();
            move |window, cx| this.update(cx, |this, cx| this.show(None, window, cx))
        });
        let category = title_of(entry.category, cx);
        let head = card::subject(back.small(), entry.name.clone(), category, cx);
        let source = |build: &ReadyBuild| {
            let source = match &build.version {
                Some(version) => version.clone().into(),
                None => words::store(build.family),
            };
            FormRow::told(words::browser(build.family), source)
        };
        let license = i18n::text("settings.license.title", cx);
        let license = FormRow::told(license, entry.license.clone());
        let rows = entry.builds.iter().map(source).chain([license]);
        let about = entry.about.in_language(language).to_owned();
        let notice = words::notice(entry, cx).map(|notice| card::hint(notice, cx));
        let problem = self.problem(entry);
        let home = entry.home.clone();
        let label = i18n::text("extensions.home", cx);
        let home = Action::new("ready-home", label, ActionLook::Quiet, move |_, cx| {
            cx.open_url(&home);
        });
        div()
            .child(card::head(head, Rc::clone(&self.close), cx))
            .child(
                card::body("ready-details")
                    .children(problem.map(|problem| card::alert(problem, cx)))
                    .child(card::words(about, cx).flex_none())
                    .children(notice)
                    .child(FormGroup::new(rows)),
            )
            .child(
                card::foot(cx)
                    .child(home.icon(Icon::Site))
                    .child(self.button(entry, ActionLook::Main, cx)),
            )
    }

    fn list(&self, cx: &Context<Self>) -> Div {
        let parts = Category::ALL.into_iter();
        let parts = parts.filter_map(|category| self.part(category, cx));
        let title = card::title(i18n::text("extensions.ready.title", cx));
        div()
            .child(card::head(title, Rc::clone(&self.close), cx))
            .child(
                card::body("ready-extensions")
                    .track_scroll(&self.scroll)
                    .children(parts),
            )
            .child(card::end(cx))
    }

    /// One at work and one that has failed, for pictures.
    #[cfg(feature = "test-support")]
    pub fn pretend(&mut self, cx: &mut Context<Self>) {
        self.adding.insert("sponsorblock".to_owned());
        let problem = i18n::text("refusals.extension_network", cx);
        self.problems.insert("clearurls".to_owned(), problem);
        cx.notify();
    }
}

/// As wide in every row, whatever is written on it.
const BUTTON: Pixels = px(140.);

/// What went wrong, with the browser that has to do without it when the other one has it.
fn problem_of(
    answer: &Result<ExtensionCatalogueAdded, CommandError>,
    cx: &App,
) -> Option<SharedString> {
    let refused = match answer {
        Ok(done) => &done.refused,
        Err(error) => return Some(window::explain(error, cx)),
    };
    let lines = refused.iter().map(|refused| {
        let problem = window::explain(&refused.error, cx);
        let browser = words::browser(refused.family);
        i18n::locale(cx).fill(
            "proxies.file.at",
            &[("name", &*browser), ("problem", &*problem)],
        )
    });
    let lines: Vec<String> = lines.collect();
    (!lines.is_empty()).then(|| lines.join("\n").into())
}

impl Render for Ready {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.shown.as_ref();
        let entry = shown.and_then(|id| self.store.read(cx).ready_one(id).cloned());
        let page = match entry {
            Some(entry) => self.details(&entry, cx),
            None => self.list(cx),
        };
        let page = page.flex().flex_col().flex_1().min_h_0();
        page.track_focus(&self.focus)
    }
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use gpui_kit::{Modifiers, TestAppContext};
    use hp_domain::extension::Family;

    use super::*;
    use crate::ui::section::Section;
    use crate::ui::testing::Page;

    fn ready(page: &mut Page) -> Entity<Ready> {
        page.go_to(Section::Extensions);
        let shell = page.shell();
        let screen = page
            .window
            .update(|_, cx| shell.read(cx).extensions().clone());
        page.click("ready-open");
        page.window.update(|_, cx| screen.read(cx).ready().clone())
    }

    #[gpui_kit::test]
    fn one_that_did_not_come_says_why_and_can_be_pressed_again(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        let ready = ready(&mut page);
        for _ in 0..2 {
            page.click("add-ublock-origin");
            page.window.update(|_, cx| {
                let ready = ready.read(cx);
                assert!(ready.adding.is_empty());
                let problem = i18n::text("refusals.extension_network", cx);
                assert_eq!(ready.problems.get("ublock-origin"), Some(&problem));
                // The press was for the button, not for the row under it.
                assert_eq!(ready.shown, None);
            });
        }
    }

    #[gpui_kit::test]
    fn one_that_did_not_come_is_told_of_when_the_window_is_closed(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        ready(&mut page);
        let add = page.bounds("add-ublock-origin").center();
        page.window.simulate_click(add, Modifiers::default());
        page.press("escape");
        assert_eq!(page.toasts(), 1);
    }

    #[gpui_kit::test]
    fn a_press_on_a_row_tells_more_about_it(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        ready(&mut page);
        assert!(page.window.debug_bounds("ready-home").is_none());
        page.click("ready-ublock-origin");
        assert!(page.window.debug_bounds("ready-home").is_some());
        page.click("ready-return");
        assert!(page.window.debug_bounds("ready-home").is_none());
        // What was pressed is gone, and the keyboard is still in the window.
        page.click("ready-ublock-origin");
        page.press("escape");
        assert!(page.window.debug_bounds("ready-home").is_none());
        assert!(page.window.debug_bounds("ready-ublock-origin").is_none());
    }

    #[gpui_kit::test]
    fn one_is_added_when_every_browser_has_it(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        page.go_to(Section::Extensions);
        page.window.update(|_, cx| {
            let store = Ui::global(cx).extensions.clone();
            store.update(cx, |store, cx| {
                store.pretend(cx);
                let mut cards = store.cards().to_vec();
                cards.sort_by_key(|card| card.description.family == Family::Firefox);
                cards.dedup_by_key(|card| card.description.family);
                for (is_added, card) in [false, true].into_iter().zip(cards) {
                    store.learn_ready("dark-reader", vec![card], cx);
                    let entry = store.ready_one("dark-reader").unwrap();
                    assert_eq!(entry.is_added(), is_added);
                }
            });
        });
    }
}
