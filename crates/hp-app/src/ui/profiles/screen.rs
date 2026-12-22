//! The page with the profiles: tabs of groups, the search, the list, the bar of the chosen
//! ones and the panel on the right.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, FocusHandle,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, Role,
    ScrollHandle, ScrollStrategy, SharedString, StatefulInteractiveElement as _, Styled,
    Subscription, Task, UniformListScrollHandle, Window, div, px, uniform_list,
};
use hp_domain::ProfileId;
use hp_domain::command::profiles::{
    ProfileBulkUpdate, ProfileClone, ProfileDataSize, ProfilePurge, ProfileRestore, ProfileRevert,
    ProfileTrash, Purged, TrashEmpty,
};
use hp_domain::profile::{EngineId, ProfileCard, ProfileName};
use hp_domain::query::{ProfileQuery, QueryError, QueryErrorKind};
use hp_domain::session::SessionState;
use hp_ui::components::Callback;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::cell_list::{CellList, ListItem, ListLook};
use hp_ui::components::empty_state::EmptyState;
use hp_ui::components::icon_cell::IconCell;
use hp_ui::components::list_row::{ListRow, RowState};
use hp_ui::components::menu::{Entries, MenuCell, MenuEntry, context_menu};
use hp_ui::components::search_field::SearchField;
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{Beast, BeastPicture, Icon, PixelIcon, TextRole, TextStyled as _, metrics, tokens};

use super::create::{Create, Created};
use super::details::Details;
use super::labels::{self, List};
use super::opening::{self, Press};
use super::rows::{Rows, Tab};
use super::selection::{Selection, Step};
use super::store::{Changed, Lists, ProfilesStore, Reading};
use super::{browser, entries, fingerprint, send};
use crate::ui::actions::{
    ChooseAll, CopyProfile, CopyProfileId, LaunchProfile, NewProfile, PROFILE_LIST, PROFILES,
    PinProfile, RenameProfile, TrashProfile, UndoChange,
};
use crate::ui::confirm::{self, Question};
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
    choosing_rows: Task<()>,
    selection: Selection,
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
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text("profiles.search", cx)));
        let create = cx.new(|cx| Create::new(window, cx));
        let subscriptions = vec![
            cx.subscribe(&store, |this, _, _: &Changed, cx| this.choose_rows(cx)),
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
        let rows = cx.background_spawn(async move { Rows::choose(&lists, tab, &query) });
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
            Work::Trash => self.trash(ids, window, cx),
            Work::Restore => {
                self.selection.clear();
                send(ProfileRestore { profile_ids: ids }, cx, |_, _, _| {});
            }
            Work::Purge => ask_to_purge(ids, window, cx),
        }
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

fn explain_query(problem: &QueryError, cx: &App) -> SharedString {
    match &problem.kind {
        QueryErrorKind::UnknownField {
            field,
            suggestion: Some(suggestion),
        } => i18n::locale(cx)
            .fill(
                "query.did_you_mean",
                &[("field", field), ("suggestion", suggestion)],
            )
            .into(),
        QueryErrorKind::UnknownField { field, .. } => {
            i18n::text_with("query.unknown_field", "field", field, cx)
        }
        QueryErrorKind::BadValue {
            field,
            value,
            allowed,
        } => i18n::locale(cx)
            .fill(
                "query.bad_value",
                &[
                    ("field", field),
                    ("value", value),
                    ("allowed", &allowed.join(", ")),
                ],
            )
            .into(),
        QueryErrorKind::BadDate(value) => i18n::text_with("query.bad_date", "value", value, cx),
        QueryErrorKind::UnclosedQuote => i18n::text("query.quote", cx),
    }
}

/// What is on the bar above the list.
impl ProfilesScreen {
    fn tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let lists = self.lists(cx);
        let count_in = |tab: Tab| {
            let count = lists.profiles.iter().filter(|card| match tab {
                Tab::Group(id) => card.group_id == Some(id),
                Tab::Loose => card.group_id.is_none(),
                Tab::All | Tab::Bin => true,
            });
            i18n::number(count.count(), cx).into()
        };
        let item = |label: SharedString, count: SharedString| ListItem {
            label,
            count: Some(count),
            ..ListItem::default()
        };
        let mut tabs = vec![(
            Tab::All,
            item(i18n::text("profiles.all", cx), count_in(Tab::All)),
        )];
        for group in lists.groups.iter() {
            let tab = Tab::Group(group.id);
            let mut item = item(group.name.to_string().into(), count_in(tab));
            item.color = Some(super::label_color(group.color, cx));
            tabs.push((tab, item));
        }
        if !lists.groups.is_empty() {
            let label = i18n::text("groups.none", cx);
            tabs.push((Tab::Loose, item(label, count_in(Tab::Loose))));
        }
        if !lists.bin.is_empty() || self.tab == Tab::Bin {
            let count = i18n::number(lists.bin.len(), cx).into();
            tabs.push((Tab::Bin, item(i18n::text("profiles.bin", cx), count)));
        }
        let current = tabs.iter().position(|(tab, _)| *tab == self.tab);
        let (places, items): (Vec<Tab>, Vec<ListItem>) = tabs.into_iter().unzip();
        let this = cx.entity();
        // Known since the last frame, which is enough: the tabs change rarely.
        let hidden = self.tabs_scroll.max_offset().x > px(0.);
        let all_tabs = hidden.then(|| self.tabs_menu(&places, &items, cx));
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .child(
                CellList::new(
                    "groups",
                    i18n::text("groups.title", cx),
                    ListLook::Tabs,
                    &self.tabs,
                    move |ix, _, cx| this.update(cx, |this, cx| this.open_tab(places[ix], cx)),
                )
                .items(items)
                .current(current)
                .scroll(&self.tabs_scroll),
            )
            .children(all_tabs)
            .child(
                div()
                    .flex_none()
                    .when(hidden, Styled::border_l_1)
                    .border_r_1()
                    .border_color(tokens(cx).line.cell)
                    .child(IconCell::new(
                        "edit-groups",
                        Icon::Plus,
                        i18n::text("groups.edit", cx),
                        |window, cx| labels::open(List::Groups, window, cx),
                    )),
            )
    }

    /// Every tab by name, for the time when they do not fit into the bar.
    fn tabs_menu(
        &self,
        places: &[Tab],
        items: &[ListItem],
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let this = cx.entity();
        let open = self.tab;
        let tabs: Vec<(Tab, ListItem)> =
            places.iter().copied().zip(items.iter().cloned()).collect();
        let entries: Entries = Rc::new(move |_| {
            tabs.iter()
                .cloned()
                .enumerate()
                .map(|(ix, (tab, item))| {
                    let this = this.clone();
                    let entry = MenuEntry::item(item.label, move |_, cx| {
                        this.update(cx, |this, cx| {
                            this.open_tab(tab, cx);
                            this.tabs_scroll.scroll_to_item(ix);
                        });
                    })
                    .chosen(tab == open);
                    match item.color {
                        Some(color) => entry.color(color),
                        None => entry,
                    }
                })
                .collect()
        });
        let name = i18n::text("profiles.all_tabs", cx);
        div()
            .flex_none()
            .border_l_1()
            .border_color(tokens(cx).line.cell)
            .child(
                MenuCell::icon("all-tabs", name, Icon::Down, entries)
                    .size(px(44.), metrics::PAGE_BAR - px(1.)),
            )
    }

    fn page_bar(&self, narrow: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let this = cx.entity();
        let search = div()
            .flex()
            .flex_none()
            .h_full()
            .border_l_1()
            .border_color(t.line.cell)
            .child(SearchField::new(
                &self.search,
                i18n::text("profiles.search", cx),
            ));
        let instead_of_tabs = narrow && (self.searching || !self.query.is_empty());
        div()
            .flex()
            .flex_none()
            .h(metrics::PAGE_BAR)
            .border_b_1()
            .border_color(t.line.cell)
            .map(|bar| {
                if instead_of_tabs {
                    let this = this.clone();
                    bar.child(search.flex_1()).child(IconCell::new(
                        "end-search",
                        Icon::Close,
                        i18n::text("profiles.end_search", cx),
                        move |window, cx| {
                            this.update(cx, |this, cx| this.end_search(window, cx));
                        },
                    ))
                } else if narrow {
                    let this = this.clone();
                    bar.child(self.tabs(cx)).child(
                        IconCell::new(
                            "search",
                            Icon::Search,
                            i18n::text("profiles.search", cx),
                            move |window, cx| {
                                this.update(cx, |this, cx| this.focus_search(window, cx));
                            },
                        )
                        .large(),
                    )
                } else {
                    bar.child(self.tabs(cx)).child(search.w(px(270.)))
                }
            })
            .child(if self.tab == Tab::Bin {
                Action::new(
                    "empty-bin",
                    i18n::text("profiles.empty_bin", cx),
                    ActionLook::Quiet,
                    move |window, cx| {
                        let everything: Vec<ProfileId> =
                            entries::lists(cx).bin.iter().map(|card| card.id).collect();
                        if !everything.is_empty() {
                            ask_to_purge(everything, window, cx);
                        }
                    },
                )
            } else {
                Action::new(
                    "new-profile",
                    i18n::text("profiles.new", cx),
                    ActionLook::Main,
                    move |window, cx| {
                        this.update(cx, |this, cx| this.show_create(window, cx));
                    },
                )
                .icon(Icon::Plus)
            })
    }

    /// Why the query was not understood.
    fn query_line(&self, cx: &App) -> Option<impl IntoElement> {
        let t = tokens(cx);
        let problem = self.query_problem.as_ref()?;
        Some(
            div()
                .flex_none()
                .px(metrics::CELL)
                .py(px(10.))
                .border_b_1()
                .border_color(t.line.cell)
                .bg(t.signal.bg)
                .text_role(TextRole::Small)
                .text_color(t.signal.fg)
                .child(explain_query(problem, cx)),
        )
    }
}

/// The list and what stands in its place.
impl ProfilesScreen {
    /// The keys work here even while there are no rows.
    fn list(&self, beside: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let content = if self.rows.is_empty() {
            self.nothing(cx)
        } else {
            self.rows(beside, cx).into_any_element()
        };
        div()
            .id("profile-list")
            .track_focus(&self.list)
            .key_context(PROFILE_LIST)
            .role(Role::ListBox)
            .aria_label(i18n::text("section.profiles", cx))
            .on_key_down(cx.listener(Self::on_list_key))
            .on_action(cx.listener(|this, _: &RenameProfile, window, cx| {
                this.run_on_targets(Work::Rename, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CopyProfile, window, cx| {
                this.copy_target(window, cx);
            }))
            .on_action(cx.listener(|this, _: &LaunchProfile, window, cx| {
                this.open_or_close_targets(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PinProfile, window, cx| {
                this.pin_targets(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CopyProfileId, window, cx| {
                this.run_on_targets(Work::CopyId, window, cx);
            }))
            .on_action(cx.listener(|this, _: &TrashProfile, window, cx| {
                let work = if this.tab == Tab::Bin {
                    Work::Purge
                } else {
                    Work::Trash
                };
                this.run_on_targets(work, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ChooseAll, _, cx| {
                let ids = this.ids();
                this.selection.choose_all(&ids);
                cx.notify();
            }))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(content)
    }

    fn rows(&self, beside: bool, cx: &mut Context<Self>) -> impl IntoElement {
        uniform_list(
            "profiles",
            self.rows.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                let choosing = !this.selection.is_empty();
                let open = this.open_profile(cx);
                let keyboard = this.list.is_focused(window) && window.last_input_was_keyboard();
                range
                    .filter_map(|ix| this.rows.get(ix).cloned())
                    .map(|card| {
                        let state = RowState {
                            checked: this.selection.contains(card.id),
                            choosing,
                            open: open == Some(card.id),
                            under_cursor: keyboard && this.selection.cursor() == Some(card.id),
                        };
                        this.row(&card, state, beside, cx)
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full()
    }

    fn row(
        &self,
        card: &ProfileCard,
        state: RowState,
        beside: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = tokens(cx);
        let id = card.id;
        let this = cx.entity();
        let lists = self.lists(cx);
        let id_text = id.to_string();
        let session = lists.session(id);
        // The beast of an open profile has its eyes open.
        let awake = matches!(session, Some(SessionState::Running { .. }));
        let beast = BeastPicture::new(Beast::from_id(&id_text), metrics::BEAST_ROW, awake);
        let button = opening::button(session);
        let (on_click, on_check) = (this.clone(), this.clone());
        let row = ListRow::new(
            id_text,
            card.name.to_string(),
            beast,
            state,
            move |event, window, cx| {
                on_click.update(cx, |this, cx| this.click(id, event, window, cx));
            },
            move |event, _, cx| on_check.update(cx, |this, cx| this.check(id, event, cx)),
        )
        .detail(browser(card))
        .trouble(opening::trouble(session, cx))
        .when(card.pinned, |row| {
            row.mark(
                div()
                    .text_color(t.text.tertiary)
                    .child(PixelIcon::new(Icon::Pin, metrics::ICON_SMALL)),
            )
        });
        let label = |name: String, color| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(hp_ui::components::swatch(super::label_color(color, cx)))
                .child(div().truncate().child(name))
        };
        let cell = |width: f32| {
            div()
                .flex_none()
                .w(px(width))
                .pr(px(16.))
                .text_role(TextRole::Body)
                .text_color(t.text.secondary)
        };
        let group = card.group_id.and_then(|id| lists.group(id));
        let stage = card.stage_id.and_then(|id| lists.stage(id));
        let row = row
            .when(!beside && !matches!(self.tab, Tab::Group(_)), |row| {
                row.child(
                    cell(170.)
                        .children(group.map(|group| label(group.name.to_string(), group.color))),
                )
            })
            .child(
                cell(150.).children(stage.map(|stage| label(stage.name.to_string(), stage.color))),
            );
        let row = if self.tab == Tab::Bin {
            row.end(
                Icon::Undo,
                i18n::text("profiles.restore", cx),
                move |window, cx| {
                    this.update(cx, |this, cx| {
                        this.run(Work::Restore, vec![id], window, cx);
                    });
                },
            )
        } else {
            row.end(button.icon, i18n::text(button.label, cx), move |_, cx| {
                opening::press(button.press, vec![id], cx);
            })
        };
        // The menu is about the chosen rows if this one is among them.
        let ids = if state.checked {
            self.selection.targets(&self.ids())
        } else {
            vec![id]
        };
        let menu = entries::profiles(&cx.entity(), ids);
        context_menu(
            div()
                .id(SharedString::from(format!("menu-{id}")))
                .child(row),
            menu,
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
                return EmptyState::new(
                    i18n::text("profiles.failed", cx),
                    window::explain(error, cx),
                )
                .action(i18n::text("profiles.try_again", cx), move |_, cx| {
                    store.update(cx, ProfilesStore::refresh);
                })
                .into_any_element();
            }
            Reading::Done => {}
        }
        if !self.query.is_empty() {
            return EmptyState::new(i18n::text("profiles.not_found", cx), "")
                .action(i18n::text("profiles.show_all", cx), move |window, cx| {
                    this.update(cx, |this, cx| this.end_search(window, cx));
                })
                .into_any_element();
        }
        if self.tab == Tab::Bin {
            return EmptyState::new(i18n::text("profiles.bin_empty", cx), "").into_any_element();
        }
        let title = if self.tab == Tab::All {
            "empty.profiles"
        } else {
            "profiles.group_empty"
        };
        EmptyState::new(i18n::text(title, cx), "")
            .action(i18n::text("profiles.new", cx), move |window, cx| {
                this.update(cx, |this, cx| this.show_create(window, cx));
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
        let ids = self.selection.targets(&self.ids());
        let in_bin = self.tab == Tab::Bin;
        let lists = self.lists(cx);
        let all_open = ids
            .iter()
            .all(|id| lists.session(*id).is_some_and(SessionState::is_active));
        let work = |id: &'static str, label: &str, icon: Icon, work: Work| {
            let (this, ids) = (this.clone(), ids.clone());
            div()
                .flex_none()
                .border_l_1()
                .border_color(t.line.cell)
                .child(
                    Action::new(
                        id,
                        i18n::text(label, cx),
                        ActionLook::Quiet,
                        move |window, cx| {
                            this.update(cx, |this, cx| {
                                this.run(work.clone(), ids.clone(), window, cx);
                            });
                        },
                    )
                    .icon(icon),
                )
        };
        let more = MenuCell::new(
            "chosen-more",
            i18n::text("profiles.more", cx),
            div()
                .text_role(TextRole::BodyStrong)
                .child(i18n::text("profiles.more", cx)),
            entries::profiles(&this, ids.clone()),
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
                .map(|bar| {
                    if in_bin {
                        bar.child(work(
                            "chosen-restore",
                            "profiles.restore",
                            Icon::Undo,
                            Work::Restore,
                        ))
                        .child(work(
                            "chosen-purge",
                            "profiles.purge",
                            Icon::Bin,
                            Work::Purge,
                        ))
                    } else {
                        bar.child(work(
                            "chosen-press",
                            if all_open {
                                "profiles.close"
                            } else {
                                "profiles.launch"
                            },
                            if all_open { Icon::Stop } else { Icon::Play },
                            Work::Press(if all_open { Press::Close } else { Press::Open }),
                        ))
                        .child(
                            div()
                                .flex_none()
                                .border_l_1()
                                .border_color(t.line.cell)
                                .child(more),
                        )
                        .child(work(
                            "chosen-trash",
                            "profiles.trash",
                            Icon::Bin,
                            Work::Trash,
                        ))
                    }
                })
                .child(
                    div()
                        .flex_none()
                        .border_l_1()
                        .border_color(t.line.cell)
                        .child(IconCell::new(
                            "choose-none",
                            Icon::Close,
                            i18n::text("profiles.choose_none", cx),
                            move |_, cx| {
                                clear.update(cx, |this, cx| {
                                    this.selection.clear();
                                    cx.notify();
                                });
                            },
                        )),
                ),
        )
    }
}

impl Render for ProfilesScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let width = window.viewport_size().width;
        let open = self.panel.is_some();
        // A panel that leaves the list too little room lies over it.
        let beside = open && width - metrics::SIDE_PANEL >= metrics::BESIDE_PANEL;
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
                    .child(self.list(beside, cx))
                    .children(self.chosen_bar(cx)),
            )
            .children(panel)
    }
}
