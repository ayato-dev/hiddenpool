//! The page with the profiles: tabs of groups, the search, the list, the bar of the chosen
//! ones and the window about one of them.

mod bar;
mod list;

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, Entity, ExternalPaths, FocusHandle,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, ScrollHandle, ScrollStrategy,
    SharedString, Styled as _, Subscription, Task, UniformListScrollHandle, Window, div, px,
};
use hp_domain::ProfileId;
use hp_domain::command::profiles::{ProfileBulkUpdate, ProfileClone, ProfileRestore, ProfileTrash};
use hp_domain::profile::{EngineId, ProfileCard, ProfileName};
use hp_domain::query::{Names, ProfileQuery, QueryError};
use hp_domain::session::SessionState;
use hp_domain::settings::ListOrder;
use hp_ui::components::Callback;
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::metrics;

use super::create::{Create, Ended};
use super::details::{Details, Page};
use super::opening::{self, Press};
use super::rows::{Rows, Tab};
use super::store::{Asked, Changed, Lists, ProfilesStore};
use super::undo::{self, Undo};
use super::view;
use super::{entries, fingerprint, gate, password, presets, purge, send};
use crate::ui::actions::{NewProfile, OpenFile, PROFILES, UndoChange};
use crate::ui::card::{OpensCards, card};
use crate::ui::cookies;
use crate::ui::extensions;
use crate::ui::list_page::ChoosesRows;
use crate::ui::proxies::{self, pick};
use crate::ui::selection::Selection;
use crate::ui::transfer;
use crate::ui::{Ui, engines, exchange, i18n};

/// The search waits this long for the next letter.
const TYPING: Duration = Duration::from_millis(120);

/// Where the window of a profile opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Door {
    Front,
    /// With the name ready to be written over.
    Name,
    Fingerprint,
}

/// Something to do with profiles.
#[derive(Debug, Clone)]
pub enum Work {
    Open,
    Rename,
    /// Everything about its fingerprint.
    Fingerprint,
    /// A copy on this engine.
    Copy(EngineId),
    Press(Press),
    Pin(bool),
    CopyId,
    NewFingerprint,
    /// The device of a preset.
    Preset,
    GiveProxy,
    Extensions,
    UpdateBrowser,
    Password(password::Work),
    Cookies(cookies::Work),
    Export,
    Trash,
    Restore,
    Purge,
}

impl Work {
    /// What is in the bin can only be brought back or deleted for good.
    fn is_for_bin(&self) -> bool {
        matches!(self, Self::Restore | Self::Purge | Self::CopyId)
    }
}

/// What is open over the page.
pub enum Opened {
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
    opened: Option<Opened>,
    /// Keeps what was typed while its window is closed.
    create: Entity<Create>,
    /// Profiles that wait for a word of the person.
    unasked: Vec<ProfileId>,
    /// Tells when there is room to ask for it.
    dialogs: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl OpensCards for ProfilesScreen {
    type Card = Opened;

    fn opened(&mut self) -> (&mut Option<Opened>, &FocusHandle) {
        (&mut self.opened, &self.list)
    }
}

impl ChoosesRows for ProfilesScreen {
    type Row = ProfileId;

    fn rows(&self) -> Vec<ProfileId> {
        self.rows.ids().collect()
    }

    fn selection(&self) -> &Selection<ProfileId> {
        &self.selection
    }

    fn selection_mut(&mut self) -> &mut Selection<ProfileId> {
        &mut self.selection
    }

    fn list(&self) -> (&FocusHandle, &UniformListScrollHandle) {
        (&self.list, &self.scroll)
    }

    /// What is in the bin has no window.
    fn open_row(&mut self, id: ProfileId, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab == Tab::Bin {
            self.selection.put_cursor(id);
        } else {
            self.show_details(id, Door::Front, window, cx);
        }
    }
}

impl ProfilesScreen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).profiles.clone();
        let settings = Ui::global(cx).settings.clone();
        let wanted = Ui::global(cx).wanted_profiles.clone();
        let proxies = Ui::global(cx).proxies.clone();
        let extensions = Ui::global(cx).extensions.clone();
        let engines = Ui::global(cx).engines.clone();
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text("profiles.search", cx)));
        let close = Self::closer(cx);
        let create = cx.new(|cx| Create::new(close, window, cx));
        let subscriptions = vec![
            cx.subscribe(&store, |this, _, _: &Changed, cx| {
                this.close_after_one_that_is_gone(cx);
                this.choose_rows(cx);
            }),
            // The rows tell more of a profile at work than whether it is open.
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.subscribe_in(&store, window, |this, _, asked: &Asked, window, cx| {
                let new = asked.0.iter().filter(|id| !this.unasked.contains(id));
                let new: Vec<ProfileId> = new.copied().collect();
                this.unasked.extend(new);
                this.ask_next(window, cx);
            }),
            cx.observe_in(&wanted, window, |this, wanted, window, cx| {
                if let Some(query) = wanted.update(cx, |wanted, _| wanted.take()) {
                    this.open_tab(Tab::All, cx);
                    this.search_for(&query, window, cx);
                }
            }),
            // The flags of the rows are those of their proxies.
            cx.observe(&proxies, |_, _, cx| cx.notify()),
            cx.subscribe(&proxies, |this, _, _: &proxies::Changed, cx| {
                this.search_again(cx);
            }),
            cx.subscribe(&extensions, |this, _, _: &extensions::Changed, cx| {
                this.search_again(cx);
            }),
            // Profiles may wait for their browser, and a new one tells how far it is.
            cx.observe(&engines, |_, _, cx| cx.notify()),
            cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.typing = cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(TYPING).await;
                        // The page goes with the window.
                        let _ = this.update(cx, Self::apply_search);
                    });
                }
            }),
            cx.subscribe_in(&create, window, |this, create, event, window, cx| {
                // The person may have gone on to another window meanwhile.
                let is_open = matches!(this.opened, Some(Opened::Create));
                let cards = match event {
                    Ended::Created(cards) => cards,
                    Ended::Refused(error) if is_open => {
                        return create.update(cx, |create, cx| create.refuse(error, cx));
                    }
                    Ended::Refused(error) => {
                        let error = error.clone();
                        return cx.defer(move |cx| exchange::refuse(&error, cx));
                    }
                };
                let Some(first) = cards.first() else { return };
                this.awaited = Some(first.id);
                if is_open {
                    // Ready for the next `Ctrl+N` or for a start with the keyboard.
                    this.close_card(window, cx);
                    this.selection.put_cursor(first.id);
                }
                tell_about_new(cards, window, cx);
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
            opened: None,
            create,
            unasked: Vec::new(),
            dialogs: None,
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

    #[cfg(all(test, feature = "test-support"))]
    pub fn open_bin(&mut self, cx: &mut Context<Self>) {
        self.open_tab(Tab::Bin, cx);
    }

    /// The fingerprint of the first profile that passes for such a device.
    #[cfg(feature = "test-support")]
    pub fn pretend_fingerprint(
        &mut self,
        device: hp_domain::identity::DeviceKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<ProfileId> {
        let id = (0..self.rows.len())
            .filter_map(|ix| self.rows.get(ix))
            .find(|card| card.device == device)?
            .id;
        self.show_details(id, Door::Fingerprint, window, cx);
        Some(id)
    }

    /// The window for a new profile, to do something in it for pictures.
    #[cfg(feature = "test-support")]
    pub fn pretend_create(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Create> {
        self.show_create(window, cx);
        self.create.clone()
    }

    /// Nothing is here yet, so there is nothing to look for either.
    fn is_new(&self, cx: &App) -> bool {
        let lists = self.lists(cx);
        lists.profiles.is_empty() && lists.groups.is_empty() && lists.bin.is_empty()
    }

    /// Where the keyboard is at home on this page.
    pub fn home(&self) -> &FocusHandle {
        &self.list
    }

    fn lists<'a>(&self, cx: &'a App) -> &'a Lists {
        self.store.read(cx).lists()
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
        let names = if query.is_empty() {
            Names::default()
        } else {
            let ui = Ui::global(cx);
            let (proxies, extensions) = (ui.proxies.read(cx), ui.extensions.read(cx));
            Names::new(
                &lists.groups,
                &lists.stages,
                proxies.cards(),
                extensions.cards(),
                extensions.sets().to_vec(),
            )
        };
        self.order = view::settings(cx).order;
        let order = self.order;
        let rows =
            cx.background_spawn(async move { Rows::choose(&lists, &names, tab, &query, order) });
        self.choosing_rows = cx.spawn(async move |this, cx| {
            let rows = rows.await;
            let _ = this.update(cx, |this, cx| {
                this.rows = rows;
                let ids = this.rows();
                this.selection.keep_only(&ids);
                if let Some(ix) = this.awaited.and_then(|id| this.rows.place_of(id)) {
                    this.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
                    this.awaited = None;
                }
                cx.notify();
            });
        });
    }

    /// The things of a profile that live on other pages are not what they were. Only the search
    /// knows them by their names.
    fn search_again(&mut self, cx: &mut Context<Self>) {
        if !self.query.is_empty() {
            self.choose_rows(cx);
        }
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
        self.opened = Some(Opened::Create);
        cx.notify();
    }

    fn show_details(
        &mut self,
        id: ProfileId,
        door: Door,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let menu = entries::in_window(cx.weak_entity(), id);
        let close = Self::closer(cx);
        let details = cx.new(|cx| Details::new(id, menu, close, window, cx));
        details.update(cx, |details, cx| match door {
            Door::Front => {}
            Door::Name => details.rename(window, cx),
            Door::Fingerprint => details.turn_to(Page::Fingerprint, cx),
        });
        self.opened = Some(Opened::Details(details));
        self.selection.put_cursor(id);
        cx.notify();
    }

    /// A profile that is not in the list any more leaves no empty window behind.
    fn close_after_one_that_is_gone(&mut self, cx: &App) {
        let is_gone = |id| self.lists(cx).profile(id).is_none();
        if self.open_profile(cx).is_some_and(is_gone) {
            self.opened = None;
        }
    }

    /// Asks about the profiles that did not open. One question at a time: the next one waits until
    /// nothing else is asked.
    fn ask_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lists = self.lists(cx);
        // Somebody may have answered already, or closed the profile.
        self.unasked.retain(|id| gate::is_asked(lists.session(*id)));
        if !self.unasked.is_empty() && !window.has_active_dialog(cx) {
            let asked = gate::ask(&self.unasked, window, cx);
            self.unasked.retain(|id| !asked.contains(id));
        }
        let root = window.root::<Root>().flatten();
        let root = root.filter(|_| !self.unasked.is_empty());
        self.dialogs = root.map(|root| {
            cx.observe_in(&root, window, |_, _, window, cx| {
                // Whoever has closed a dialog may be about to open the next one.
                cx.defer_in(window, Self::ask_next);
            })
        });
    }

    /// The profile the open window is about.
    fn open_profile(&self, cx: &App) -> Option<ProfileId> {
        match &self.opened {
            Some(Opened::Details(details)) => Some(details.read(cx).id()),
            _ => None,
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
            Work::Open => self.show_details(first, Door::Front, window, cx),
            Work::Rename => self.show_details(first, Door::Name, window, cx),
            Work::Fingerprint => self.show_details(first, Door::Fingerprint, window, cx),
            Work::Copy(engine) => self.copy(first, engine, cx),
            Work::Pin(pinned) => undo::change_all(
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
            Work::NewFingerprint => fingerprint::renew(&ids, window, cx),
            Work::Preset => presets::choose_for(ids, window, cx),
            Work::GiveProxy => self.give_proxy(ids, window, cx),
            Work::Extensions => extensions::for_profiles(ids, window, cx),
            Work::UpdateBrowser => engines::update(&ids, window, cx),
            Work::Password(work) => password::run(work, ids, window, cx),
            Work::Cookies(work) => cookies::run(work, first, window, cx),
            Work::Export => transfer::ask_to_export(ids, window, cx),
            Work::Trash => Self::trash(ids, cx),
            Work::Restore => {
                let this = cx.weak_entity();
                send(ProfileRestore { profile_ids: ids }, cx, move |_, _, cx| {
                    undo::forget(cx);
                    let _ = this.update(cx, Self::choose_none);
                });
            }
            Work::Purge => purge::ask(ids, window, cx),
        }
    }

    /// The same proxy for all, or one of the pasted for each, with a way back.
    fn give_proxy(&self, ids: Vec<ProfileId>, window: &mut Window, cx: &mut Context<Self>) {
        let lists = self.lists(cx);
        let current = match ids[..] {
            [id] => lists.profile(id).map(|card| card.route_id),
            _ => None,
        };
        pick::open(current, gate::give(ids, |_, _| {}), window, cx);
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
                let id = copy.id;
                this.store.update(cx, |store, cx| {
                    store.keep_nothing();
                    store.learn(vec![copy], cx);
                });
                this.awaited = Some(id);
                this.show_details(id, Door::Name, window, cx);
            });
        });
    }

    /// The window about one of them closes when the profile is gone from the list.
    fn trash(ids: Vec<ProfileId>, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let request = ProfileTrash {
            profile_ids: ids.clone(),
        };
        send(request, cx, move |changed, window, cx| {
            let undo = Undo::restore(ids);
            undo.keep(cx);
            let _ = this.update(cx, Self::choose_none);
            let text = i18n::text_counted("profiles.trashed", changed.count, cx);
            let undo = Some(undo.button(cx));
            toast::show(ToastKind::Info, text, undo, window, cx);
        });
    }

    /// Runs `work` on the chosen profiles, or on the one under the cursor.
    fn run_on_targets(&mut self, work: Work, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab != Tab::Bin || work.is_for_bin() {
            self.run(work, self.targets(), window, cx);
        }
    }

    /// Opens the profiles, or closes them if all of them are open.
    fn open_or_close_targets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lists = self.lists(cx);
        let is_open = |id: &ProfileId| lists.session(*id).is_some_and(SessionState::is_active);
        let press = if self.targets().iter().all(is_open) {
            Press::Close
        } else {
            Press::Open
        };
        self.run_on_targets(Work::Press(press), window, cx);
    }

    fn pin_targets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lists = self.lists(cx);
        let targets = self.targets();
        let mut cards = targets.iter().filter_map(|id| lists.profile(*id));
        let all_pinned = cards.all(|card| card.pinned);
        self.run_on_targets(Work::Pin(!all_pinned), window, cx);
    }

    fn copy_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let [id] = self.targets()[..]
            && let Some(card) = self.lists(cx).profile(id)
        {
            let engine = card.engine.clone();
            self.run_on_targets(Work::Copy(engine), window, cx);
        }
    }
}

impl Render for ProfilesScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = window.viewport_size().width;
        let room = width - metrics::MENU - metrics::GAP * 3. - metrics::ISLAND_SPACE * 2.;
        let opened = self.opened.as_ref().map(|opened| {
            let (id, name, content) = match opened {
                Opened::Details(details) => {
                    let shown = details.read(cx);
                    // Another profile is another window.
                    let id: SharedString = format!("profile-card-{}", shown.id()).into();
                    (id, shown.name(cx), details.clone().into_any_element())
                }
                Opened::Create => {
                    let name = i18n::text("profiles.new", cx);
                    (
                        "new-profile-card".into(),
                        name,
                        self.create.clone().into_any_element(),
                    )
                }
            };
            card(id, name, content, Self::closer(cx))
        });
        let list = self.list_or_nothing(room, window, cx);
        div()
            .key_context(PROFILES)
            .on_action(cx.listener(|this, _: &NewProfile, window, cx| {
                this.show_create(window, cx);
            }))
            .on_action(cx.listener(|this, _: &UndoChange, _, cx| {
                this.store.update(cx, ProfilesStore::undo);
            }))
            .on_action(|_: &OpenFile, window, cx| transfer::choose_file(window, cx))
            .on_drop(|files: &ExternalPaths, window, cx| {
                let ours = files.paths().iter().find(|path| transfer::is_ours(path));
                if let Some(path) = ours {
                    transfer::open_file(path.clone(), window, cx);
                }
            })
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(metrics::GAP)
            .child(self.head(cx))
            .children((!self.is_new(cx)).then(|| self.finder(width < px(1140.), cx)))
            .children(self.query_line(cx))
            .child(list)
            .children(opened)
    }
}

/// Says that the profiles are there and offers the next step: to download their browser, or to
/// open the only one.
fn tell_about_new(cards: &[ProfileCard], window: &mut Window, cx: &mut App) {
    if let Some(version) = engines::missing_for(&cards.iter().collect::<Vec<_>>(), cx).pop() {
        let why = i18n::text("missing_browser.needed", cx);
        engines::offer(version, Some(why), |_, _, _| {}, window, cx);
        return;
    }
    let open = match cards {
        [card] => {
            let id = card.id;
            let open: Callback = Rc::new(move |_, cx| opening::press(Press::Open, vec![id], cx));
            Some((i18n::text("profiles.launch", cx), open))
        }
        _ => None,
    };
    let text = i18n::text_counted("profiles.made", cards.len(), cx);
    toast::show(ToastKind::Info, text, open, window, cx);
}
