//! The page with the proxies: the search, the list, the bar of the chosen ones and the window
//! about one of them.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, ClipboardItem, Context, Entity, ExternalPaths,
    FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels,
    Render, Role, ScrollStrategy, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, UniformListScrollHandle, Window, div, px, relative, uniform_list,
};
use hp_domain::RouteId;
use hp_domain::command::routes::{
    RouteCheck, RouteCreate, RouteDelete, RouteLink, RouteUpdate, VaultReset,
};
use hp_domain::geo::GeoBaseState;
use hp_domain::profile::RouteName;
use hp_domain::route::{Password, RouteCard, Way};
use hp_domain::text::search_key;
use hp_ui::components::Callback;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::banner::Banner;
use hp_ui::components::empty_state::EmptyState;
use hp_ui::components::list_row::{ListRow, RowState};
use hp_ui::components::menu::{MenuButton, context_menu};
use hp_ui::components::search_field::SearchField;
use hp_ui::components::tile::Tile;
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{Flag, Icon, TextRole, TextStyled as _, Tone, metrics, tokens};

use super::add::{Add, Added};
use super::details::Details;
use super::store::{Changed, ProxiesStore};
use super::subscriptions::Subscriptions;
use super::{entries, words};
use crate::ui::actions::{
    CheckProxies, ChooseAll, DeleteProxies, NewProxy, PROXIES, PROXY_LIST, RenameProxy,
};
use crate::ui::card::card;
use crate::ui::confirm::{self, Question};
use crate::ui::core_link::send;
use crate::ui::list_page::{chosen_bar, island, widest};
use crate::ui::page_head::page_head;
use crate::ui::section::Section;
use crate::ui::selection::{Selection, Step};
use crate::ui::{Ui, i18n, profiles};

/// Whom the license of the base wants to be named wherever a place is shown.
const PLACES_BY: (&str, &str) = ("IP Geolocation by DB-IP", "https://db-ip.com");

/// Something to do with proxies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    Open,
    Check,
    ShowProfiles,
    /// `whole`: with the login and the password.
    CopyLink {
        whole: bool,
    },
    DropPassword,
    MakeChain,
    Delete,
}

enum Opened {
    Details(Entity<Details>),
    Add,
    Subscriptions(Entity<Subscriptions>),
}

/// The widths of the values in a row.
#[derive(Clone, Copy)]
struct Widths {
    kind: Pixels,
    /// `None`: there is no room for it.
    used: Option<Pixels>,
}

pub struct ProxiesScreen {
    store: Entity<ProxiesStore>,
    search: Entity<InputState>,
    rows: Vec<RouteId>,
    selection: Selection<RouteId>,
    list: FocusHandle,
    scroll: UniformListScrollHandle,
    /// A new proxy to bring into sight as soon as its row is there.
    awaited: Option<RouteId>,
    opened: Option<Opened>,
    /// Keeps what was pasted while its window is closed.
    add: Entity<Add>,
    _subscriptions: Vec<Subscription>,
}

impl ProxiesScreen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).proxies.clone();
        let settings = Ui::global(cx).settings.clone();
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text("proxies.search", cx)));
        let close = closer(cx);
        let add = cx.new(|cx| Add::new(close, window, cx));
        let subscriptions = vec![
            cx.subscribe(&store, |this, _, _: &Changed, cx| {
                this.close_after_one_that_is_gone(cx);
                this.choose_rows(cx);
            }),
            cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.choose_rows(cx);
                }
            }),
            cx.subscribe_in(&add, window, |this, _, event: &Added, window, cx| {
                // The person may have gone on to another window meanwhile.
                let is_open = matches!(this.opened, Some(Opened::Add));
                let new = match event {
                    Added::Proxies(new) => new,
                    Added::Subscription => {
                        if is_open {
                            this.show_subscriptions(cx);
                        }
                        return;
                    }
                };
                this.awaited = new.first().copied();
                if is_open {
                    this.close_card(window, cx);
                }
                // What a proxy is good for is known only after a check.
                let request = RouteCheck {
                    route_ids: new.clone(),
                };
                send(request, cx, |_, _, _| {});
                let text = i18n::text_counted("proxies.added", new.len(), cx);
                toast::show(ToastKind::Info, text, None, window, cx);
            }),
            cx.observe_in(&settings, window, |this, _, window, cx| {
                // The language may have changed, and the field keeps its own copy of the text.
                let placeholder = i18n::text("proxies.search", cx);
                this.search.update(cx, |search, cx| {
                    search.set_placeholder(placeholder, window, cx);
                });
                cx.notify();
            }),
        ];
        let mut screen = Self {
            store,
            search,
            rows: Vec::new(),
            selection: Selection::default(),
            list: cx.focus_handle().tab_stop(true),
            scroll: UniformListScrollHandle::new(),
            awaited: None,
            opened: None,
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

    #[cfg(all(test, feature = "test-support"))]
    pub fn shown(&self, cx: &App) -> Vec<String> {
        let store = self.store.read(cx);
        let cards = self.rows.iter().filter_map(|id| store.card(*id));
        cards.map(|card| card.name.to_string()).collect()
    }

    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |search, cx| search.focus(window, cx));
    }

    fn end_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |search, cx| search.set_value("", window, cx));
        self.choose_rows(cx);
        window.focus(&self.list, cx);
    }

    /// Every word of the search has to be somewhere in what is known of a proxy.
    fn choose_rows(&mut self, cx: &mut Context<Self>) {
        let query = search_key(&self.search.read(cx).value());
        let asked: Vec<&str> = query.split_whitespace().collect();
        let fits = |card: &RouteCard| {
            if asked.is_empty() {
                return true;
            }
            let known = search_key(&words::searched(card, cx));
            asked.iter().all(|word| known.contains(word))
        };
        let cards = self.store.read(cx).cards().iter();
        self.rows = cards
            .filter(|card| fits(card))
            .map(|card| card.id)
            .collect();
        self.selection.keep_only(&self.rows);
        if let Some(awaited) = self.awaited
            && let Some(ix) = self.rows.iter().position(|id| *id == awaited)
        {
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
            self.selection.put_cursor(awaited);
            self.awaited = None;
        }
        cx.notify();
    }

    pub fn show_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add.update(cx, |add, cx| add.open(window, cx));
        self.opened = Some(Opened::Add);
        cx.notify();
    }

    /// For pictures and tests: the clipboard belongs to the person at the computer.
    #[cfg(feature = "test-support")]
    pub fn pretend_paste(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.show_add(window, cx);
        self.add
            .update(cx, |add, cx| add.take_text(text, window, cx));
    }

    /// The window for new ones, to be filled with something for a picture or a test.
    #[cfg(feature = "test-support")]
    pub fn pretend_add(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<Add> {
        self.show_add(window, cx);
        self.add.clone()
    }

    pub fn take_files(&mut self, files: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        self.show_add(window, cx);
        self.add
            .update(cx, |add, cx| add.take_files(files, window, cx));
    }

    pub fn show_subscriptions(&mut self, cx: &mut Context<Self>) {
        self.opened = Some(Opened::Subscriptions({
            let close = closer(cx);
            cx.new(|cx| Subscriptions::new(close, cx))
        }));
        cx.notify();
    }

    fn show_details(&mut self, id: RouteId, window: &mut Window, cx: &mut Context<Self>) {
        let menu = entries::proxies(&cx.entity(), move |_| vec![id]);
        let close = closer(cx);
        let details = cx.new(|cx| Details::new(id, menu, close, window, cx));
        self.opened = Some(Opened::Details(details));
        self.selection.put_cursor(id);
        cx.notify();
    }

    fn close_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.opened = None;
        window.focus(&self.list, cx);
        cx.notify();
    }

    /// What has been deleted leaves no empty window behind.
    fn close_after_one_that_is_gone(&mut self, cx: &App) {
        let store = self.store.read(cx);
        let is_gone = match &self.opened {
            Some(Opened::Details(details)) => store.card(details.read(cx).id()).is_none(),
            Some(Opened::Subscriptions(_)) => store.subscriptions().is_empty(),
            Some(Opened::Add) | None => false,
        };
        if is_gone {
            self.opened = None;
        }
    }

    fn open_proxy(&self, cx: &App) -> Option<RouteId> {
        match &self.opened {
            Some(Opened::Details(details)) => Some(details.read(cx).id()),
            _ => None,
        }
    }

    pub fn run(
        &mut self,
        work: Work,
        ids: Vec<RouteId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(&first) = ids.first() else { return };
        match work {
            Work::Open => self.show_details(first, window, cx),
            Work::Check => send(RouteCheck { route_ids: ids }, cx, |_, _, _| {}),
            Work::ShowProfiles => {
                let name = words::name(first, cx);
                profiles::show_with("proxy", &name, cx);
            }
            Work::CopyLink { whole: false } => copy_link(first, false, cx),
            Work::CopyLink { whole: true } => {
                let question = Question {
                    title: i18n::text("proxies.copy_whole_title", cx),
                    text: i18n::text("proxies.copy_whole_text", cx),
                    yes: i18n::text("proxies.copy_yes", cx),
                };
                confirm::ask(
                    question,
                    move |_, cx| copy_link(first, true, cx),
                    window,
                    cx,
                );
            }
            Work::DropPassword => {
                let request = RouteUpdate {
                    route_id: first,
                    name: None,
                    way: None,
                    password: Some(Password::default()),
                };
                send(request, cx, |_, _, _| {});
            }
            Work::MakeChain => self.make_chain(ids, cx),
            Work::Delete => self.ask_to_delete(ids, window, cx),
        }
    }

    fn make_chain(&mut self, hops: Vec<RouteId>, cx: &mut Context<Self>) {
        let taken: Vec<String> = self
            .store
            .read(cx)
            .cards()
            .iter()
            .map(|card| card.name.key())
            .collect();
        let base = i18n::text("proxies.chain", cx);
        let Ok(base) = RouteName::new(&base) else {
            return;
        };
        let name = hp_domain::route::free_name(&base, |key| taken.iter().any(|name| name == key));
        let request = RouteCreate {
            name: Some(name),
            way: Way::Chain { hops },
            password: Password::default(),
        };
        let this = cx.weak_entity();
        send(request, cx, move |card, window, cx| {
            let _ = this.update(cx, |this, cx| {
                let id = card.id;
                this.store.update(cx, |store, cx| store.learn(card, cx));
                this.selection.clear();
                this.awaited = Some(id);
                this.show_details(id, window, cx);
                let route_ids = vec![id];
                send(RouteCheck { route_ids }, cx, |_, _, _| {});
            });
        });
    }

    fn ask_to_delete(&mut self, ids: Vec<RouteId>, window: &mut Window, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let cards: Vec<&RouteCard> = ids.iter().filter_map(|id| store.card(*id)).collect();
        let profiles: u32 = cards.iter().map(|card| card.profiles).sum();
        let title = match cards[..] {
            [card] => i18n::text_with("proxies.delete_title", "name", card.name.as_str(), cx),
            _ => i18n::text_counted("proxies.delete_many", ids.len(), cx),
        };
        let text = if profiles == 0 {
            i18n::text("proxies.delete_text", cx)
        } else {
            let profiles = usize::try_from(profiles).unwrap_or(usize::MAX);
            i18n::text_counted("proxies.delete_used", profiles, cx)
        };
        let question = Question {
            title,
            text,
            yes: i18n::text("proxies.delete", cx),
        };
        let this = cx.weak_entity();
        let delete = move |_: &mut Window, cx: &mut App| {
            // Such a profile asks before it goes online without a proxy.
            let request = RouteDelete {
                route_ids: ids.clone(),
                reassign_to: Some(RouteId::DIRECT),
            };
            let this = this.clone();
            send(request, cx, move |_, _, cx| {
                let _ = this.update(cx, Self::choose_none);
            });
        };
        confirm::ask(question, delete, window, cx);
    }

    fn click(
        &mut self,
        id: RouteId,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.list, cx);
        let modifiers = event.modifiers();
        if modifiers.shift {
            self.selection.extend_to(id, &self.rows);
        } else if modifiers.secondary(cx) {
            self.selection.toggle(id);
        } else {
            self.show_details(id, window, cx);
        }
        cx.notify();
    }

    fn check(&mut self, id: RouteId, event: &ClickEvent, cx: &mut Context<Self>) {
        if event.modifiers().shift {
            self.selection.extend_to(id, &self.rows);
        } else {
            self.selection.toggle(id);
        }
        cx.notify();
    }

    fn on_list_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        match key {
            "space" => {
                if let Some(id) = self.selection.cursor() {
                    self.selection.toggle(id);
                    cx.notify();
                    cx.stop_propagation();
                }
                return;
            }
            "enter" => {
                if let Some(id) = self.selection.cursor() {
                    self.show_details(id, window, cx);
                    cx.stop_propagation();
                }
                return;
            }
            "escape" => {
                self.choose_none(cx);
                cx.stop_propagation();
                return;
            }
            _ => {}
        }
        let Some(step) = Step::of(key) else {
            return;
        };
        let extend = event.keystroke.modifiers.shift;
        if let Some(ix) = self.selection.step(step, extend, &self.rows) {
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
            cx.notify();
        }
        cx.stop_propagation();
    }

    fn choose_none(&mut self, cx: &mut Context<Self>) {
        self.selection.clear();
        cx.notify();
    }

    /// The chosen proxies, or the one under the cursor.
    fn targets(&self) -> Vec<RouteId> {
        self.selection.targets(&self.rows)
    }

    fn run_on_targets(&mut self, work: Work, window: &mut Window, cx: &mut Context<Self>) {
        self.run(work, self.targets(), window, cx);
    }

    /// How many proxies there are, and the button for new ones.
    fn head(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let count = self.store.read(cx).cards().len();
        let about = (count > 0).then(|| i18n::text_counted("proxies.total", count, cx));
        let add = i18n::text("proxies.add", cx);
        let add = Action::new("add-proxies", add, ActionLook::Main, move |window, cx| {
            this.update(cx, |this, cx| this.show_add(window, cx));
        });
        page_head(Section::Routes, about, cx).child(add.icon(Icon::Plus))
    }

    fn finder(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (all, this) = (self.rows.clone(), cx.entity());
        let subscriptions = (!self.store.read(cx).subscriptions().is_empty()).then(|| {
            let label = i18n::text("proxies.subs.title", cx);
            let press = move |_: &mut Window, cx: &mut App| {
                this.update(cx, Self::show_subscriptions);
            };
            Action::new("subscriptions", label, ActionLook::Raised, press)
        });
        let check_all = (!all.is_empty()).then(|| {
            let press = move |_: &mut Window, cx: &mut App| {
                let route_ids = all.clone();
                send(RouteCheck { route_ids }, cx, |_, _, _| {});
            };
            let label = i18n::text("proxies.check_all", cx);
            Action::new("check-all", label, ActionLook::Raised, press).icon(Icon::Check)
        });
        let name = i18n::text("proxies.search", cx);
        div()
            .flex()
            .flex_none()
            .gap(metrics::GAP)
            .child(SearchField::new(&self.search, name))
            .children(subscriptions)
            .children(check_all)
    }

    /// The passwords cannot be read, or the countries cannot be told yet.
    fn notes(&self, cx: &App) -> Vec<AnyElement> {
        let store = self.store.read(cx);
        let mut notes = Vec::new();
        if !store.passwords_readable() {
            let forget = Action::new(
                "forget-passwords",
                i18n::text("proxies.forget", cx),
                ActionLook::Raised,
                |window, cx| {
                    let question = Question {
                        title: i18n::text("proxies.forget_title", cx),
                        text: i18n::text("proxies.forget_text", cx),
                        yes: i18n::text("proxies.forget", cx),
                    };
                    let run = |_: &mut Window, cx: &mut App| {
                        send(VaultReset {}, cx, |_, _, _| {});
                    };
                    confirm::ask(question, run, window, cx);
                },
            );
            let text = i18n::text("proxies.passwords_lost", cx);
            let banner = Banner::new("passwords-lost", text).child(forget.small());
            notes.push(banner.into_any_element());
        }
        match store.places() {
            GeoBaseState::Downloading { done, total } => {
                notes.push(downloading(*done, *total, cx).into_any_element());
            }
            // Asking to check nothing asks for the base again.
            GeoBaseState::Failed { .. } if !store.cards().is_empty() => {
                let again = Action::new(
                    "places-again",
                    i18n::text("proxies.places.again", cx),
                    ActionLook::Raised,
                    |_, cx| {
                        send(
                            RouteCheck {
                                route_ids: Vec::new(),
                            },
                            cx,
                            |_, _, _| {},
                        );
                    },
                );
                let text = i18n::text("proxies.places.failed", cx);
                let banner = Banner::new("places-failed", text).child(again.small());
                notes.push(banner.into_any_element());
            }
            _ => {}
        }
        notes
    }

    fn list(
        &self,
        room: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let content = if self.rows.is_empty() {
            self.nothing(cx)
        } else {
            island(cx)
                .child(self.rows(room, window, cx))
                .into_any_element()
        };
        div()
            .id("proxy-list")
            .track_focus(&self.list)
            .key_context(PROXY_LIST)
            .role(Role::ListBox)
            .aria_label(i18n::text("section.routes", cx))
            .on_key_down(cx.listener(Self::on_list_key))
            .on_action(cx.listener(|this, _: &CheckProxies, window, cx| {
                this.run_on_targets(Work::Check, window, cx);
            }))
            .on_action(cx.listener(|this, _: &RenameProxy, window, cx| {
                this.run_on_targets(Work::Open, window, cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteProxies, window, cx| {
                this.run_on_targets(Work::Delete, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ChooseAll, _, cx| {
                this.selection.choose_all(&this.rows);
                cx.notify();
            }))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(content)
    }

    /// `room`: there is room to tell how many profiles go through a proxy.
    fn rows(
        &self,
        room: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let store = self.store.read(cx);
        let cards = || self.rows.iter().filter_map(|id| store.card(*id));
        let widths = Widths {
            kind: widest(cards().map(|card| words::kind(card, cx)), window),
            used: room.then(|| widest(cards().map(|card| words::used(card, cx)), window)),
        };
        uniform_list(
            "proxies",
            self.rows.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                let choosing = !this.selection.is_empty();
                let open = this.open_proxy(cx);
                let keyboard = this.list.is_focused(window) && window.last_input_was_keyboard();
                let store = this.store.read(cx);
                let ids = this.rows.get(range).unwrap_or_default().iter();
                let cards: Vec<RouteCard> = ids.filter_map(|id| store.card(*id).cloned()).collect();
                cards
                    .into_iter()
                    .map(|card| {
                        let state = RowState {
                            checked: this.selection.contains(card.id),
                            choosing,
                            open: open == Some(card.id),
                            under_cursor: keyboard && this.selection.cursor() == Some(card.id),
                        };
                        this.row(&card, state, widths, cx)
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full()
    }

    fn row(
        &self,
        card: &RouteCard,
        state: RowState,
        widths: Widths,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = card.id;
        let this = cx.entity();
        let store = self.store.read(cx);
        let checking = store.is_checking(id);
        let program = store.missing_program(card);
        let program = program.and_then(|program| words::program(program, cx));
        let last = card.last_check.as_ref();
        let detail = match last {
            _ if let Some((text, false)) = &program => text.clone(),
            _ if checking => i18n::text("proxies.checking", cx),
            Some(report) => words::result(report, cx),
            // A proxy without a name of its own is called by its address.
            None if *words::address(card, cx) == *card.name.as_str() => {
                i18n::text("proxies.never_checked", cx)
            }
            None => words::address(card, cx),
        };
        let trouble = last
            .filter(|_| !checking)
            .and_then(|report| words::trouble(report, &card.way, cx));
        let trouble = match program {
            Some((text, is_bad)) => is_bad.then_some(text),
            None => trouble,
        };
        let (on_click, on_check) = (this.clone(), this.clone());
        let row = ListRow::new(
            id.to_string(),
            card.name.to_string(),
            picture(card, metrics::FLAG_ROW),
            state,
            move |event, window, cx| {
                on_click.update(cx, |this, cx| this.click(id, event, window, cx));
            },
            move |event, _, cx| on_check.update(cx, |this, cx| this.check(id, event, cx)),
        )
        .detail(detail)
        .trouble(trouble)
        .told(widths.kind, words::kind(card, cx))
        .when_some(widths.used, |row, width| {
            row.told(width, words::used(card, cx))
        });
        let row = if checking {
            row.end(
                Icon::Hourglass,
                i18n::text("proxies.checking_short", cx),
                |_, _| {},
            )
        } else {
            row.end(
                Icon::Check,
                i18n::text("proxies.check", cx),
                move |_, cx| {
                    send(
                        RouteCheck {
                            route_ids: vec![id],
                        },
                        cx,
                        |_, _, _| {},
                    );
                },
            )
        };
        // The menu is about the chosen rows if this one is among them.
        let (screen, is_chosen) = (this.clone(), state.checked);
        let menu = entries::proxies(&this, move |cx| {
            if is_chosen {
                screen.read(cx).targets()
            } else {
                vec![id]
            }
        });
        context_menu(SharedString::from(format!("menu-{id}")), row, menu).into_any_element()
    }

    /// Instead of a list without rows.
    fn nothing(&self, cx: &mut Context<Self>) -> AnyElement {
        let (this, store) = (cx.entity(), self.store.clone());
        let again = move |cx: &mut App| store.update(cx, ProxiesStore::refresh);
        let reading = self.store.read(cx).reading();
        if let Some(instead) = reading.instead("proxies.failed", again, cx) {
            return instead;
        }
        if !self.store.read(cx).cards().is_empty() {
            return EmptyState::new(i18n::text("profiles.not_found", cx), "")
                .action(
                    Icon::Undo,
                    i18n::text("profiles.show_all", cx),
                    move |window, cx| {
                        this.update(cx, |this, cx| this.end_search(window, cx));
                    },
                )
                .into_any_element();
        }
        EmptyState::new(
            i18n::text("empty.routes", cx),
            i18n::text("empty.routes_hint", cx),
        )
        .action(
            Icon::Plus,
            i18n::text("proxies.add", cx),
            move |window, cx| {
                this.update(cx, |this, cx| this.show_add(window, cx));
            },
        )
        .into_any_element()
    }

    /// What can be done with the chosen rows.
    fn chosen_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.selection.is_empty() {
            return None;
        }
        let this = cx.entity();
        let chosen = self.rows.iter().filter(|id| self.selection.contains(**id));
        let count = chosen.count();
        let work = |id: &'static str, label: &str, icon: Icon, work: Work| {
            let this = this.clone();
            let label = i18n::text(label, cx);
            let press = move |window: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| this.run_on_targets(work, window, cx));
            };
            Action::new(id, label, ActionLook::Quiet, press)
                .icon(icon)
                .into_any_element()
        };
        let more = i18n::text("profiles.more", cx);
        let words = div().text_role(TextRole::BodyStrong).child(more.clone());
        let screen = this.clone();
        let entries = entries::proxies(&this, move |cx| screen.read(cx).targets());
        let more = MenuButton::new("chosen-proxies-more", more, words, entries)
            .size(px(136.), metrics::CONTROL);
        let buttons = [
            work("chosen-check", "proxies.check", Icon::Check, Work::Check),
            more.into_any_element(),
            work("chosen-delete", "proxies.delete", Icon::Bin, Work::Delete),
        ];
        let clear = move |_: &mut Window, cx: &mut App| this.update(cx, Self::choose_none);
        Some(chosen_bar(count, buttons, clear, window, cx))
    }
}

/// The flag of the exit, or a globe while nobody knows where it is.
pub(super) fn picture(card: &RouteCard, height: gpui_kit::Pixels) -> AnyElement {
    let place = card
        .last_check
        .as_ref()
        .and_then(|last| last.place.as_ref());
    match place {
        Some(place) => Flag::new(place.country.clone(), height).into_any_element(),
        None => Tile::new(Icon::Globe, Tone::Sand)
            .size(metrics::TILE_SMALL)
            .into_any_element(),
    }
}

/// Whom the places come from.
fn places_by(cx: &App) -> impl IntoElement {
    let (text, link) = PLACES_BY;
    div()
        .id("places-by")
        .flex_none()
        .px(px(14.))
        .text_role(TextRole::Small)
        .text_color(tokens(cx).text.tertiary)
        .cursor_pointer()
        .hover(gpui_kit::Styled::underline)
        .on_click(move |_, _, cx| cx.open_url(link))
        .child(text)
}

fn downloading(done: u64, total: u64, cx: &App) -> impl IntoElement {
    let t = tokens(cx);
    let text = if total == 0 {
        i18n::text("proxies.places.begins", cx)
    } else {
        let (done, total) = (i18n::file_size(done, cx), i18n::file_size(total, cx));
        let values = [("done", &*done), ("total", &*total)];
        i18n::locale(cx)
            .fill("proxies.places.downloading", &values)
            .into()
    };
    let line = metrics::PROGRESS / 2.;
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(10.))
        .px(px(20.))
        .py(px(16.))
        .rounded(metrics::RADIUS_ISLAND)
        .bg(t.bg.island)
        .text_role(TextRole::Body)
        .child(text)
        .child(
            div()
                .h(metrics::PROGRESS)
                .rounded(line)
                .bg(t.bg.hover)
                .child(
                    div()
                        .h_full()
                        .w(relative(crate::ui::format::share(done, total)))
                        .rounded(line)
                        .bg(t.accent.fill),
                ),
        )
}

/// What the cross of an open window does.
fn closer(cx: &mut Context<ProxiesScreen>) -> Callback {
    let this = cx.weak_entity();
    Rc::new(move |window, cx| {
        let _ = this.update(cx, |this, cx| this.close_card(window, cx));
    })
}

fn copy_link(route_id: RouteId, with_password: bool, cx: &mut App) {
    let request = RouteLink {
        route_id,
        with_password,
    };
    send(request, cx, move |link, window, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(link.link));
        let key = if with_password {
            "proxies.copied_whole"
        } else {
            "proxies.copied"
        };
        toast::show(ToastKind::Info, i18n::text(key, cx), None, window, cx);
    });
}

impl Render for ProxiesScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let room = window.viewport_size().width >= px(1080.);
        let opened = self.opened.as_ref().map(|opened| {
            let (id, name, content) = match opened {
                Opened::Details(details) => {
                    let name = i18n::text("proxies.one", cx);
                    // Another proxy is another window.
                    let id: SharedString = format!("proxy-card-{}", details.read(cx).id()).into();
                    (id, name, details.clone().into_any_element())
                }
                Opened::Add => {
                    let name = i18n::text("proxies.new", cx);
                    (
                        "add-proxies-card".into(),
                        name,
                        self.add.clone().into_any_element(),
                    )
                }
                Opened::Subscriptions(all) => {
                    let name = i18n::text("proxies.subs.title", cx);
                    (
                        "subscriptions-card".into(),
                        name,
                        all.clone().into_any_element(),
                    )
                }
            };
            card(id, name, content, closer(cx))
        });
        let store = self.store.read(cx);
        let knows_places = matches!(store.places(), GeoBaseState::Ready { .. });
        let has_proxies = !store.cards().is_empty();
        let chosen = self.chosen_bar(window, cx);
        div()
            .key_context(PROXIES)
            .on_action(cx.listener(|this, _: &NewProxy, window, cx| this.show_add(window, cx)))
            // Files of a VPN and lists may be thrown anywhere on the page.
            .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| {
                this.take_files(files.paths().to_vec(), window, cx);
            }))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(metrics::GAP)
            .child(self.head(cx))
            .children(has_proxies.then(|| self.finder(cx)))
            .children(self.notes(cx))
            .child(self.list(room, window, cx))
            .children((knows_places && !self.rows.is_empty()).then(|| places_by(cx)))
            .children(chosen)
            .children(opened)
    }
}
