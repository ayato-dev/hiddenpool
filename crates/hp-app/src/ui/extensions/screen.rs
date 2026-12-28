//! The page with the library: the search, the list and the window about one extension.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Pixels, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px, uniform_list,
};
use hp_domain::ExtensionId;
use hp_domain::command::extensions::{ExtensionCheckUpdates, ExtensionUpdates};
use hp_domain::extension::ExtensionCard;
use hp_domain::text::search_key;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::empty_state::EmptyState;
use hp_ui::components::list_row::{ListRow, RowState};
use hp_ui::components::search_field::SearchField;
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{Icon, LogoPicture, TextRole, metrics};

use super::add::{Add, Added};
use super::choice::{self, Gift};
use super::details::{Details, ask_to_delete, uses};
use super::ready::Ready;
use super::sets::Sets;
use super::store::{Changed, ExtensionsStore};
use super::words;
use crate::ui::actions::{EXTENSIONS, NewExtension, is_delete};
use crate::ui::card::{OpensCards, card};
use crate::ui::core_link::send;
use crate::ui::list_page::{Cursor, Widths, has_keyboard, island, widest};
use crate::ui::page_head::page_head;
use crate::ui::section::Section;
use crate::ui::{Ui, i18n, profiles};

pub enum Opened {
    Details(Entity<Details>),
    Add,
    Ready,
    Sets(Entity<Sets>),
}

pub struct ExtensionsScreen {
    store: Entity<ExtensionsStore>,
    search: Entity<InputState>,
    rows: Vec<ExtensionId>,
    /// How many profiles have each extension.
    uses: HashMap<ExtensionId, usize>,
    /// How wide it is to tell that.
    width: Widths<Pixels>,
    cursor: Cursor,
    list: FocusHandle,
    opened: Option<Opened>,
    add: Entity<Add>,
    ready: Entity<Ready>,
    _subscriptions: Vec<Subscription>,
}

impl OpensCards for ExtensionsScreen {
    type Card = Opened;

    fn opened(&mut self) -> (&mut Option<Opened>, &FocusHandle) {
        (&mut self.opened, &self.list)
    }
}

impl ExtensionsScreen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).extensions.clone();
        let settings = Ui::global(cx).settings.clone();
        let of_profiles = Ui::global(cx).profiles.clone();
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text("proxies.search", cx)));
        let close = Self::closer(cx);
        let add = cx.new(|cx| Add::new(Rc::clone(&close), window, cx));
        let ready = cx.new(|cx| Ready::new(close, cx));
        let subscriptions = vec![
            cx.subscribe(&store, |this, _, _: &Changed, cx| {
                this.count_uses(cx);
                this.close_after_one_that_is_gone(cx);
                this.choose_rows(cx);
            }),
            cx.subscribe(&of_profiles, |this, _, _: &profiles::Changed, cx| {
                this.count_uses(cx);
            }),
            cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.choose_rows(cx);
                }
            }),
            cx.subscribe_in(&add, window, |this, _, event: &Added, window, cx| {
                // The person may have gone on to another window meanwhile.
                if !matches!(this.opened, Some(Opened::Add)) {
                    return;
                }
                match event.0[..] {
                    // The next thing is to give it to somebody.
                    [id] => this.show_details(id, cx),
                    _ => this.close_card(window, cx),
                }
            }),
            Self::hears_refusals(&add, |open| matches!(open, Opened::Add), cx),
            Self::hears_refusals(&ready, |open| matches!(open, Opened::Ready), cx),
            cx.observe_in(&settings, window, |this, _, window, cx| {
                // The language may have changed, and the field keeps its own copy of the text.
                let placeholder = i18n::text("proxies.search", cx);
                this.search.update(cx, |search, cx| {
                    search.set_placeholder(placeholder, window, cx);
                });
                this.choose_rows(cx);
            }),
        ];
        let mut screen = Self {
            store,
            search,
            rows: Vec::new(),
            uses: uses(cx),
            width: Widths::default(),
            cursor: Cursor::default(),
            list: cx.focus_handle().tab_stop(true),
            opened: None,
            add,
            ready,
            _subscriptions: subscriptions,
        };
        screen.choose_rows(cx);
        screen
    }

    /// Where the keyboard is at home on this page.
    pub fn home(&self) -> &FocusHandle {
        &self.list
    }

    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |search, cx| search.focus(window, cx));
    }

    fn count_uses(&mut self, cx: &mut Context<Self>) {
        self.uses = uses(cx);
        self.width.forget();
        cx.notify();
    }

    fn choose_rows(&mut self, cx: &mut Context<Self>) {
        let wanted = search_key(&self.search.read(cx).value());
        let store = self.store.read(cx);
        let fits = |card: &&ExtensionCard| {
            let description = &card.description;
            let names = std::iter::once(&description.name.first);
            let mut names = names.chain(description.name.others.values());
            names.any(|name| search_key(name).contains(&*wanted))
                || description.browser_id.contains(&*wanted)
        };
        self.rows = store
            .cards()
            .iter()
            .filter(fits)
            .map(|card| card.id)
            .collect();
        self.cursor.stay_within(self.rows.len());
        cx.notify();
    }

    pub fn show_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.opened = Some(Opened::Add);
        self.add.update(cx, |add, cx| add.focus(window, cx));
        cx.notify();
    }

    pub fn show_ready(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.opened = Some(Opened::Ready);
        self.ready
            .update(cx, |ready, cx| ready.show(None, window, cx));
        cx.notify();
    }

    /// Ready extensions in all states, or one of them, for pictures.
    #[cfg(feature = "test-support")]
    pub fn pretend_ready(
        &mut self,
        entry: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_ready(window, cx);
        self.ready.update(cx, |ready, cx| {
            ready.pretend(cx);
            ready.show(entry.map(str::to_owned), window, cx);
        });
    }

    /// Adds the extensions in these files and folders.
    pub fn take(&mut self, sources: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.show_add(window, cx);
        self.add
            .update(cx, |add, cx| add.add_from(sources, window, cx));
    }

    pub fn show_sets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let close = Self::closer(cx);
        let sets = cx.new(|cx| Sets::new(close, window, cx));
        sets.update(cx, |sets, cx| sets.focus(window, cx));
        self.opened = Some(Opened::Sets(sets));
        cx.notify();
    }

    pub fn show_details(&mut self, id: ExtensionId, cx: &mut Context<Self>) {
        let close = Self::closer(cx);
        self.opened = Some(Opened::Details(cx.new(|cx| Details::new(id, close, cx))));
        cx.notify();
    }

    /// An extension that has been deleted leaves no empty window behind.
    fn close_after_one_that_is_gone(&mut self, cx: &App) {
        let is_gone = |id| self.store.read(cx).card(id).is_none();
        if self.open_extension(cx).is_some_and(is_gone) {
            self.opened = None;
        }
    }

    fn open_extension(&self, cx: &App) -> Option<ExtensionId> {
        match &self.opened {
            Some(Opened::Details(details)) => Some(details.read(cx).id),
            _ => None,
        }
    }

    fn on_list_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The button in the place of the rows has keys of its own.
        if !self.list.is_focused(window) {
            return;
        }
        let chosen = self.rows.get(self.cursor.row).copied();
        match event.keystroke.key.as_str() {
            "enter" => {
                if let Some(id) = chosen {
                    self.show_details(id, cx);
                }
            }
            key if is_delete(key) => {
                if let Some(id) = chosen {
                    ask_to_delete(id, window, cx);
                }
            }
            key => {
                if !self.cursor.follow(key, self.rows.len()) {
                    return;
                }
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    #[cfg(all(test, feature = "test-support"))]
    pub fn ready(&self) -> &Entity<Ready> {
        &self.ready
    }

    /// How many extensions there are, and the buttons for a new one.
    fn head(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let count = self.store.read(cx).cards().len();
        let about = (count > 0).then(|| i18n::text_counted("extensions.count", count, cx));
        let add = i18n::text("extensions.add", cx);
        let add = Action::new("add-extension", add, ActionLook::Main, move |window, cx| {
            this.update(cx, |this, cx| this.show_add(window, cx));
        });
        // The page is about extensions already, and a small window has no room for more words.
        let (this, title) = (cx.entity(), i18n::text("extensions.ready.short", cx));
        let ready = Action::new(
            "ready-open",
            title,
            ActionLook::Raised,
            move |window, cx| {
                this.update(cx, |this, cx| this.show_ready(window, cx));
            },
        );
        page_head(Section::Extensions, about, cx)
            .child(ready.icon(Icon::Grid))
            .child(add.icon(Icon::Plus))
    }

    fn finder(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let sets = cx.entity();
        let look = ActionLook::Raised;
        let title = i18n::text("extensions.sets.title", cx);
        let sets = Action::new("extension-sets-open", title, look, move |window, cx| {
            sets.update(cx, |this, cx| this.show_sets(window, cx));
        });
        let check = i18n::text("extensions.check", cx);
        let check = Action::new("extensions-check", check, look, check_all);
        let check = check.busy(self.store.read(cx).is_checking());
        let name = i18n::text("proxies.search", cx);
        div()
            .flex()
            .flex_none()
            .gap(metrics::GAP)
            .child(SearchField::new(&self.search, name))
            .child(sets.icon(Icon::Folder))
            .child(check.icon(Icon::Download))
    }

    fn row(
        &self,
        ix: usize,
        card: &ExtensionCard,
        state: RowState,
        // How wide it is to tell in how many profiles it is, if there is room for that.
        used: Option<Pixels>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (id, this) = (card.id, cx.entity());
        let show = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.cursor.row = ix;
                window.focus(&this.list, cx);
                this.show_details(id, cx);
            });
        };
        let (on_click, on_picture) = (show.clone(), show);
        let logo = words::logo(card.description.family);
        let detail = card.description.version.clone();
        ListRow::new(
            id.to_string(),
            words::name(card, cx),
            words::picture(card.icon.as_deref(), metrics::TILE),
            state,
            move |_, window, cx| on_click(window, cx),
            move |_, window, cx| on_picture(window, cx),
        )
        .detail(detail)
        .trouble(words::trouble(card, cx))
        .when_some(logo, |row, logo| {
            let browser = words::browser(card.description.family);
            row.mark(LogoPicture::new(logo, metrics::ICON_SMALL), browser)
        })
        .when_some(used, |row, width| {
            row.told(width, used_by(&self.uses, id, cx))
        })
        .end(
            Icon::Plus,
            i18n::text("extensions.give_short", cx),
            move |window, cx| choice::give(Gift::Extension(id), window, cx),
        )
        .into_any_element()
    }

    /// Instead of a list without rows.
    fn nothing(&self, cx: &mut Context<Self>) -> AnyElement {
        let (this, store) = (cx.entity(), self.store.clone());
        let again = move |cx: &mut App| store.update(cx, ExtensionsStore::refresh);
        let reading = self.store.read(cx).reading();
        if let Some(instead) = reading.instead("extensions.failed", again, cx) {
            return instead;
        }
        if !self.store.read(cx).cards().is_empty() {
            return EmptyState::new(i18n::text("profiles.not_found", cx), "")
                .action(
                    Icon::Undo,
                    i18n::text("profiles.show_all", cx),
                    move |window, cx| {
                        this.update(cx, |this, cx| {
                            this.search
                                .update(cx, |search, cx| search.set_value("", window, cx));
                            this.choose_rows(cx);
                        });
                    },
                )
                .into_any_element();
        }
        let ready = this.clone();
        EmptyState::new(
            i18n::text("empty.extensions", cx),
            i18n::text("empty.extensions_hint", cx),
        )
        .action(
            Icon::Plus,
            i18n::text("extensions.add", cx),
            move |window, cx| {
                this.update(cx, |this, cx| this.show_add(window, cx));
            },
        )
        .or(
            Icon::Grid,
            i18n::text("extensions.ready.title", cx),
            move |window, cx| {
                ready.update(cx, |this, cx| this.show_ready(window, cx));
            },
        )
        .into_any_element()
    }

    fn width_of_uses(&mut self, window: &Window, cx: &App) -> Pixels {
        let (cards, uses) = (self.store.read(cx).cards().iter(), &self.uses);
        self.width.get(cx, || {
            let told = cards.map(|card| used_by(uses, card.id, cx));
            widest(TextRole::Body, told, window)
        })
    }

    /// `used`: how wide it is to tell in how many profiles an extension is, if there is room.
    fn rows(&self, used: Option<Pixels>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        uniform_list(
            "extensions",
            self.rows.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                let open = this.open_extension(cx);
                let keyboard = has_keyboard(&this.list, window);
                let store = this.store.read(cx);
                let ids = range.filter_map(|ix| Some((ix, *this.rows.get(ix)?)));
                let cards = ids.filter_map(|(ix, id)| Some((ix, store.card(id)?.clone())));
                let cards: Vec<(usize, ExtensionCard)> = cards.collect();
                cards
                    .into_iter()
                    .map(|(ix, card)| {
                        let state = RowState {
                            open: open == Some(card.id),
                            under_cursor: keyboard && this.cursor.row == ix,
                            ..RowState::default()
                        };
                        this.row(ix, &card, state, used, cx)
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.cursor.scroll)
        .size_full()
    }

    fn list(&self, used: Option<Pixels>, cx: &mut Context<Self>) -> impl IntoElement {
        let content = if self.rows.is_empty() {
            self.nothing(cx)
        } else {
            let rows = self.rows(used, cx);
            island(cx).child(rows).into_any_element()
        };
        div()
            .id("extension-list")
            .track_focus(&self.list)
            .role(Role::ListBox)
            .aria_label(i18n::text("section.extensions", cx))
            .on_key_down(cx.listener(Self::on_list_key))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(content)
    }
}

/// In how many profiles the extension is.
fn used_by(uses: &HashMap<ExtensionId, usize>, id: ExtensionId, cx: &App) -> SharedString {
    words::used(uses.get(&id).copied().unwrap_or(0), cx)
}

/// Looks for newer versions of everything and says what has come of it.
fn check_all(_: &mut Window, cx: &mut App) {
    send(ExtensionCheckUpdates {}, cx, |updates, window, cx| {
        let text = match updates {
            // The list marks those that wait for a word.
            ExtensionUpdates {
                updated: 0,
                waiting,
            } if waiting > 0 => return,
            ExtensionUpdates { updated: 0, .. } => i18n::text("extensions.all_fresh", cx),
            ExtensionUpdates { updated, .. } => {
                i18n::text_counted("extensions.brought", updated, cx)
            }
        };
        toast::show(ToastKind::Info, text, None, window, cx);
    });
}

impl Render for ExtensionsScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let room = window.viewport_size().width >= px(1080.);
        let used = room.then(|| self.width_of_uses(window, cx));
        let opened = self.opened.as_ref().map(|opened| {
            let (id, name, content) = match opened {
                Opened::Details(details) => {
                    let name = i18n::text("section.extensions", cx);
                    ("extension-card", name, details.clone().into_any_element())
                }
                Opened::Add => {
                    let name = i18n::text("extensions.add", cx);
                    (
                        "add-extension-card",
                        name,
                        self.add.clone().into_any_element(),
                    )
                }
                Opened::Ready => {
                    let name = i18n::text("extensions.ready.title", cx);
                    let ready = self.ready.clone().into_any_element();
                    return card("ready-card", name, ready, Self::closer(cx)).wide();
                }
                Opened::Sets(sets) => {
                    let name = i18n::text("extensions.sets.title", cx);
                    ("extension-sets-card", name, sets.clone().into_any_element())
                }
            };
            card(id, name, content, Self::closer(cx))
        });
        let has_extensions = !self.store.read(cx).cards().is_empty();
        div()
            .key_context(EXTENSIONS)
            .on_action(cx.listener(|this, _: &NewExtension, window, cx| this.show_add(window, cx)))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(metrics::GAP)
            .child(self.head(cx))
            .children(has_extensions.then(|| self.finder(cx)))
            .child(self.list(used, cx))
            .children(opened)
    }
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use gpui_kit::TestAppContext;

    use super::*;
    use crate::ui::testing::Page;

    #[gpui_kit::test]
    fn the_row_of_the_keyboard_stays_on_the_screen(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        page.go_to(Section::Extensions);
        let shell = page.shell();
        let screen = page.window.update(|_, cx| {
            let store = Ui::global(cx).extensions.clone();
            store.update(cx, |store, cx| {
                store.pretend(cx);
                let copies = (0..40).flat_map(|_| store.cards().to_vec());
                let copy = |card| ExtensionCard {
                    id: ExtensionId::new(),
                    ..card
                };
                store.learn(copies.map(copy).collect(), cx);
            });
            shell.read(cx).extensions().clone()
        });
        page.window.run_until_parked();
        let above = |page: &mut Page, key| {
            page.key(key);
            page.window.run_until_parked();
            let scroll = page
                .window
                .update(|_, cx| screen.read(cx).cursor.scroll.clone());
            -scroll.0.borrow().base_handle.offset().y
        };
        assert_eq!(above(&mut page, "down"), px(0.));
        assert!(above(&mut page, "end") > metrics::ROW * 100.);
        assert_eq!(above(&mut page, "home"), px(0.));
    }
}
