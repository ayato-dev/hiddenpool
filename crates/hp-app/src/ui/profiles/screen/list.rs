//! The rows, what stands in their place, and the bar about the chosen ones.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
    uniform_list,
};
use hp_domain::RouteId;
use hp_domain::profile::ProfileCard;
use hp_domain::session::SessionState;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::empty_state::EmptyState;
use hp_ui::components::list_row::{ListRow, RowState};
use hp_ui::components::menu::{MenuButton, context_menu};
use hp_ui::{Glyph, Icon, Portrait, TextRole, TextStyled as _, metrics, tokens};

use super::{ProfilesScreen, Work};
use crate::ui::actions::{
    ChooseAll, CopyProfile, CopyProfileId, LaunchProfile, PROFILE_LIST, PinProfile, RenameProfile,
    TrashProfile,
};
use crate::ui::list_page::{chosen_bar, island};
use crate::ui::profiles::opening::{self, Press};
use crate::ui::profiles::rows::Tab;
use crate::ui::profiles::store::{ProfilesStore, Reading};
use crate::ui::profiles::view::{self, Column, Columns};
use crate::ui::profiles::{self, entries};
use crate::ui::{format, i18n, proxies, window};

/// The list and what stands in its place.
impl ProfilesScreen {
    /// The keys work here even while there are no rows.
    pub(super) fn list(
        &self,
        room: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let dense = view::settings(cx).dense;
        let is_empty = self.rows.is_empty();
        let lists = self.lists(cx);
        let width = |column: Column| {
            let is_told = self.tells(column);
            is_told.then(|| column.width(dense, &self.rows, lists, window, cx))
        };
        let columns = Columns::fitting(room, dense, width);
        let header = (dense && !is_empty).then(|| view::header(&columns, cx));
        let content = if is_empty {
            self.nothing(cx)
        } else {
            self.rows(columns, dense, cx).into_any_element()
        };
        let chosen = self.chosen_bar(window, cx);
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
            .gap(metrics::GAP)
            .child(if is_empty {
                content
            } else {
                island(cx)
                    .children(header)
                    .child(content)
                    .into_any_element()
            })
            .children(chosen)
    }

    /// Whether a column says anything that is not the same in every row.
    fn tells(&self, column: Column) -> bool {
        match column {
            Column::Group => !self.rows.groups().is_empty() && !matches!(self.tab, Tab::Group(_)),
            Column::Tags => self.rows.has_tags(),
            Column::Browser | Column::Proxy | Column::Stage | Column::Launched => true,
        }
    }

    fn rows(
        &self,
        columns: Columns,
        dense: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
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
                        this.row(&card, state, &columns, dense, cx)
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
        columns: &Columns,
        dense: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = tokens(cx);
        let id = card.id;
        let this = cx.entity();
        let lists = self.lists(cx);
        let id_text = id.to_string();
        let session = lists.session(id);
        let works = matches!(session, Some(SessionState::Running { .. }));
        let size = if dense {
            metrics::PICTURE_SMALL
        } else {
            metrics::PICTURE
        };
        let portrait = Portrait::new(profiles::picture(card, cx), size).works(works);
        let is_cut = lists.cuts.contains_key(&id);
        let button = opening::button(session, is_cut);
        let tells_proxy = columns.has(Column::Proxy);
        // A flag in the list means a proxy.
        let proxy_flag = Some(card.route_id).filter(|route| *route != RouteId::DIRECT);
        let proxy_flag = proxy_flag.filter(|_| !tells_proxy);
        let proxy_flag = proxy_flag.and_then(|route| proxies::flag(route, cx));
        let detail = opening::waits_for(card, session, cx)
            .or_else(|| opening::held_by(lists.holds.get(&id), cx))
            .unwrap_or_else(|| {
                if card.is_locked() {
                    i18n::text("password.locked", cx)
                } else if !tells_proxy {
                    proxies::words::name(card.route_id, cx)
                } else if let Some(group) = card
                    .group_id
                    .filter(|_| self.tells(Column::Group) && !columns.has(Column::Group))
                {
                    // What tells one from another best where there is little room.
                    let group = lists.group(group);
                    group.map_or_default(|group| group.name.to_string().into())
                } else if let Some(at) = card.last_launch_at {
                    format::moment(at, cx)
                } else {
                    i18n::text("profiles.never_opened", cx)
                }
            });
        let (on_click, on_check) = (this.clone(), this.clone());
        let row = ListRow::new(
            id_text,
            card.name.to_string(),
            portrait,
            state,
            move |event, window, cx| {
                on_click.update(cx, |this, cx| this.click(id, event, window, cx));
            },
            move |event, _, cx| on_check.update(cx, |this, cx| this.check(id, event, cx)),
        )
        .dense(dense)
        .detail(detail)
        .trouble(opening::trouble(
            session,
            lists.network(card.id),
            is_cut,
            cx,
        ))
        .when_some(proxy_flag, ListRow::mark)
        .when_some(card.seal, |row, seal| {
            let icon = if seal.is_locked {
                Icon::Lock
            } else {
                Icon::LockOpen
            };
            row.mark(
                div()
                    .text_color(t.text.tertiary)
                    .child(Glyph::new(icon, metrics::ICON_SMALL)),
            )
        })
        .when(card.pinned, |row| {
            row.mark(
                div()
                    .text_color(t.text.tertiary)
                    .child(Glyph::new(Icon::Pin, metrics::ICON_SMALL)),
            )
        });
        let screen = (self.tab != Tab::Bin).then_some(&this);
        let row = columns.fill(row, card, lists, screen, cx);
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
        context_menu(SharedString::from(format!("menu-{id}")), row, menu).into_any_element()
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
                .action(
                    Icon::Undo,
                    i18n::text("profiles.try_again", cx),
                    move |_, cx| {
                        store.update(cx, ProfilesStore::refresh);
                    },
                )
                .into_any_element();
            }
            Reading::Done => {}
        }
        if !self.query.is_empty() {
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
        if self.tab == Tab::Bin {
            return EmptyState::new(i18n::text("profiles.bin_empty", cx), "").into_any_element();
        }
        let (title, hint) = if self.tab == Tab::All {
            ("empty.profiles", i18n::text("empty.profiles_hint", cx))
        } else {
            ("profiles.group_empty", SharedString::default())
        };
        let new = i18n::text("profiles.new", cx);
        EmptyState::new(i18n::text(title, cx), hint)
            .action(Icon::Plus, new, move |window, cx| {
                this.update(cx, |this, cx| this.show_create(window, cx));
            })
            .into_any_element()
    }

    /// What can be done with the chosen rows.
    fn chosen_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.selection.is_empty() {
            return None;
        }
        let this = cx.entity();
        let ids = self.selection.targets(&self.ids());
        let lists = self.lists(cx);
        let all_open = ids
            .iter()
            .all(|id| lists.session(*id).is_some_and(SessionState::is_active));
        let work = |id: &'static str, label: &str, icon: Icon, work: Work| {
            let (this, ids) = (this.clone(), ids.clone());
            let run = move |window: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| {
                    this.run(work.clone(), ids.clone(), window, cx);
                });
            };
            Action::new(id, i18n::text(label, cx), ActionLook::Quiet, run).icon(icon)
        };
        let buttons: Vec<AnyElement> = if self.tab == Tab::Bin {
            vec![
                work(
                    "chosen-restore",
                    "profiles.restore",
                    Icon::Undo,
                    Work::Restore,
                )
                .into_any_element(),
                work("chosen-purge", "profiles.purge", Icon::Bin, Work::Purge).into_any_element(),
            ]
        } else {
            let (label, icon, press) = if all_open {
                ("profiles.close", Icon::Stop, Press::Close)
            } else {
                ("profiles.launch", Icon::Play, Press::Open)
            };
            let more = i18n::text("profiles.more", cx);
            let words = div().text_role(TextRole::BodyStrong).child(more.clone());
            let entries = entries::profiles(&this, ids.clone());
            // On a narrow page it is among the changes.
            let proxy = (window.viewport_size().width >= px(1060.)).then(|| {
                work("chosen-proxy", "proxies.one", Icon::Globe, Work::GiveProxy).into_any_element()
            });
            let press = work("chosen-press", label, icon, Work::Press(press)).into_any_element();
            let rest = [
                MenuButton::new("chosen-more", more, words, entries)
                    .size(px(136.), metrics::CONTROL)
                    .into_any_element(),
                work("chosen-trash", "profiles.trash", Icon::Bin, Work::Trash).into_any_element(),
            ];
            std::iter::once(press).chain(proxy).chain(rest).collect()
        };
        let clear = move |_: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.selection.clear();
                cx.notify();
            });
        };
        Some(chosen_bar(ids.len(), buttons, clear, window, cx))
    }
}
