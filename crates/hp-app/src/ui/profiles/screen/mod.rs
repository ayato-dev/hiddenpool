//! The page with the profiles: tabs of groups, the search, the list, the bar of the chosen
//! ones and the panel on the right.

mod bar;
mod list;

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, Entity, ExternalPaths, FocusHandle,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, ScrollHandle,
    ScrollStrategy, SharedString, Styled as _, Subscription, Task, UniformListScrollHandle, Window,
    div, px,
};
use hp_domain::command::profiles::{
    ProfileBulkUpdate, ProfileClone, ProfileDataSize, ProfilePurge, ProfileRestore, ProfileRevert,
    ProfileTrash, Purged, TrashEmpty,
};
use hp_domain::command::routes::RouteDistribute;
use hp_domain::profile::{EngineId, ProfileCard, ProfileName};
use hp_domain::query::{ProfileQuery, QueryError};
use hp_domain::session::SessionState;
use hp_domain::settings::ListOrder;
use hp_domain::{ProfileId, RouteId};
use hp_ui::components::Callback;
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{metrics, tokens};

use super::create::{Create, Created};
use super::details::Details;
use super::opening::{self, Press};
use super::rows::{Names, Rows, Tab};
use super::store::{Asked, Changed, Lists, ProfilesStore};
use super::view;
use super::{entries, fingerprint, gate, password, send};
use crate::ui::actions::{NewProfile, OpenFile, PROFILES, UndoChange};
use crate::ui::confirm::{self, Question};
use crate::ui::cookies;
use crate::ui::extensions;
use crate::ui::proxies::pick;
use crate::ui::selection::{Selection, Step};
use crate::ui::transfer;
use crate::ui::{Ui, i18n, window};

/// The search waits this long for the next letter.
const TYPING: Duration = Duration::from_millis(120);
/// Rows a page key goes over.
const PAGE: usize = 10;

/// Something to do with profiles.
#[derive(Debug, Clone)]
pub enum Work {
    Open,
    Rename,
    /// A copy on this engine.
    Copy(EngineId),
    Press(Press),
    Pin(bool),
    CopyId,
    NewFingerprint,
    GiveProxy,
    Extensions,
    Password(password::Work),
    Cookies(cookies::Work),
    Export,
    Trash,
    Restore,
    Purge,
}

/// How to take the last change back.
enum Undo {
    Revert(Vec<ProfileCard>),
    Restore(Vec<ProfileId>),
}

enum Panel {
    Details(Entity<Details>),
    Create,
}

pub struct ProfilesScreen {
    store: Entity<ProfilesStore>,
    tab: Tab,
    tabs: FocusHandle,
    tabs_scroll: ScrollHandle,
    search: Entity<InputState>,
    /// On a narrow page the search takes the place of the tabs, but only while it is wanted.
    searching: bool,
    query: ProfileQuery,
    query_problem: Option<QueryError>,
    typing: Task<()>,
    rows: Rows,
    order: ListOrder,
    choosing_rows: Task<()>,
    selection: Selection<ProfileId>,
    list: FocusHandle,
    scroll: UniformListScrollHandle,
    /// A new profile to bring into sight as soon as its row is there.
    awaited: Option<ProfileId>,
    panel: Option<Panel>,
    /// Keeps what was typed while the panel is closed.
    create: Entity<Create>,
    undo: Option<Undo>,
    _subscriptions: Vec<Subscription>,
}

impl ProfilesScreen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).profiles.clone();
        let settings = Ui::global(cx).settings.clone();
        let wanted = Ui::global(cx).wanted_profiles.clone();
        let proxies = Ui::global(cx).proxies.clone();
        let extensions = Ui::global(cx).extensions.clone();
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text("profiles.search", cx)));
        let create = cx.new(|cx| Create::new(window, cx));
        let subscriptions = vec![
            cx.subscribe(&store, |this, _, _: &Changed, cx| this.choose_rows(cx)),
            cx.subscribe_in(&store, window, |_, _, asked: &Asked, window, cx| {
                gate::ask(asked.0.clone(), window, cx);
            }),
            cx.observe_in(&wanted, window, |this, wanted, window, cx| {
                if let Some(query) = wanted.update(cx, |wanted, _| wanted.take()) {
                    this.open_tab(Tab::All, cx);
                    this.search_for(&query, window, cx);
                }
            }),
            // The flags of the rows are those of their proxies.
            cx.observe(&proxies, |this, _, cx| this.choose_rows(cx)),
            cx.observe(&extensions, |this, _, cx| this.choose_rows(cx)),
            cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.typing = cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(TYPING).await;
                        // The page goes with the window.
                        let _ = this.update(cx, Self::apply_search);
                    });
                }
            }),
            cx.subscribe_in(&create, window, |this, _, event: &Created, window, cx| {
                this.awaited = Some(event.0);
                this.show_details(event.0, false, window, cx);
                // Ready for the next `Ctrl+N` or for a start with the keyboard.
                window.focus(&this.list, cx);
            }),
            cx.observe_in(&settings, window, |this, _, window, cx| {
                // The language may have changed, and the field keeps its own copy of the text.
                let placeholder = i18n::text("profiles.search", cx);
                this.search.update(cx, |search, cx| {
                    search.set_placeholder(placeholder, window, cx);
                });
                if view::settings(cx).order != this.order {
                    this.choose_rows(cx);
                }
                cx.notify();
            }),
        ];
        let mut screen = Self {
            store,
            tab: Tab::All,
            tabs: cx.focus_handle(),
            tabs_scroll: ScrollHandle::new(),
            search,
            searching: false,
            query: ProfileQuery::default(),
            query_problem: None,
            typing: Task::ready(()),
            rows: Rows::default(),
            order: ListOrder::default(),
            choosing_rows: Task::ready(()),
            selection: Selection::default(),
            list: cx.focus_handle().tab_stop(true),
            scroll: UniformListScrollHandle::new(),
            awaited: None,
            panel: None,
            create,
            undo: None,
            _subscriptions: subscriptions,
        };
        screen.choose_rows(cx);
        screen
    }

    #[cfg(all(test, feature = "test-support"))]
    pub fn shown(&self) -> Vec<String> {
        (0..self.rows.len())
            .filter_map(|ix| self.rows.get(ix))
            .map(|card| card.name.to_string())
            .collect()
    }

    #[cfg(all(test, feature = "test-support"))]
    pub fn open_group(&mut self, id: hp_domain::GroupId, _: &mut Window, cx: &mut Context<Self>) {
        self.open_tab(Tab::Group(id), cx);
    }

    /// Where the keyboard is at home on this page.
    pub fn home(&self) -> &FocusHandle {
        &self.list
    }

    fn lists<'a>(&self, cx: &'a App) -> &'a Lists {
        self.store.read(cx).lists()
    }

    fn ids(&self) -> Vec<ProfileId> {
        self.rows.ids().collect()
    }

    /// Finds the rows to show, away from the window; the old ones stay until then.
    fn choose_rows(&mut self, cx: &mut Context<Self>) {
        let lists = self.lists(cx).clone();
        if let Tab::Group(id) = self.tab
            && lists.group(id).is_none()
        {
            self.tab = Tab::All;
        }
        let (tab, query) = (self.tab, self.query.clone());
        let ui = Ui::global(cx);
        let extensions = ui.extensions.read(cx);
        let names = Names {
            proxies: ui.proxies.read(cx).names(),
            extensions: extensions.names(cx),
            sets: extensions.sets().to_vec(),
        };
        self.order = view::settings(cx).order;
        let order = self.order;
        let rows =
            cx.background_spawn(async move { Rows::choose(&lists, &names, tab, &query, order) });
        self.choosing_rows = cx.spawn(async move |this, cx| {
            let rows = rows.await;
            let _ = this.update(cx, |this, cx| {
                this.rows = rows;
                let ids = this.ids();
                this.selection.keep_only(&ids);
                if let Some(ix) = this.awaited.and_then(|id| this.rows.place_of(id)) {
                    this.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
                    this.awaited = None;
                }
                cx.notify();
            });
        });
    }

    fn apply_search(&mut self, cx: &mut Context<Self>) {
        let text = self.search.read(cx).value();
        match ProfileQuery::parse(&text) {
            Ok(query) => {
                self.query_problem = None;
                self.query = query;
                self.choose_rows(cx);
            }
            // The last query that made sense stays.
            Err(problem) => self.query_problem = Some(problem),
        }
        cx.notify();
    }

    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.searching = true;
        self.search
            .update(cx, |search, cx| search.focus(window, cx));
        cx.notify();
    }

    /// Puts the text into the search field, as if the person had typed it.
    pub fn search_for(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |search, cx| {
            search.set_value(text.to_owned(), window, cx);
        });
        self.apply_search(cx);
    }

    fn end_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.searching = false;
        self.search
            .update(cx, |search, cx| search.set_value("", window, cx));
        self.apply_search(cx);
        window.focus(&self.list, cx);
    }

    fn open_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            self.selection.clear();
            self.choose_rows(cx);
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
            cx.notify();
        }
    }

    pub fn show_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let group = match self.tab {
            Tab::Group(id) => Some(id),
            _ => None,
        };
        self.create
            .update(cx, |create, cx| create.open(group, window, cx));
        self.panel = Some(Panel::Create);
        cx.notify();
    }

    fn show_details(
        &mut self,
        id: ProfileId,
        rename: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let details = cx.new(|cx| Details::new(id, window, cx));
        if rename {
            details.update(cx, |details, cx| details.rename(window, cx));
        }
        self.panel = Some(Panel::Details(details));
        self.selection.put_cursor(id);
        cx.notify();
    }

    pub fn close_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel = None;
        window.focus(&self.list, cx);
        cx.notify();
    }

    /// The profile the panel is about.
    fn open_profile(&self, cx: &App) -> Option<ProfileId> {
        match &self.panel {
            Some(Panel::Details(details)) => Some(details.read(cx).id()),
            _ => None,
        }
    }

    /// The same change to all of `ids`, with a way back.
    #[allow(clippy::unused_self, reason = "the way back is kept by this page")]
    pub fn change(
        &mut self,
        ids: Vec<ProfileId>,
        change: ProfileBulkUpdate,
        cx: &mut Context<Self>,
    ) {
        let count = ids.len();
        let this = cx.weak_entity();
        send(
            ProfileBulkUpdate {
                profile_ids: ids,
                ..change
            },
            cx,
            move |before, window, cx| {
                let _ = this.update(cx, |this, _| {
                    this.undo = Some(Undo::Revert(before.profiles));
                });
                // One change is visible in its row.
                if count > 1 {
                    let text = i18n::text_counted("profiles.changed", count, cx);
                    toast::show(
                        ToastKind::Info,
                        text,
                        Some(undo_button(this, cx)),
                        window,
                        cx,
                    );
                }
            },
        );
    }

    /// Takes the last change back; there is one step.
    fn take_back(&mut self, cx: &mut Context<Self>) {
        match self.undo.take() {
            Some(Undo::Revert(profiles)) => send(ProfileRevert { profiles }, cx, |_, _, _| {}),
            Some(Undo::Restore(profile_ids)) => {
                send(ProfileRestore { profile_ids }, cx, |_, _, _| {});
            }
            None => {}
        }
    }

    pub fn run(
        &mut self,
        work: Work,
        ids: Vec<ProfileId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(&first) = ids.first() else {
            return;
        };
        match work {
            Work::Open => self.show_details(first, false, window, cx),
            Work::Rename => self.show_details(first, true, window, cx),
            Work::Copy(engine) => self.copy(first, engine, cx),
            Work::Pin(pinned) => self.change(
                ids,
                ProfileBulkUpdate {
                    set_pinned: Some(pinned),
                    ..ProfileBulkUpdate::default()
                },
                cx,
            ),
            Work::Press(press) => opening::press(press, ids, cx),
            Work::CopyId => {
                let text: Vec<String> = ids.iter().map(ToString::to_string).collect();
                cx.write_to_clipboard(ClipboardItem::new_string(text.join("\n")));
                let text = i18n::text("profiles.id_copied", cx);
                toast::show(ToastKind::Info, text, None, window, cx);
            }
            Work::NewFingerprint => fingerprint::renew(ids, window, cx),
            Work::GiveProxy => self.give_proxy(ids, window, cx),
            Work::Extensions => extensions::for_profiles(ids, window, cx),
            Work::Password(work) => password::run(work, ids, window, cx),
            Work::Cookies(work) => cookies::run(work, first, window, cx),
            Work::Export => transfer::ask_to_export(ids, window, cx),
            Work::Trash => self.trash(ids, window, cx),
            Work::Restore => {
                self.selection.clear();
                send(ProfileRestore { profile_ids: ids }, cx, |_, _, _| {});
            }
            Work::Purge => ask_to_purge(ids, window, cx),
        }
    }

    /// The same proxy for all, or one of the pasted for each, with a way back.
    #[allow(clippy::unused_self, reason = "the way back is kept by this page")]
    fn give_proxy(&mut self, ids: Vec<ProfileId>, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let lists = self.lists(cx);
        let current = match ids[..] {
            [id] => lists.profile(id).map(|card| card.route_id),
            _ => None,
        };
        let give = move |route_ids: Vec<RouteId>, _: &mut Window, cx: &mut App| {
            let request = RouteDistribute {
                profile_ids: ids.clone(),
                route_ids,
            };
            let (this, count) = (this.clone(), ids.len());
            send(request, cx, move |before, window, cx| {
                let _ = this.update(cx, |this, _| {
                    this.undo = Some(Undo::Revert(before.profiles));
                });
                if count > 1 {
                    let text = i18n::text_counted("profiles.changed", count, cx);
                    let undo = Some(undo_button(this, cx));
                    toast::show(ToastKind::Info, text, undo, window, cx);
                }
            });
        };
        pick::open(current, give, window, cx);
    }

    fn copy(&mut self, id: ProfileId, engine: EngineId, cx: &mut Context<Self>) {
        let Some(card) = self.lists(cx).profile(id) else {
            return;
        };
        let name = i18n::text_with("profiles.copy_name", "name", card.name.as_str(), cx);
        // A name of a hundred letters leaves no room for "copy".
        let name = ProfileName::new(&name).unwrap_or_else(|_| card.name.clone());
        let request = ProfileClone {
            profile_id: id,
            name,
            engine: Some(engine),
            kind: None,
        };
        let this = cx.weak_entity();
        send(request, cx, move |copy, window, cx| {
            let _ = this.update(cx, |this, cx| {
                this.awaited = Some(copy.id);
                this.show_details(copy.id, true, window, cx);
            });
        });
    }

    fn trash(&mut self, ids: Vec<ProfileId>, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .open_profile(cx)
            .is_some_and(|open| ids.contains(&open))
        {
            self.close_panel(window, cx);
        }
        self.selection.clear();
        let this = cx.weak_entity();
        let request = ProfileTrash {
            profile_ids: ids.clone(),
        };
        send(request, cx, move |changed, window, cx| {
            let _ = this.update(cx, |this, _| this.undo = Some(Undo::Restore(ids)));
            let text = i18n::text_counted("profiles.trashed", changed.count, cx);
            toast::show(
                ToastKind::Info,
                text,
                Some(undo_button(this, cx)),
                window,
                cx,
            );
        });
    }

    fn click(
        &mut self,
        id: ProfileId,
        event: &gpui_kit::ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.list, cx);
        let modifiers = event.modifiers();
        if modifiers.shift {
            self.selection.extend_to(id, &self.ids());
        } else if modifiers.secondary(cx) {
            self.selection.toggle(id);
        } else if self.tab == Tab::Bin {
            self.selection.put_cursor(id);
        } else {
            self.show_details(id, false, window, cx);
        }
        cx.notify();
    }

    fn check(&mut self, id: ProfileId, event: &gpui_kit::ClickEvent, cx: &mut Context<Self>) {
        if event.modifiers().shift {
            self.selection.extend_to(id, &self.ids());
        } else {
            self.selection.toggle(id);
        }
        cx.notify();
    }

    fn on_list_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.ids();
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
                if let Some(id) = self.selection.cursor()
                    && self.tab != Tab::Bin
                {
                    self.show_details(id, false, window, cx);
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
        if let Some(ix) = self.selection.step(step, extend, &ids) {
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
            // The open panel follows the keyboard.
            if matches!(self.panel, Some(Panel::Details(_))) && !extend {
                let list = self.list.clone();
                self.show_details(ids[ix], false, window, cx);
                window.focus(&list, cx);
            }
            cx.notify();
        }
        cx.stop_propagation();
    }

    /// Runs `work` on the chosen profiles, or on the one under the cursor.
    fn run_on_targets(&mut self, work: Work, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.selection.targets(&self.ids());
        self.run(work, ids, window, cx);
    }

    /// Opens the profiles, or closes them if all of them are open.
    fn open_or_close_targets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.selection.targets(&self.ids());
        if self.tab == Tab::Bin {
            return;
        }
        let lists = self.lists(cx);
        let is_open = |id: &ProfileId| lists.session(*id).is_some_and(SessionState::is_active);
        let press = if ids.iter().all(is_open) {
            Press::Close
        } else {
            Press::Open
        };
        self.run(Work::Press(press), ids, window, cx);
    }

    fn pin_targets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.selection.targets(&self.ids());
        let lists = self.lists(cx);
        let all_pinned = ids
            .iter()
            .filter_map(|id| lists.profile(*id))
            .all(|card| card.pinned);
        self.run(Work::Pin(!all_pinned), ids, window, cx);
    }

    fn copy_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.selection.targets(&self.ids());
        if let [id] = ids[..]
            && let Some(card) = self.lists(cx).profile(id)
        {
            let engine = card.engine.clone();
            self.run(Work::Copy(engine), ids, window, cx);
        }
    }
}

/// The button of a toast that takes the change back.
fn undo_button(screen: gpui_kit::WeakEntity<ProfilesScreen>, cx: &App) -> (SharedString, Callback) {
    let run: Callback = Rc::new(move |_, cx| {
        let _ = screen.update(cx, ProfilesScreen::take_back);
    });
    (i18n::text("profiles.undo", cx), run)
}

/// Asks with the number of profiles and the space they take.
pub fn ask_to_purge(ids: Vec<ProfileId>, window: &mut Window, cx: &mut App) {
    let size = Ui::global(cx).core.call(ProfileDataSize {
        profile_ids: ids.clone(),
    });
    window
        .spawn(cx, async move |cx| {
            // Without the size the question is still a question.
            let bytes = size.await.map_or(0, |size| size.bytes);
            let _ = cx.update(|window, cx| {
                let question = Question {
                    title: i18n::text_counted("profiles.purge_title", ids.len(), cx),
                    text: i18n::text_with(
                        "profiles.purge_text",
                        "size",
                        &i18n::file_size(bytes, cx),
                        cx,
                    ),
                    yes: i18n::text("profiles.purge_yes", cx),
                };
                let everything = entries::lists(cx).bin.len() == ids.len();
                let purge = move |_: &mut Window, cx: &mut App| {
                    if everything {
                        send(TrashEmpty {}, cx, tell_about_kept);
                    } else {
                        let profile_ids = ids.clone();
                        send(ProfilePurge { profile_ids }, cx, tell_about_kept);
                    }
                };
                confirm::ask(question, purge, window, cx);
            });
        })
        .detach();
}

/// Profiles whose files are in use stay; the person should know why they are still there.
fn tell_about_kept(purged: Purged, _: &mut Window, cx: &mut App) {
    if purged.kept > 0 {
        let text = i18n::text_counted("profiles.purge_kept", purged.kept, cx);
        // Not from inside the window: telling an error opens it by itself.
        cx.defer(move |cx| window::tell_error(&text, cx));
    }
}

impl Render for ProfilesScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let width = window.viewport_size().width;
        let open = self.panel.is_some();
        // A panel that leaves the list too little room lies over it.
        let beside = open && width - metrics::SIDE_PANEL >= metrics::BESIDE_PANEL;
        let room = if beside {
            width - metrics::SIDE_PANEL
        } else {
            width
        };
        let panel = self.panel.as_ref().map(|panel| {
            let content = match panel {
                Panel::Details(details) => details.clone().into_any_element(),
                Panel::Create => self.create.clone().into_any_element(),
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
            .key_context(PROFILES)
            .on_action(cx.listener(|this, _: &NewProfile, window, cx| {
                this.show_create(window, cx);
            }))
            .on_action(cx.listener(|this, _: &UndoChange, _, cx| this.take_back(cx)))
            .on_action(|_: &OpenFile, window, cx| transfer::choose_file(window, cx))
            .on_drop(|files: &ExternalPaths, window, cx| {
                let ours = files.paths().iter().find(|path| transfer::is_ours(path));
                if let Some(path) = ours {
                    transfer::open_file(path.clone(), window, cx);
                }
            })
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
                    .child(self.page_bar(beside || width < px(1100.), cx))
                    .children(self.query_line(cx))
                    .child(self.list(beside, room, cx))
                    .children(self.chosen_bar(cx)),
            )
            .children(panel)
    }
}
