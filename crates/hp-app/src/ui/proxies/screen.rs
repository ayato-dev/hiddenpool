//! The page with the proxies: the search, the list, the bar of the chosen ones and the panel
//! on the right.

use std::path::PathBuf;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, ClipboardItem, Context, Entity, ExternalPaths,
    FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render,
    Role, ScrollStrategy, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    UniformListScrollHandle, Window, div, px, relative, uniform_list,
};
use hp_domain::RouteId;
use hp_domain::command::routes::{
    RouteCheck, RouteCreate, RouteDelete, RouteLink, RouteUpdate, VaultReset,
};
use hp_domain::geo::GeoBaseState;
use hp_domain::profile::RouteName;
use hp_domain::route::{Password, RouteCard, Way};
use hp_domain::text::search_key;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::banner::Banner;
use hp_ui::components::empty_state::EmptyState;
use hp_ui::components::icon_cell::IconCell;
use hp_ui::components::list_row::{ListRow, RowState};
use hp_ui::components::menu::{MenuCell, context_menu};
use hp_ui::components::search_field::SearchField;
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{Flag, Icon, PixelIcon, TextRole, TextStyled as _, metrics, tokens};

use super::add::{Add, Added};
use super::details::Details;
use super::store::{Changed, ProxiesStore, Reading};
use super::subscriptions::Subscriptions;
use super::{entries, words};
use crate::ui::actions::{
    CheckProxies, ChooseAll, DeleteProxies, NewProxy, PROXIES, PROXY_LIST, RenameProxy,
};
use crate::ui::confirm::{self, Question};
use crate::ui::core_link::send;
use crate::ui::section::Section;
use crate::ui::selection::{Selection, Step};
use crate::ui::{Ui, i18n, window};

/// Rows a page key goes over.
const PAGE: usize = 10;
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

enum Panel {
    Details(Entity<Details>),
    Add,
    Subscriptions(Entity<Subscriptions>),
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
    panel: Option<Panel>,
    /// Keeps what was pasted while the panel is closed.
    add: Entity<Add>,
    _subscriptions: Vec<Subscription>,
}

impl ProxiesScreen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).proxies.clone();
        let settings = Ui::global(cx).settings.clone();
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text("proxies.search", cx)));
        let add = cx.new(|cx| Add::new(window, cx));
        let subscriptions = vec![
            cx.subscribe(&store, |this, _, _: &Changed, cx| this.choose_rows(cx)),
            cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.choose_rows(cx);
                }
            }),
            cx.subscribe_in(&add, window, |this, _, event: &Added, window, cx| {
                let new = match event {
                    Added::Proxies(new) => new,
                    Added::Subscription => {
                        this.show_subscriptions(cx);
                        return;
                    }
                    Added::Tor(id) => {
                        this.awaited = Some(*id);
                        this.show_details(*id, window, cx);
                        return;
                    }
                };
                this.awaited = new.first().copied();
                this.close_panel(window, cx);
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
        self.panel = Some(Panel::Add);
        cx.notify();
    }

    /// For pictures and tests: the clipboard belongs to the person at the computer.
    #[cfg(feature = "test-support")]
    pub fn pretend_paste(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.show_add(window, cx);
        self.add
            .update(cx, |add, cx| add.pretend_paste(text, window, cx));
    }

    pub fn take_files(&mut self, files: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        self.show_add(window, cx);
        self.add
            .update(cx, |add, cx| add.take_files(files, window, cx));
    }

    pub fn show_subscriptions(&mut self, cx: &mut Context<Self>) {
        self.panel = Some(Panel::Subscriptions(cx.new(Subscriptions::new)));
        cx.notify();
    }

    fn show_details(&mut self, id: RouteId, window: &mut Window, cx: &mut Context<Self>) {
        let details = cx.new(|cx| Details::new(id, window, cx));
        self.panel = Some(Panel::Details(details));
        self.selection.put_cursor(id);
        cx.notify();
    }

    fn close_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel = None;
        window.focus(&self.list, cx);
        cx.notify();
    }

    fn open_proxy(&self, cx: &App) -> Option<RouteId> {
        match &self.panel {
            Some(Panel::Details(details)) => Some(details.read(cx).id()),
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
                show_profiles_of(&name, cx);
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
                this.selection.clear();
                this.awaited = Some(card.id);
                this.show_details(card.id, window, cx);
                send(
                    RouteCheck {
                        route_ids: vec![card.id],
                    },
                    cx,
                    |_, _, _| {},
                );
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
        let delete = move |window: &mut Window, cx: &mut App| {
            let ids = ids.clone();
            let _ = this.update(cx, |this, cx| {
                if this.open_proxy(cx).is_some_and(|open| ids.contains(&open)) {
                    this.close_panel(window, cx);
                }
                this.selection.clear();
            });
            // Such a profile asks before it goes online without a proxy.
            let request = RouteDelete {
                route_ids: ids,
                reassign_to: Some(RouteId::DIRECT),
            };
            send(request, cx, |_, _, _| {});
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
        let step = match event.keystroke.key.as_str() {
            "up" => Step::Up(1),
            "down" => Step::Down(1),
            "pageup" => Step::Up(PAGE),
            "pagedown" => Step::Down(PAGE),
            "home" => Step::First,
            "end" => Step::Last,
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
                if self.selection.is_empty() {
                    self.close_panel(window, cx);
                } else {
                    self.selection.clear();
                    cx.notify();
                }
                cx.stop_propagation();
                return;
            }
            _ => return,
        };
        let extend = event.keystroke.modifiers.shift;
        if let Some(ix) = self.selection.step(step, extend, &self.rows) {
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
            // The open panel follows the keyboard.
            if matches!(self.panel, Some(Panel::Details(_))) && !extend {
                let list = self.list.clone();
                self.show_details(self.rows[ix], window, cx);
                window.focus(&list, cx);
            }
            cx.notify();
        }
        cx.stop_propagation();
    }

    fn run_on_targets(&mut self, work: Work, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.selection.targets(&self.rows);
        self.run(work, ids, window, cx);
    }

    fn page_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let (all, this) = (self.rows.clone(), cx.entity());
        let cell = || div().flex_none().border_l_1().border_color(t.line.cell);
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
            .when(!self.store.read(cx).subscriptions().is_empty(), |bar| {
                let this = this.clone();
                let label = i18n::text("proxies.subs.title", cx);
                let press = move |_: &mut Window, cx: &mut App| {
                    this.update(cx, Self::show_subscriptions);
                };
                bar.child(cell().child(Action::new(
                    "subscriptions",
                    label,
                    ActionLook::Quiet,
                    press,
                )))
            })
            .when(!all.is_empty(), |bar| {
                let press = move |_: &mut Window, cx: &mut App| {
                    send(
                        RouteCheck {
                            route_ids: all.clone(),
                        },
                        cx,
                        |_, _, _| {},
                    );
                };
                let label = i18n::text("proxies.check_all", cx);
                bar.child(cell().child(Action::new("check-all", label, ActionLook::Quiet, press)))
            })
            .child(
                Action::new(
                    "add-proxies",
                    i18n::text("proxies.add", cx),
                    ActionLook::Main,
                    move |window, cx| this.update(cx, |this, cx| this.show_add(window, cx)),
                )
                .icon(Icon::Plus),
            )
    }

    /// The passwords cannot be read, or the countries cannot be told yet.
    fn notes(&self, cx: &App) -> Vec<AnyElement> {
        let t = tokens(cx);
        let store = self.store.read(cx);
        let cell = || div().border_l_1().border_color(t.line.cell);
        let mut notes = Vec::new();
        if !store.passwords_readable() {
            let forget = Action::new(
                "forget-passwords",
                i18n::text("proxies.forget", cx),
                ActionLook::Quiet,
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
            let banner = Banner::new("passwords-lost", text).child(cell().child(forget));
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
                    ActionLook::Quiet,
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
                let banner = Banner::new("places-failed", text).child(cell().child(again));
                notes.push(banner.into_any_element());
            }
            _ => {}
        }
        notes
    }

    fn list(&self, room: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let content = if self.rows.is_empty() {
            self.nothing(cx)
        } else {
            self.rows(room, cx).into_any_element()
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

    fn rows(&self, room: bool, cx: &mut Context<Self>) -> impl IntoElement {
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
                        this.row(&card, state, room, cx)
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
        room: bool,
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
            picture(card, metrics::FLAG_ROW, cx),
            state,
            move |event, window, cx| {
                on_click.update(cx, |this, cx| this.click(id, event, window, cx));
            },
            move |event, _, cx| on_check.update(cx, |this, cx| this.check(id, event, cx)),
        )
        .detail(detail)
        .trouble(trouble)
        .child(cell(words::kind(card, cx), px(130.), cx))
        .when(room, |row| {
            let count = usize::try_from(card.profiles).unwrap_or(usize::MAX);
            let used = if count == 0 {
                i18n::text("proxies.unused", cx)
            } else {
                i18n::text_counted("proxies.profiles", count, cx)
            };
            row.child(cell(used, px(130.), cx))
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
        let ids = if state.checked {
            self.selection.targets(&self.rows)
        } else {
            vec![id]
        };
        let menu = entries::proxies(&this, ids);
        let holder = div()
            .id(SharedString::from(format!("menu-{id}")))
            .child(row);
        context_menu(holder, menu).into_any_element()
    }

    /// Instead of a list without rows.
    fn nothing(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        match self.store.read(cx).reading() {
            // The answer takes a moment; a flash of words would only distract.
            Reading::First => return div().flex_1().into_any_element(),
            Reading::Failed(error) => {
                let store = self.store.clone();
                let title = i18n::text("proxies.failed", cx);
                return EmptyState::new(title, window::explain(error, cx))
                    .action(i18n::text("profiles.try_again", cx), move |_, cx| {
                        store.update(cx, ProxiesStore::refresh);
                    })
                    .into_any_element();
            }
            Reading::Done => {}
        }
        if !self.store.read(cx).cards().is_empty() {
            return EmptyState::new(i18n::text("profiles.not_found", cx), "")
                .action(i18n::text("profiles.show_all", cx), move |window, cx| {
                    this.update(cx, |this, cx| this.end_search(window, cx));
                })
                .into_any_element();
        }
        EmptyState::new(
            i18n::text("empty.routes", cx),
            i18n::text("empty.routes_hint", cx),
        )
        .action(i18n::text("proxies.add", cx), move |window, cx| {
            this.update(cx, |this, cx| this.show_add(window, cx));
        })
        .into_any_element()
    }

    /// What can be done with the chosen rows.
    fn chosen_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if self.selection.is_empty() {
            return None;
        }
        let t = tokens(cx);
        let this = cx.entity();
        let ids = self.selection.targets(&self.rows);
        let cell = || div().flex_none().border_l_1().border_color(t.line.cell);
        let work = |id: &'static str, label: &str, icon: Icon, work: Work| {
            let (this, ids) = (this.clone(), ids.clone());
            let label = i18n::text(label, cx);
            let press = move |window: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| this.run(work, ids.clone(), window, cx));
            };
            cell().child(Action::new(id, label, ActionLook::Quiet, press).icon(icon))
        };
        let more = MenuCell::new(
            "chosen-proxies-more",
            i18n::text("profiles.more", cx),
            div()
                .text_role(TextRole::BodyStrong)
                .child(i18n::text("profiles.more", cx)),
            entries::proxies(&this, ids.clone()),
        )
        .size(px(150.), metrics::PAGE_BAR - px(1.));
        let clear = cx.entity();
        Some(
            div()
                .flex()
                .flex_none()
                .h(metrics::PAGE_BAR)
                .border_t_1()
                .border_color(t.text.primary)
                .bg(t.bg.cell)
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .px(metrics::CELL)
                        .bg(t.bg.inverse)
                        .text_role(TextRole::BodyStrong)
                        .text_color(t.text.on_inverse)
                        .child(i18n::text_counted("profiles.chosen", ids.len(), cx)),
                )
                .child(div().flex_1())
                .child(work(
                    "chosen-check",
                    "proxies.check",
                    Icon::Check,
                    Work::Check,
                ))
                .child(cell().child(more))
                .child(work(
                    "chosen-delete",
                    "proxies.delete",
                    Icon::Bin,
                    Work::Delete,
                ))
                .child(cell().child(IconCell::new(
                    "choose-no-proxies",
                    Icon::Close,
                    i18n::text("profiles.choose_none", cx),
                    move |_, cx| {
                        clear.update(cx, |this, cx| {
                            this.selection.clear();
                            cx.notify();
                        });
                    },
                ))),
        )
    }
}

/// The flag of the exit, or a globe while nobody knows where it is.
pub(super) fn picture(card: &RouteCard, height: gpui_kit::Pixels, cx: &App) -> AnyElement {
    let place = card
        .last_check
        .as_ref()
        .and_then(|last| last.place.as_ref());
    match place {
        Some(place) => Flag::new(place.country.clone(), height).into_any_element(),
        None => div()
            .text_color(tokens(cx).text.tertiary)
            .child(PixelIcon::new(Icon::Globe, metrics::ICON))
            .into_any_element(),
    }
}

fn cell(text: SharedString, width: gpui_kit::Pixels, cx: &App) -> impl IntoElement {
    div()
        .flex_none()
        .w(width)
        .pr(px(16.))
        .text_role(TextRole::Body)
        .text_color(tokens(cx).text.secondary)
        .child(div().truncate().child(text))
}

/// Whom the places come from.
fn places_by(cx: &App) -> impl IntoElement {
    let (text, link) = PLACES_BY;
    div()
        .id("places-by")
        .flex_none()
        .border_t_1()
        .border_color(tokens(cx).line.cell)
        .px(metrics::CELL)
        .py(px(10.))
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
    div()
        .relative()
        .flex_none()
        .px(metrics::CELL)
        .py(px(14.))
        .border_b_1()
        .border_color(t.line.cell)
        .text_role(TextRole::Body)
        .text_color(t.text.secondary)
        .child(text)
        .child(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .h(metrics::PROGRESS)
                .w(relative(crate::ui::format::share(done, total)))
                .bg(t.accent.fill),
        )
}

/// Opens the page of the profiles with those that go through the proxy.
fn show_profiles_of(name: &str, cx: &mut App) {
    let query = format!("proxy:\"={}\"", name.replace('"', ""));
    let ui = Ui::global(cx);
    let (section, wanted) = (ui.section.clone(), ui.wanted_profiles.clone());
    section.update(cx, |section, cx| {
        *section = Section::Profiles;
        cx.notify();
    });
    wanted.update(cx, |wanted, cx| {
        *wanted = Some(query);
        cx.notify();
    });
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
        let t = tokens(cx);
        let width = window.viewport_size().width;
        let open = self.panel.is_some();
        // A panel that leaves the list too little room lies over it.
        let beside = open && width - metrics::SIDE_PANEL >= metrics::BESIDE_PANEL;
        let panel = self.panel.as_ref().map(|panel| {
            let content = match panel {
                Panel::Details(details) => details.clone().into_any_element(),
                Panel::Add => self.add.clone().into_any_element(),
                Panel::Subscriptions(all) => all.clone().into_any_element(),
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
        let knows_places = matches!(self.store.read(cx).places(), GeoBaseState::Ready { .. });
        div()
            .key_context(PROXIES)
            .on_action(cx.listener(|this, _: &NewProxy, window, cx| this.show_add(window, cx)))
            // Files of a VPN and lists may be thrown anywhere on the page.
            .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| {
                this.take_files(files.paths().to_vec(), window, cx);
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
                    .children(self.notes(cx))
                    .child(self.list(!beside && width >= px(900.), cx))
                    .children((knows_places && !self.rows.is_empty()).then(|| places_by(cx)))
                    .children(self.chosen_bar(cx)),
            )
            .children(panel)
    }
}
