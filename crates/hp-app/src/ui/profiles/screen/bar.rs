//! The bar of the page: tabs, the search and the main button.

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{App, Context, IntoElement, ParentElement as _, SharedString, Styled, div, px};
use hp_domain::ProfileId;
use hp_domain::profile::ProfileCard;
use hp_domain::query::{QueryError, QueryErrorKind};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::cell_list::{CellList, ListItem, ListLook};
use hp_ui::components::icon_cell::IconCell;
use hp_ui::components::menu::{Entries, MenuCell, MenuEntry};
use hp_ui::components::search_field::SearchField;
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::{ProfilesScreen, ask_to_purge};
use crate::ui::i18n;
use crate::ui::profiles::labels::{self, List};
use crate::ui::profiles::rows::Tab;
use crate::ui::profiles::view;
use crate::ui::profiles::{entries, label_color, password};
use crate::ui::transfer;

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
            item.color = Some(label_color(group.color, cx));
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

    pub(super) fn page_bar(&self, narrow: bool, cx: &mut Context<Self>) -> impl IntoElement {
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
            .child(
                div()
                    .flex_none()
                    .border_l_1()
                    .border_color(t.line.cell)
                    .child(view::button(&cx.entity(), self.search.read(cx).value(), cx)),
            )
            .children(self.lock_all(cx))
            .children((self.tab != Tab::Bin).then(|| Self::from_file(cx)))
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

    fn from_file(cx: &App) -> impl IntoElement + use<> {
        div()
            .flex_none()
            .border_l_1()
            .border_color(tokens(cx).line.cell)
            .child(
                IconCell::new(
                    "profiles-from-file",
                    Icon::Folder,
                    i18n::text("transfer.open", cx),
                    transfer::choose_file,
                )
                .large(),
            )
    }

    /// Whoever leaves the computer locks everything with one press. There is nothing to press
    /// when nothing is unlocked.
    fn lock_all(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let lists = self.lists(cx);
        let is_unlocked = |card: &ProfileCard| card.seal.is_some() && !card.is_locked();
        lists.profiles.iter().any(is_unlocked).then(|| {
            div()
                .flex_none()
                .border_l_1()
                .border_color(tokens(cx).line.cell)
                .child(
                    IconCell::new(
                        "lock-all",
                        Icon::Lock,
                        i18n::text("password.lock_all", cx),
                        |_, cx| password::lock_all(cx),
                    )
                    .large(),
                )
        })
    }

    /// Why the query was not understood.
    pub(super) fn query_line(&self, cx: &App) -> Option<impl IntoElement> {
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
