//! The entries of the menus: groups, stages, tags and what can be done with a profile.

use std::rc::Rc;

use gpui_kit::{App, Entity, SharedString, WeakEntity, Window};
use hp_domain::command::profiles::ProfileBulkUpdate;
use hp_domain::profile::{EngineId, LabelColor, ProfileCard, ProfileKind, Tag};
use hp_domain::{GroupId, ProfileId, StageId};
use hp_ui::Icon;
use hp_ui::components::menu::{Entries, MenuButton, MenuEntry};

use super::details::chosen;
use super::labels::{self, List};
use super::opening::{self, Press};
use super::screen::{ProfilesScreen, Work};
use super::store::{Label, Lists};
use super::{engine_logo, engine_name, label_color, password, undo};
use crate::ui::{Ui, actions, cookies, engines, i18n};

pub fn lists(cx: &App) -> &Lists {
    Ui::global(cx).profiles.read(cx).lists()
}

/// Marks one entry as the current one.
fn is<T: PartialEq>(current: T) -> impl Fn(T) -> bool {
    move |id| id == current
}

/// The entries and the door to the list they come from.
fn and_edit(entries: Entries, list: List) -> Entries {
    let key = match list {
        List::Groups => "groups.edit",
        List::Stages => "stages.edit",
    };
    Rc::new(move |cx| {
        let mut entries = entries(cx);
        entries.push(MenuEntry::separator());
        let edit = MenuEntry::item(i18n::text(key, cx), move |window, cx| {
            labels::open(list, window, cx);
        });
        entries.push(edit.icon(Icon::Pencil));
        entries
    })
}

/// What it means to choose none of them, and all groups or stages.
fn choices<I: Copy + 'static>(
    none: &'static str,
    all: fn(&Lists) -> Vec<Label<I>>,
    is_current: impl Fn(Option<I>) -> bool + 'static,
    choose: impl Fn(Option<I>, &mut Window, &mut App) + 'static,
) -> Entries {
    let choose = Rc::new(choose);
    Rc::new(move |cx| {
        let entry = |label, id: Option<I>| {
            let choose = Rc::clone(&choose);
            MenuEntry::item(label, move |window, cx| choose(id, window, cx)).chosen(is_current(id))
        };
        let mut entries = vec![entry(i18n::text(none, cx), None)];
        entries.extend(
            all(lists(cx))
                .into_iter()
                .map(|label| entry(label.name, Some(label.id)).color(label_color(label.color, cx))),
        );
        entries
    })
}

/// The group of a profile as the value of a form row.
pub fn group_field(
    id: &'static str,
    current: Option<GroupId>,
    cx: &App,
    choose: impl Fn(Option<GroupId>, &mut Window, &mut App) + 'static,
) -> MenuButton {
    let entries = choices("groups.none", Lists::group_labels, is(current), choose);
    let entries = and_edit(entries, List::Groups);
    grouped(id, "groups.none", current, entries, cx)
}

/// The same in a window that no other one may cover, so there is no door to the list of groups.
/// `none` is what it means to choose none of them.
pub fn group_field_in_window(
    id: &'static str,
    none: &'static str,
    current: Option<GroupId>,
    cx: &App,
    choose: impl Fn(Option<GroupId>, &mut Window, &mut App) + 'static,
) -> MenuButton {
    let entries = choices(none, Lists::group_labels, is(current), choose);
    grouped(id, none, current, entries, cx)
}

fn grouped(
    id: &'static str,
    none: &'static str,
    current: Option<GroupId>,
    entries: Entries,
    cx: &App,
) -> MenuButton {
    let group = current.and_then(|id| lists(cx).group(id));
    let label = group.map(|group| (group.name.to_string().into(), group.color));
    label_field(id, label, none, entries, cx)
}

/// The same with the stage.
pub fn stage_field(
    id: &'static str,
    current: Option<StageId>,
    cx: &App,
    choose: impl Fn(Option<StageId>, &mut Window, &mut App) + 'static,
) -> MenuButton {
    let stage = current.and_then(|id| lists(cx).stage(id));
    let label = stage.map(|stage| (stage.name.to_string().into(), stage.color));
    let entries = choices("stages.none", Lists::stage_labels, is(current), choose);
    let entries = and_edit(entries, List::Stages);
    label_field(id, label, "stages.none", entries, cx)
}

/// `none` is what is shown without a label.
fn label_field(
    id: &'static str,
    label: Option<(SharedString, LabelColor)>,
    none: &str,
    entries: Entries,
    cx: &App,
) -> MenuButton {
    let (name, color) = label.unzip();
    let name = name.unwrap_or_else(|| i18n::text(none, cx));
    let color = color.map(|color| label_color(color, cx));
    MenuButton::new(id, name.clone(), chosen(name, color), entries)
}

/// The tags in use. Those that all of the profiles have are marked; choosing one gives it to
/// every profile or, if all have it, takes it away.
fn tags(ids: Vec<ProfileId>) -> Entries {
    Rc::new(move |cx| {
        let lists = lists(cx);
        let cards: Vec<&ProfileCard> = ids.iter().filter_map(|id| lists.profile(*id)).collect();
        let entries: Vec<MenuEntry> = lists
            .tags
            .iter()
            .map(|used| {
                let tag = used.tag.clone();
                let everywhere = !cards.is_empty() && cards.iter().all(|card| has_tag(card, &tag));
                let ids = ids.clone();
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
                    undo::change_all(ids.clone(), change, cx);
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

/// What can be done with these profiles. One profile gets a few entries more. `ids` is asked only
/// while the menu is open: a list has one for every row.
pub fn profiles(
    screen: &Entity<ProfilesScreen>,
    ids: impl Fn(&App) -> Vec<ProfileId> + 'static,
) -> Entries {
    let screen = screen.clone();
    Rc::new(move |cx| {
        let ids = ids(cx);
        let menu = ProfileMenu::new(&screen, &ids, cx);
        if menu.cards.is_empty() {
            menu.in_bin()
        } else if menu.cards.iter().any(|card| card.is_locked()) {
            menu.locked()
        } else {
            menu.usual()
        }
    })
}

/// What can be done with a profile besides what its window shows. The page keeps the window and
/// with it these entries, so they must not keep the page.
pub fn in_window(screen: WeakEntity<ProfilesScreen>, id: ProfileId) -> Entries {
    Rc::new(move |cx| {
        let screen = screen.upgrade();
        screen.map_or_else(Vec::new, |screen| {
            ProfileMenu::new(&screen, &[id], cx).in_window()
        })
    })
}

/// The menu of some profiles while it is made.
struct ProfileMenu<'a> {
    screen: &'a Entity<ProfilesScreen>,
    ids: &'a [ProfileId],
    /// Those of them that are not in the bin.
    cards: Vec<&'a ProfileCard>,
    cx: &'a App,
}

impl<'a> ProfileMenu<'a> {
    fn new(screen: &'a Entity<ProfilesScreen>, ids: &'a [ProfileId], cx: &'a App) -> Self {
        let lists = lists(cx);
        Self {
            screen,
            ids,
            cards: ids.iter().filter_map(|id| lists.profile(*id)).collect(),
            cx,
        }
    }

    fn work(&self, label: &str, icon: Icon, work: Work) -> MenuEntry {
        let (screen, ids) = (self.screen.clone(), self.ids.to_vec());
        MenuEntry::item(i18n::text(label, self.cx), move |window, cx| {
            screen.update(cx, |screen, cx| {
                screen.run(work.clone(), ids.clone(), window, cx);
            });
        })
        .icon(icon)
        .keys(actions::keys_for(label))
    }

    fn password(&self, label: &str, icon: Icon, work: password::Work) -> MenuEntry {
        self.work(label, icon, Work::Password(work))
    }

    fn trash(&self) -> MenuEntry {
        self.work("profiles.trash", Icon::Bin, Work::Trash).danger()
    }

    fn export(&self) -> MenuEntry {
        self.work("transfer.save", Icon::Save, Work::Export)
    }

    fn copy_id(&self) -> MenuEntry {
        self.work("profiles.copy_id", Icon::Id, Work::CopyId)
    }

    fn copy(&self, card: &ProfileCard) -> MenuEntry {
        let engine = card.engine.clone();
        self.work("profiles.copy", Icon::Copy, Work::Copy(engine))
    }

    /// A copy that opens in the other browser.
    fn copy_to_other(&self, card: &ProfileCard) -> MenuEntry {
        let other = if card.engine == EngineId::ALIASMODE {
            EngineId::CAMOUCAT
        } else {
            EngineId::ALIASMODE
        };
        let (name, logo) = (engine_name(&other), engine_logo(&other));
        let label = i18n::text_with("profiles.copy_to", "browser", &name, self.cx);
        let copy = self.work("profiles.copy", Icon::Copy, Work::Copy(other));
        copy.logo(logo).label(label).keys(None)
    }

    fn cookies(&self, card: &ProfileCard) -> Vec<MenuEntry> {
        if card.kind != ProfileKind::Persistent {
            return Vec::new();
        }
        let work = |label, work| self.work(label, Icon::Cookie, Work::Cookies(work));
        vec![
            work("cookies.load_menu", cookies::Work::Load),
            work("cookies.save_menu", cookies::Work::Save),
        ]
    }

    fn pin(&self) -> MenuEntry {
        let all_pinned = self.cards.iter().all(|card| card.pinned);
        let label = if all_pinned {
            "profiles.unpin"
        } else {
            "profiles.pin"
        };
        self.work(label, Icon::Pin, Work::Pin(!all_pinned))
    }

    /// Makes the same change to all of the profiles.
    fn change<T: 'static>(
        &self,
        change: impl Fn(T) -> ProfileBulkUpdate + 'static,
    ) -> impl Fn(T, &mut Window, &mut App) + 'static {
        let ids = self.ids.to_vec();
        move |value, _, cx| undo::change_all(ids.clone(), change(value), cx)
    }

    fn group(&self) -> MenuEntry {
        let choose = self.change(|id| ProfileBulkUpdate {
            set_group_id: Some(id),
            ..ProfileBulkUpdate::default()
        });
        let in_group = everywhere(&self.cards, |card| card.group_id);
        let groups = choices("groups.none", Lists::group_labels, in_group, choose);
        let groups = and_edit(groups, List::Groups);
        MenuEntry::menu(i18n::text("profiles.to_group", self.cx), groups).icon(Icon::Folder)
    }

    fn stage(&self) -> MenuEntry {
        let choose = self.change(|id| ProfileBulkUpdate {
            set_stage_id: Some(id),
            ..ProfileBulkUpdate::default()
        });
        let at_stage = everywhere(&self.cards, |card| card.stage_id);
        let stages = choices("stages.none", Lists::stage_labels, at_stage, choose);
        let stages = and_edit(stages, List::Stages);
        MenuEntry::menu(i18n::text("profiles.to_stage", self.cx), stages).icon(Icon::Flag)
    }

    /// Only when there is a newer one than some of them have.
    fn update_browser(&self) -> Option<MenuEntry> {
        let label = engines::update_label(self.cards.iter().copied(), self.cx)?;
        let entry = self.work("engines.update", Icon::Upgrade, Work::UpdateBrowser);
        Some(entry.label(label))
    }

    fn in_bin(&self) -> Vec<MenuEntry> {
        vec![
            self.work("profiles.restore", Icon::Undo, Work::Restore),
            MenuEntry::separator(),
            self.work("profiles.purge", Icon::Bin, Work::Purge).danger(),
        ]
    }

    fn locked(&self) -> Vec<MenuEntry> {
        // A name is written in the window of a profile, and that is about one of them.
        let rename = || self.work("profiles.rename", Icon::Pencil, Work::Rename);
        let mut entries = vec![
            self.work("profiles.launch", Icon::Play, Work::Press(Press::Open)),
            self.password("password.enter", Icon::LockOpen, password::Work::Unlock),
            MenuEntry::separator(),
        ];
        entries.extend((self.cards.len() == 1).then(rename));
        entries.push(self.group());
        entries.extend(self.update_browser());
        entries.extend([
            self.export(),
            self.copy_id(),
            MenuEntry::separator(),
            self.trash(),
        ]);
        entries
    }

    fn in_window(&self) -> Vec<MenuEntry> {
        let mut entries = Vec::new();
        // Of a locked profile nobody knows more than its name.
        if let [card] = self.cards[..]
            && !card.is_locked()
        {
            entries.extend([self.copy(card), self.copy_to_other(card), self.pin()]);
            entries.extend(self.update_browser());
            entries.push(MenuEntry::separator());
            entries.extend(self.cookies(card));
        }
        entries.extend([
            self.export(),
            self.copy_id(),
            MenuEntry::separator(),
            self.trash(),
        ]);
        entries
    }

    fn usual(&self) -> Vec<MenuEntry> {
        let mut entries = if let [card] = self.cards[..] {
            let lists = lists(self.cx);
            let is_cut = lists.cuts.contains_key(&card.id);
            let button = opening::button(lists.session(card.id), is_cut);
            vec![
                self.work(button.label, button.icon, Work::Press(button.press)),
                self.work("profiles.open", Icon::Gear, Work::Open),
                self.work(
                    "profiles.fingerprint.title",
                    Icon::Fingerprint,
                    Work::Fingerprint,
                ),
                self.work("profiles.rename", Icon::Pencil, Work::Rename),
                self.copy(card),
            ]
        } else {
            vec![
                self.work("profiles.launch", Icon::Play, Work::Press(Press::Open)),
                self.work("profiles.close", Icon::Stop, Work::Press(Press::Close)),
            ]
        };
        let tags = tags(self.ids.to_vec());
        let password = if self.cards.iter().any(|card| card.seal.is_none()) {
            self.password("password.give.title", Icon::Lock, password::Work::Give)
        } else {
            self.password("password.lock", Icon::Lock, password::Work::Lock)
        };
        let (screen, ids) = (self.screen.clone(), self.ids.to_vec());
        let rare: Entries = Rc::new(move |cx| ProfileMenu::new(&screen, &ids, cx).rare());
        entries.extend([
            MenuEntry::separator(),
            self.work("proxies.give", Icon::Globe, Work::GiveProxy),
            // The keys of that name lead to the page.
            self.work("section.extensions", Icon::Puzzle, Work::Extensions)
                .keys(None),
            self.group(),
            self.stage(),
            MenuEntry::menu(i18n::text("profiles.tags", self.cx), tags).icon(Icon::Tag),
            self.pin(),
            MenuEntry::separator(),
            password,
            MenuEntry::menu(i18n::text("card.more", self.cx), rare).icon(Icon::More),
            MenuEntry::separator(),
            self.trash(),
        ]);
        entries
    }

    /// Whether there is a preset that fits all of the profiles.
    fn has_presets(&self) -> bool {
        let Some((first, others)) = self.cards.split_first() else {
            return false;
        };
        let is_common = others.iter().all(|card| card.engine == first.engine);
        let mut presets = lists(self.cx).presets_for(&first.engine);
        is_common && presets.next().is_some()
    }

    /// What is seldom needed: a list of its own behind "More".
    fn rare(&self) -> Vec<MenuEntry> {
        let mut entries = Vec::new();
        entries.extend(self.update_browser());
        if let [card] = self.cards[..] {
            entries.push(self.copy_to_other(card));
        }
        let label = "profiles.fingerprint.new";
        entries.push(self.work(label, Icon::Refresh, Work::NewFingerprint));
        if self.has_presets() {
            let label = "profiles.fingerprint.preset.apply";
            entries.push(self.work(label, Icon::Bookmark, Work::Preset));
        }
        entries.extend([self.copy_id(), MenuEntry::separator()]);
        if self.cards.iter().all(|card| card.seal.is_some()) {
            entries.extend([
                self.password("password.change.title", Icon::Key, password::Work::Change),
                self.password("password.take.title", Icon::LockOpen, password::Work::Take),
                MenuEntry::separator(),
            ]);
        }
        if let [card] = self.cards[..] {
            entries.extend(self.cookies(card));
        }
        entries.push(self.export());
        entries
    }
}
