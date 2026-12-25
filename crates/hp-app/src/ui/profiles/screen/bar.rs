//! What is above the list: the head of the page, the tabs of the groups and the search.

use std::rc::Rc;

use gpui_kit::{
    App, Context, IntoElement, ParentElement as _, SharedString, Styled as _, Window, div, px,
};
use hp_domain::ProfileId;
use hp_domain::profile::ProfileCard;
use hp_domain::query::{QueryError, QueryErrorKind};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::icon_button::IconButton;
use hp_ui::components::menu::{Entries, MenuButton, MenuEntry};
use hp_ui::components::places::{Place, Places, PlacesLook};
use hp_ui::components::search_field::SearchField;
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::{ProfilesScreen, ask_to_purge};
use crate::ui::i18n;
use crate::ui::page_head::page_head;
use crate::ui::profiles::labels::{self, List};
use crate::ui::profiles::rows::Tab;
use crate::ui::profiles::view;
use crate::ui::profiles::{entries, label_color, password};
use crate::ui::section::Section;
use crate::ui::transfer;

impl ProfilesScreen {
    /// How many profiles there are and the button for a new one.
    pub(super) fn head(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let lists = self.lists(cx);
        let mut about = i18n::text_counted("profiles.total", lists.profiles.len(), cx).to_string();
        let open = lists.open_count();
        if open > 0 {
            about.push_str(", ");
            about.push_str(&i18n::text_counted("profiles.open_now", open, cx));
        }
        let about = (!lists.profiles.is_empty()).then(|| about.into());
        page_head(Section::Profiles, about, cx)
            .children(self.lock_all(cx))
            .child(Self::more(cx))
            .child(self.main_button(cx))
    }

    fn main_button(&self, cx: &mut Context<Self>) -> Action {
        if self.tab == Tab::Bin {
            let label = i18n::text("profiles.empty_bin", cx);
            return Action::new("empty-bin", label, ActionLook::Raised, |window, cx| {
                let everything: Vec<ProfileId> =
                    entries::lists(cx).bin.iter().map(|card| card.id).collect();
                if !everything.is_empty() {
                    ask_to_purge(everything, window, cx);
                }
            })
            .icon(Icon::Bin);
        }
        let this = cx.entity();
        let label = i18n::text("profiles.new", cx);
        let press = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.show_create(window, cx));
        };
        Action::new("new-profile", label, ActionLook::Main, press).icon(Icon::Plus)
    }

    /// What is seldom needed.
    fn more(cx: &App) -> impl IntoElement + use<> {
        let entries: Entries = Rc::new(|cx| {
            let entry = |key: &str, icon: Icon, run: fn(&mut Window, &mut App)| {
                MenuEntry::item(i18n::text(key, cx), run).icon(icon)
            };
            vec![
                entry("transfer.open", Icon::Download, transfer::choose_file),
                entry("groups.edit", Icon::Folder, |window, cx| {
                    labels::open(List::Groups, window, cx);
                }),
                entry("stages.edit", Icon::Flag, |window, cx| {
                    labels::open(List::Stages, window, cx);
                }),
            ]
        });
        MenuButton::icon(
            "profiles-more",
            i18n::text("card.more", cx),
            Icon::More,
            entries,
        )
        .raised()
    }

    /// Whoever leaves the computer locks everything with one press. There is nothing to press
    /// when nothing is unlocked.
    fn lock_all(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let lists = self.lists(cx);
        let is_unlocked = |card: &ProfileCard| card.seal.is_some() && !card.is_locked();
        lists.profiles.iter().any(is_unlocked).then(|| {
            let label = i18n::text("password.lock_all", cx);
            let lock = |_: &mut Window, cx: &mut App| password::lock_all(cx);
            Action::new("lock-all", label, ActionLook::Raised, lock).icon(Icon::Lock)
        })
    }

    fn tabs(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let lists = self.lists(cx);
        let count_in = |tab: Tab| {
            let count = lists.profiles.iter().filter(|card| match tab {
                Tab::Group(id) => card.group_id == Some(id),
                Tab::Loose => card.group_id.is_none(),
                Tab::All | Tab::Bin => true,
            });
            i18n::number(count.count(), cx).into()
        };
        let place = |label: SharedString, count: SharedString| Place {
            label,
            count: Some(count),
            ..Place::default()
        };
        let mut tabs = vec![(
            Tab::All,
            place(i18n::text("profiles.all", cx), count_in(Tab::All)),
        )];
        for group in lists.groups.iter() {
            let tab = Tab::Group(group.id);
            let mut place = place(group.name.to_string().into(), count_in(tab));
            place.color = Some(label_color(group.color, cx));
            tabs.push((tab, place));
        }
        if !lists.groups.is_empty() {
            let label = i18n::text("groups.none", cx);
            tabs.push((Tab::Loose, place(label, count_in(Tab::Loose))));
        }
        if !lists.bin.is_empty() || self.tab == Tab::Bin {
            let count = i18n::number(lists.bin.len(), cx).into();
            tabs.push((Tab::Bin, place(i18n::text("profiles.bin", cx), count)));
        }
        let current = tabs.iter().position(|(tab, _)| *tab == self.tab);
        let (tabs, places): (Vec<Tab>, Vec<Place>) = tabs.into_iter().unzip();
        let this = cx.entity();
        // Known since the last frame, which is enough: the tabs change rarely.
        let hidden = self.tabs_scroll.max_offset().x > px(0.);
        let all_tabs = hidden.then(|| self.tabs_menu(&tabs, &places, cx));
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .gap(metrics::GAP)
            .child(
                Places::new(
                    "groups",
                    i18n::text("groups.title", cx),
                    PlacesLook::Tabs,
                    &self.tabs,
                    move |ix, _, cx| this.update(cx, |this, cx| this.open_tab(tabs[ix], cx)),
                )
                .items(places)
                .current(current)
                .scroll(&self.tabs_scroll),
            )
            .children(all_tabs)
    }

    /// Every tab by name, for the time when they do not fit.
    fn tabs_menu(
        &self,
        tabs: &[Tab],
        places: &[Place],
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let this = cx.entity();
        let open = self.tab;
        let tabs: Vec<(Tab, Place)> = tabs.iter().copied().zip(places.iter().cloned()).collect();
        let entries: Entries = Rc::new(move |_| {
            tabs.iter()
                .cloned()
                .enumerate()
                .map(|(ix, (tab, place))| {
                    let this = this.clone();
                    let entry = MenuEntry::item(place.label, move |_, cx| {
                        this.update(cx, |this, cx| {
                            this.open_tab(tab, cx);
                            this.tabs_scroll.scroll_to_item(ix);
                        });
                    })
                    .chosen(tab == open);
                    match place.color {
                        Some(color) => entry.color(color),
                        None => entry,
                    }
                })
                .collect()
        });
        let name = i18n::text("profiles.all_tabs", cx);
        MenuButton::icon("all-tabs", name, Icon::Down, entries).raised()
    }

    /// The groups and the search. On a narrow page the search takes the place of the groups,
    /// but only while it is wanted.
    pub(super) fn finder(&self, narrow: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let name = i18n::text("profiles.search", cx);
        let search = SearchField::new(&self.search, name.clone());
        let bar = div().flex().flex_none().gap(metrics::GAP);
        let bar = if narrow && (self.searching || !self.query.is_empty()) {
            let end = i18n::text("profiles.end_search", cx);
            let press = move |window: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| this.end_search(window, cx));
            };
            bar.child(search.without_cross()).child(
                IconButton::new("end-search", Icon::Close, end, press).look(ActionLook::Raised),
            )
        } else if narrow {
            let press = move |window: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| this.focus_search(window, cx));
            };
            bar.child(self.tabs(cx)).child(
                IconButton::new("search", Icon::Search, name, press).look(ActionLook::Raised),
            )
        } else {
            bar.child(self.tabs(cx))
                .child(div().flex().flex_none().w(px(250.)).child(search))
        };
        bar.child(view::button(&cx.entity(), self.search.read(cx).value(), cx))
    }

    /// Why the query was not understood.
    pub(super) fn query_line(&self, cx: &App) -> Option<impl IntoElement> {
        let t = tokens(cx);
        let problem = self.query_problem.as_ref()?;
        Some(
            div()
                .flex_none()
                .px(px(18.))
                .py(px(10.))
                .rounded(metrics::RADIUS)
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
