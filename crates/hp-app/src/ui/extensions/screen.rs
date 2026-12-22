//! The page with the library: the search, the list and the panel on the right.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, ExternalPaths, FocusHandle,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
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
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::add::{Add, Added};
use super::choice::{self, Gift};
use super::details::{Details, ask_to_delete, uses};
use super::sets::Sets;
use super::store::{Changed, ExtensionsStore, Reading};
use super::words;
use crate::ui::actions::{EXTENSIONS, NewExtension};
use crate::ui::core_link::send;
use crate::ui::{Ui, i18n, window};

enum Panel {
    Details(Entity<Details>),
    Add,
    Sets(Entity<Sets>),
}

pub struct ExtensionsScreen {
    store: Entity<ExtensionsStore>,
    search: Entity<InputState>,
    rows: Vec<ExtensionId>,
    /// The row the keyboard is at.
    cursor: usize,
    list: FocusHandle,
    panel: Option<Panel>,
    add: Entity<Add>,
    _subscriptions: Vec<Subscription>,
}

impl ExtensionsScreen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).extensions.clone();
        let settings = Ui::global(cx).settings.clone();
        let profiles = Ui::global(cx).profiles.clone();
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text("proxies.search", cx)));
        let add = cx.new(|cx| Add::new(window, cx));
        let subscriptions = vec![
            cx.subscribe(&store, |this, _, _: &Changed, cx| this.choose_rows(cx)),
            cx.observe(&profiles, |_, _, cx| cx.notify()),
            cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.choose_rows(cx);
                }
            }),
            cx.subscribe_in(&add, window, |this, add, event: &Added, window, cx| {
                add.update(cx, |add, cx| add.clear(window, cx));
                // The next thing is to give it to somebody.
                this.show_details(event.0, cx);
            }),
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
            cursor: 0,
            list: cx.focus_handle().tab_stop(true),
            panel: None,
            add,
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
        self.cursor = self.cursor.min(self.rows.len().saturating_sub(1));
        cx.notify();
    }

    pub fn show_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel = Some(Panel::Add);
        self.add.update(cx, |add, cx| add.focus(window, cx));
        cx.notify();
    }

    pub fn show_sets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sets = cx.new(|cx| Sets::new(window, cx));
        sets.update(cx, |sets, cx| sets.focus(window, cx));
        self.panel = Some(Panel::Sets(sets));
        cx.notify();
    }

    pub fn show_details(&mut self, id: ExtensionId, cx: &mut Context<Self>) {
        self.panel = Some(Panel::Details(cx.new(|cx| Details::new(id, cx))));
        cx.notify();
    }

    fn close_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel = None;
        window.focus(&self.list, cx);
        cx.notify();
    }

    fn on_list_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let last = self.rows.len().saturating_sub(1);
        let chosen = self.rows.get(self.cursor).copied();
        match event.keystroke.key.as_str() {
            "down" => self.cursor = (self.cursor + 1).min(last),
            "up" => self.cursor = self.cursor.saturating_sub(1),
            "home" => self.cursor = 0,
            "end" => self.cursor = last,
            "enter" => {
                if let Some(id) = chosen {
                    self.show_details(id, cx);
                }
            }
            "delete" => {
                if let Some(id) = chosen {
                    ask_to_delete(id, window, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn page_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let this = cx.entity();
        let store = self.store.read(cx);
        let cell = || div().flex_none().border_l_1().border_color(t.line.cell);
        let is_empty = store.cards().is_empty();
        let label = if store.is_checking() {
            "extensions.checking"
        } else {
            "extensions.check"
        };
        let sets = this.clone();
        div()
            .flex()
            .flex_none()
            .h(metrics::PAGE_BAR)
            .border_b_1()
            .border_color(t.line.cell)
            .child(div().flex().flex_1().min_w_0().child(SearchField::new(
                &self.search,
                i18n::text("proxies.search", cx),
            )))
            .when(!is_empty, |bar| {
                bar.child(cell().child(Action::new(
                    "extension-sets-open",
                    i18n::text("extensions.sets.title", cx),
                    ActionLook::Quiet,
                    move |window, cx| sets.update(cx, |this, cx| this.show_sets(window, cx)),
                )))
                .child(cell().child(Action::new(
                    "extensions-check",
                    i18n::text(label, cx),
                    ActionLook::Quiet,
                    |_, cx| {
                        send(ExtensionCheckUpdates {}, cx, |updates, window, cx| {
                            let text = match updates {
                                // The list marks those that wait for a word.
                                ExtensionUpdates {
                                    updated: 0,
                                    waiting,
                                } if waiting > 0 => return,
                                ExtensionUpdates { updated: 0, .. } => {
                                    i18n::text("extensions.all_fresh", cx)
                                }
                                ExtensionUpdates { updated, .. } => {
                                    i18n::text_counted("extensions.brought", updated, cx)
                                }
                            };
                            toast::show(ToastKind::Info, text, None, window, cx);
                        });
                    },
                )))
            })
            .child(
                Action::new(
                    "add-extension",
                    i18n::text("extensions.add", cx),
                    ActionLook::Main,
                    move |window, cx| this.update(cx, |this, cx| this.show_add(window, cx)),
                )
                .icon(Icon::Plus),
            )
    }

    fn row(
        &self,
        ix: usize,
        card: &ExtensionCard,
        keyboard: bool,
        // In how many profiles it is, if there is room to tell.
        used: Option<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (id, this) = (card.id, cx.entity());
        let open = match &self.panel {
            Some(Panel::Details(details)) => details.read(cx).id == id,
            _ => false,
        };
        let state = RowState {
            open,
            under_cursor: keyboard && self.cursor == ix,
            ..RowState::default()
        };
        let show = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.cursor = ix;
                window.focus(&this.list, cx);
                this.show_details(id, cx);
            });
        };
        let (on_click, on_picture) = (show.clone(), show);
        let browser = words::browser(card.description.family);
        let detail = format!("{browser}, {}", card.description.version);
        let used = used.map(|count| words::used(count, cx));
        ListRow::new(
            id.to_string(),
            words::name(card, cx),
            words::picture(card, metrics::ICON, cx),
            state,
            move |_, window, cx| on_click(window, cx),
            move |_, window, cx| on_picture(window, cx),
        )
        .detail(detail)
        .trouble(words::trouble(card, cx))
        .when_some(used, |row, used| row.child(cell(used, cx)))
        .end(
            Icon::Plus,
            i18n::text("extensions.give_short", cx),
            move |window, cx| choice::give(Gift::Extension(id), window, cx),
        )
        .into_any_element()
    }

    /// Instead of a list without rows.
    fn nothing(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        match self.store.read(cx).reading() {
            // The answer takes a moment; a flash of words would only distract.
            Reading::First => return div().flex_1().into_any_element(),
            Reading::Failed(error) => {
                let store = self.store.clone();
                let title = i18n::text("extensions.failed", cx);
                return EmptyState::new(title, window::explain(error, cx))
                    .action(i18n::text("profiles.try_again", cx), move |_, cx| {
                        store.update(cx, ExtensionsStore::refresh);
                    })
                    .into_any_element();
            }
            Reading::Done => {}
        }
        if !self.store.read(cx).cards().is_empty() {
            return EmptyState::new(i18n::text("profiles.not_found", cx), "")
                .action(i18n::text("profiles.show_all", cx), move |window, cx| {
                    this.update(cx, |this, cx| {
                        this.search
                            .update(cx, |search, cx| search.set_value("", window, cx));
                        this.choose_rows(cx);
                    });
                })
                .into_any_element();
        }
        EmptyState::new(
            i18n::text("empty.extensions", cx),
            i18n::text("empty.extensions_hint", cx),
        )
        .action(i18n::text("extensions.add", cx), move |window, cx| {
            this.update(cx, |this, cx| this.show_add(window, cx));
        })
        .into_any_element()
    }

    fn list(&self, room: bool, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let keyboard = self.list.is_focused(window) && window.last_input_was_keyboard();
        let store = self.store.read(cx);
        let cards = self.rows.iter().filter_map(|id| store.card(*id).cloned());
        let cards: Vec<ExtensionCard> = cards.collect();
        let content = if cards.is_empty() {
            self.nothing(cx)
        } else {
            let uses = room.then(|| uses(cx));
            let used = |id| {
                uses.as_ref()
                    .map(|uses| uses.get(&id).copied().unwrap_or(0))
            };
            let rows = cards.iter().enumerate();
            let rows: Vec<_> = rows
                .map(|(ix, card)| self.row(ix, card, keyboard, used(card.id), cx))
                .collect();
            div()
                .id("extensions")
                .size_full()
                .overflow_y_scroll()
                .children(rows)
                .into_any_element()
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

fn cell(text: SharedString, cx: &App) -> impl IntoElement {
    div()
        .flex_none()
        .w(px(150.))
        .pr(px(16.))
        .text_role(TextRole::Body)
        .text_color(tokens(cx).text.secondary)
        .child(div().truncate().child(text))
}

impl Render for ExtensionsScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let width = window.viewport_size().width;
        let open = self.panel.is_some();
        // A panel that leaves the list too little room lies over it.
        let beside = open && width - metrics::SIDE_PANEL >= metrics::BESIDE_PANEL;
        let panel = self.panel.as_ref().map(|panel| {
            let content = match panel {
                Panel::Details(details) => details.clone().into_any_element(),
                Panel::Add => self.add.clone().into_any_element(),
                Panel::Sets(sets) => sets.clone().into_any_element(),
            };
            div()
                .flex()
                .flex_col()
                .flex_none()
                .h_full()
                .w(metrics::SIDE_PANEL)
                .bg(t.bg.cell)
                .border_l_1()
                .border_color(t.line.cell)
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        this.close_panel(window, cx);
                        cx.stop_propagation();
                    }
                }))
                .when(!beside, |this| {
                    this.absolute()
                        .top_0()
                        .right_0()
                        .occlude()
                        .border_color(t.text.primary)
                })
                .child(content)
        });
        div()
            .key_context(EXTENSIONS)
            .on_action(cx.listener(|this, _: &NewExtension, window, cx| this.show_add(window, cx)))
            // A package or a folder may be thrown anywhere on the page.
            .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| {
                if let Some(path) = files.paths().first() {
                    this.show_add(window, cx);
                    let source = path.display().to_string();
                    this.add.update(cx, |add, cx| add.add_from(source, cx));
                }
            }))
            .relative()
            .flex()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(self.page_bar(cx))
                    .child(self.list(!beside && width >= px(900.), window, cx)),
            )
            .children(panel)
    }
}
