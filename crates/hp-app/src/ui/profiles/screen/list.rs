//! The rows, what stands in their place, and the bar about the chosen ones.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, uniform_list,
};
use hp_domain::RouteId;
use hp_domain::profile::ProfileCard;
use hp_domain::session::SessionState;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::empty_state::EmptyState;
use hp_ui::components::icon_cell::IconCell;
use hp_ui::components::list_row::{ListRow, RowState};
use hp_ui::components::menu::{MenuCell, context_menu};
use hp_ui::{Beast, BeastPicture, Icon, PixelIcon, TextRole, TextStyled as _, metrics, tokens};

use super::{ProfilesScreen, Work};
use crate::ui::actions::{
    ChooseAll, CopyProfile, CopyProfileId, LaunchProfile, PROFILE_LIST, PinProfile, RenameProfile,
    TrashProfile,
};
use crate::ui::profiles::opening::{self, Press};
use crate::ui::profiles::rows::Tab;
use crate::ui::profiles::store::{ProfilesStore, Reading};
use crate::ui::profiles::view::{self, Column};
use crate::ui::profiles::{browser, entries};
use crate::ui::{i18n, proxies, window};

/// The list and what stands in its place.
impl ProfilesScreen {
    /// The keys work here even while there are no rows.
    pub(super) fn list(
        &self,
        beside: bool,
        room: Pixels,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let header =
            (view::settings(cx).dense && !self.rows.is_empty()).then(|| view::header(room, cx));
        let content = if self.rows.is_empty() {
            self.nothing(cx)
        } else {
            self.rows(beside, room, cx).into_any_element()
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
            .children(header)
            .child(content)
    }

    fn rows(&self, beside: bool, room: Pixels, cx: &mut Context<Self>) -> impl IntoElement {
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
                        this.row(&card, state, beside, room, cx)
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
        room: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = tokens(cx);
        let id = card.id;
        let this = cx.entity();
        let lists = self.lists(cx);
        let id_text = id.to_string();
        let session = lists.session(id);
        let dense = view::settings(cx).dense;
        // The beast of an open profile has its eyes open.
        let awake = matches!(session, Some(SessionState::Running { .. }));
        let beast = BeastPicture::new(
            Beast::from_id(&id_text),
            if dense {
                metrics::BEAST_SMALL
            } else {
                metrics::BEAST_ROW
            },
            awake,
        );
        let button = opening::button(session);
        // A flag in the list means a proxy.
        let proxy_flag = Some(card.route_id).filter(|route| *route != RouteId::DIRECT);
        let proxy_flag = proxy_flag.and_then(|route| proxies::flag(route, cx));
        let detail = opening::waits_for(session, cx)
            .or_else(|| opening::held_by(lists.holds.get(&id), cx))
            .unwrap_or_else(|| browser(card, cx));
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
        .dense(dense)
        .detail(detail)
        .trouble(opening::trouble(session, lists.network(card.id), cx))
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
                    .child(PixelIcon::new(icon, metrics::ICON_SMALL)),
            )
        })
        .when(card.pinned, |row| {
            row.mark(
                div()
                    .text_color(t.text.tertiary)
                    .child(PixelIcon::new(Icon::Pin, metrics::ICON_SMALL)),
            )
        });
        let columns: Vec<Column> = if dense {
            Column::fitting(room).collect()
        } else if beside || matches!(self.tab, Tab::Group(_)) {
            vec![Column::Stage]
        } else {
            vec![Column::Group, Column::Stage]
        };
        let row = row.children(
            columns
                .into_iter()
                .map(|column| column.cell(card, lists, cx)),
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
    pub(super) fn chosen_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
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
                        .child(work(
                            "chosen-proxy",
                            "proxies.one",
                            Icon::Globe,
                            Work::GiveProxy,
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
