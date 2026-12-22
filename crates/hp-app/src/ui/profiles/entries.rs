//! The entries of the menus: groups, stages, tags and what can be done with a profile.

use std::rc::Rc;

use gpui_kit::{App, Entity, Window};
use hp_domain::command::profiles::ProfileBulkUpdate;
use hp_domain::profile::{EngineId, LabelColor, ProfileCard, ProfileKind, Tag};
use hp_domain::{GroupId, ProfileId, StageId};
use hp_ui::components::menu::{Entries, MenuEntry};

use super::labels::{self, List};
use super::opening::{self, Press};
use super::screen::{ProfilesScreen, Work};
use super::{engine_name, label_color, password};
use crate::ui::actions;
use crate::ui::cookies;
use crate::ui::i18n;
use crate::ui::{Ui, profiles::store::Lists};

pub fn lists(cx: &App) -> &Lists {
    Ui::global(cx).profiles.read(cx).lists()
}

/// Marks one entry as the current one.
pub fn is<T: PartialEq>(current: T) -> impl Fn(T) -> bool {
    move |id| id == current
}

/// "No group", the groups and the door to their list.
pub fn groups(
    is_current: impl Fn(Option<GroupId>) -> bool + 'static,
    choose: impl Fn(Option<GroupId>, &mut Window, &mut App) + 'static,
) -> Entries {
    let choose = Rc::new(choose);
    Rc::new(move |cx| {
        let entry = |label, id: Option<GroupId>| {
            let choose = Rc::clone(&choose);
            MenuEntry::item(label, move |window, cx| choose(id, window, cx)).chosen(is_current(id))
        };
        let mut entries = vec![entry(i18n::text("groups.none", cx), None)];
        entries.extend(lists(cx).groups.iter().map(|group| {
            entry(group.name.to_string().into(), Some(group.id)).color(label_color(group.color, cx))
        }));
        entries.push(MenuEntry::separator());
        entries.push(MenuEntry::item(
            i18n::text("groups.edit", cx),
            |window, cx| labels::open(List::Groups, window, cx),
        ));
        entries
    })
}

pub fn stages(
    is_current: impl Fn(Option<StageId>) -> bool + 'static,
    choose: impl Fn(Option<StageId>, &mut Window, &mut App) + 'static,
) -> Entries {
    let choose = Rc::new(choose);
    Rc::new(move |cx| {
        let entry = |label, id: Option<StageId>| {
            let choose = Rc::clone(&choose);
            MenuEntry::item(label, move |window, cx| choose(id, window, cx)).chosen(is_current(id))
        };
        let mut entries = vec![entry(i18n::text("stages.none", cx), None)];
        entries.extend(lists(cx).stages.iter().map(|stage| {
            entry(stage.name.to_string().into(), Some(stage.id)).color(label_color(stage.color, cx))
        }));
        entries.push(MenuEntry::separator());
        entries.push(MenuEntry::item(
            i18n::text("stages.edit", cx),
            |window, cx| labels::open(List::Stages, window, cx),
        ));
        entries
    })
}

/// The tags in use. Those that all of the profiles have are marked; choosing one gives it to
/// every profile or, if all have it, takes it away.
pub fn tags(screen: &Entity<ProfilesScreen>, ids: Vec<ProfileId>) -> Entries {
    let screen = screen.clone();
    Rc::new(move |cx| {
        let lists = lists(cx);
        let cards: Vec<&ProfileCard> = ids.iter().filter_map(|id| lists.profile(*id)).collect();
        let entries: Vec<MenuEntry> = lists
            .tags
            .iter()
            .map(|used| {
                let tag = used.tag.clone();
                let everywhere = !cards.is_empty() && cards.iter().all(|card| has_tag(card, &tag));
                let (screen, ids) = (screen.clone(), ids.clone());
                MenuEntry::item(tag.to_string(), move |_, cx| {
                    let change = if everywhere {
                        ProfileBulkUpdate {
                            remove_tags: vec![tag.clone()],
                            ..ProfileBulkUpdate::default()
                        }
                    } else {
                        ProfileBulkUpdate {
                            add_tags: vec![tag.clone()],
                            ..ProfileBulkUpdate::default()
                        }
                    };
                    let ids = ids.clone();
                    screen.update(cx, |screen, cx| screen.change(ids, change, cx));
                })
                .chosen(everywhere)
            })
            .collect();
        if entries.is_empty() {
            let nothing = i18n::text("profiles.no_tags", cx);
            return vec![MenuEntry::item(nothing, |_, _| {}).enabled(false)];
        }
        entries
    })
}

/// Marks the value that all of the profiles have; when they differ, none.
fn everywhere<T: PartialEq + 'static>(
    cards: &[&ProfileCard],
    value: impl Fn(&ProfileCard) -> T,
) -> impl Fn(T) -> bool + 'static {
    let values: Vec<T> = cards.iter().map(|card| value(card)).collect();
    move |id| values.iter().all(|value| *value == id)
}

fn has_tag(card: &ProfileCard, tag: &Tag) -> bool {
    card.tags.iter().any(|other| other.key() == tag.key())
}

pub fn colors(
    current: LabelColor,
    choose: impl Fn(LabelColor, &mut Window, &mut App) + 'static,
) -> Entries {
    let choose = Rc::new(choose);
    Rc::new(move |cx| {
        LabelColor::ALL
            .into_iter()
            .map(|color| {
                let choose = Rc::clone(&choose);
                let name = i18n::text(&format!("color.{}", color.as_str()), cx);
                MenuEntry::item(name, move |window, cx| choose(color, window, cx))
                    .color(label_color(color, cx))
                    .chosen(color == current)
            })
            .collect()
    })
}

/// What can be done with these profiles. One profile gets a few entries more.
pub fn profiles(screen: &Entity<ProfilesScreen>, ids: Vec<ProfileId>) -> Entries {
    let screen = screen.clone();
    Rc::new(move |cx| {
        let work = |label: &str, work: Work| {
            let (screen, ids) = (screen.clone(), ids.clone());
            let keys = actions::keys_for(label);
            MenuEntry::item(i18n::text(label, cx), move |window, cx| {
                screen.update(cx, |screen, cx| {
                    screen.run(work.clone(), ids.clone(), window, cx);
                });
            })
            .keys(keys)
        };
        let in_bin = |id: &ProfileId| lists(cx).profile(*id).is_none();
        if ids.iter().all(in_bin) {
            return vec![
                work("profiles.restore", Work::Restore),
                MenuEntry::separator(),
                work("profiles.purge", Work::Purge).danger(),
            ];
        }
        let cards: Vec<&ProfileCard> = ids.iter().filter_map(|id| lists(cx).profile(*id)).collect();
        let ask_password = |label: &str, what: password::Work| work(label, Work::Password(what));
        if cards.iter().any(|card| card.is_locked()) {
            let (screen, all) = (screen.clone(), ids.clone());
            let set_group = groups(
                everywhere(&cards, |card| card.group_id),
                move |id, _, cx| {
                    let change = ProfileBulkUpdate {
                        set_group_id: Some(id),
                        ..ProfileBulkUpdate::default()
                    };
                    screen.update(cx, |screen, cx| screen.change(all.clone(), change, cx));
                },
            );
            return vec![
                work("profiles.launch", Work::Press(Press::Open)),
                ask_password("password.enter", password::Work::Unlock),
                MenuEntry::separator(),
                work("profiles.rename", Work::Rename),
                MenuEntry::menu(i18n::text("profiles.to_group", cx), set_group),
                work("transfer.save", Work::Export),
                work("profiles.copy_id", Work::CopyId),
                MenuEntry::separator(),
                work("profiles.trash", Work::Trash).danger(),
            ];
        }
        let set_group = {
            let (screen, ids) = (screen.clone(), ids.clone());
            groups(
                everywhere(&cards, |card| card.group_id),
                move |id, _, cx| {
                    let change = ProfileBulkUpdate {
                        set_group_id: Some(id),
                        ..ProfileBulkUpdate::default()
                    };
                    screen.update(cx, |screen, cx| screen.change(ids.clone(), change, cx));
                },
            )
        };
        let set_stage = {
            let (screen, ids) = (screen.clone(), ids.clone());
            stages(
                everywhere(&cards, |card| card.stage_id),
                move |id, _, cx| {
                    let change = ProfileBulkUpdate {
                        set_stage_id: Some(id),
                        ..ProfileBulkUpdate::default()
                    };
                    screen.update(cx, |screen, cx| screen.change(ids.clone(), change, cx));
                },
            )
        };
        let all_pinned = cards.iter().all(|card| card.pinned);
        let mut entries = Vec::new();
        if let [card] = cards[..] {
            let button = opening::button(lists(cx).session(card.id));
            entries.push(work(button.label, Work::Press(button.press)));
            entries.push(work("profiles.open", Work::Open));
            entries.push(work("profiles.rename", Work::Rename));
            entries.push(work("profiles.copy", Work::Copy(card.engine.clone())));
            let other = if card.engine == EngineId::ALIASMODE {
                EngineId::CAMOUCAT
            } else {
                EngineId::ALIASMODE
            };
            let label = i18n::text_with("profiles.copy_to", "browser", &engine_name(&other), cx);
            let (screen, ids) = (screen.clone(), ids.clone());
            entries.push(MenuEntry::item(label, move |window, cx| {
                screen.update(cx, |screen, cx| {
                    screen.run(Work::Copy(other.clone()), ids.clone(), window, cx);
                });
            }));
            entries.push(MenuEntry::separator());
        } else {
            entries.push(work("profiles.launch", Work::Press(Press::Open)));
            entries.push(work("profiles.close", Work::Press(Press::Close)));
            entries.push(MenuEntry::separator());
        }
        entries.extend([
            work("proxies.give", Work::GiveProxy),
            work("section.extensions", Work::Extensions),
            MenuEntry::menu(i18n::text("profiles.to_group", cx), set_group),
            MenuEntry::menu(i18n::text("profiles.to_stage", cx), set_stage),
            MenuEntry::menu(i18n::text("profiles.tags", cx), tags(&screen, ids.clone())),
            work(
                if all_pinned {
                    "profiles.unpin"
                } else {
                    "profiles.pin"
                },
                Work::Pin(!all_pinned),
            ),
            work("profiles.copy_id", Work::CopyId),
            work("profiles.fingerprint.new", Work::NewFingerprint),
            MenuEntry::separator(),
        ]);
        if cards.iter().any(|card| card.seal.is_none()) {
            entries.push(ask_password("password.give.title", password::Work::Give));
        } else {
            entries.push(ask_password("password.lock", password::Work::Lock));
            entries.push(ask_password(
                "password.change.title",
                password::Work::Change,
            ));
            entries.push(ask_password("password.take.title", password::Work::Take));
        }
        entries.push(MenuEntry::separator());
        if let [card] = cards[..]
            && card.kind == ProfileKind::Persistent
        {
            entries.push(work(
                "cookies.load_menu",
                Work::Cookies(cookies::Work::Load),
            ));
            entries.push(work(
                "cookies.save_menu",
                Work::Cookies(cookies::Work::Save),
            ));
        }
        entries.extend([
            work("transfer.save", Work::Export),
            MenuEntry::separator(),
            work("profiles.trash", Work::Trash).danger(),
        ]);
        entries
    })
}
