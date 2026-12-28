//! How the list is shown: its order, the dense rows with their columns, the filters and the
//! saved searches (07 §3.3, §3.4, §3.6). All of it is behind one button.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    SharedString, Styled as _, Window, div, px,
};
use hp_domain::RouteId;
use hp_domain::identity::DeviceKind;
use hp_domain::profile::{ProfileCard, Tag};
use hp_domain::query::edit::{filter, has_filter, toggle_filter};
use hp_domain::settings::{ListOrder, ProfileListSettings};
use hp_ui::components::bare_button::BareButton;
use hp_ui::components::form;
use hp_ui::components::list_row::{ListRow, RowField};
use hp_ui::components::menu::{Entries, MenuButton, MenuEntry};
use hp_ui::components::{DOT, dot, named};
use hp_ui::{Glyph, Icon, TextRole, TextStyled as _, metrics, tokens};

use super::rows::Rows;
use super::screen::{ProfilesScreen, Work};
use super::store::Lists;
use super::{
    BROWSER_SPACE, ENGINES, browser_of, device, engine_logo, engine_name, entries, label_color,
};
use crate::ui::settings_store::SettingsStore;
use crate::ui::{Ui, format, i18n, proxies};

const ORDERS: [(ListOrder, &str); 4] = [
    (ListOrder::Name, "view.by_name"),
    (ListOrder::Launched, "view.by_launched"),
    (ListOrder::Created, "view.by_created"),
    (ListOrder::Stage, "view.by_stage"),
];

pub fn settings(cx: &App) -> &ProfileListSettings {
    &SettingsStore::read(cx).ui.profiles
}

fn change(cx: &mut App, change: impl FnOnce(&mut ProfileListSettings)) {
    let mut settings = settings(cx).clone();
    change(&mut settings);
    let store = Ui::global(cx).settings.clone();
    store.update(cx, |store, cx| store.set_profile_list(&settings, cx));
}

/// The button in the bar of the page.
pub fn button(screen: &Entity<ProfilesScreen>, query: SharedString, cx: &App) -> impl IntoElement {
    let name = i18n::text("view.title", cx);
    MenuButton::icon("list-view", name, Icon::Funnel, menu(screen, query)).raised()
}

fn menu(screen: &Entity<ProfilesScreen>, query: SharedString) -> Entries {
    let screen = screen.clone();
    Rc::new(move |cx| {
        let text = |key: &str| i18n::text(key, cx);
        // One filter: puts itself into the search or takes itself out.
        let entry = |label: SharedString, filter: String| {
            let (screen, query) = (screen.clone(), query.clone());
            let chosen = has_filter(&query, &filter);
            MenuEntry::item(label, move |window, cx| {
                let query = toggle_filter(&query, &filter);
                screen.update(cx, |screen, cx| screen.search_for(&query, window, cx));
            })
            .chosen(chosen)
        };
        let lists = entries::lists(cx);
        let stages: Vec<MenuEntry> = lists
            .stages
            .iter()
            .map(|stage| {
                let name = stage.name.to_string();
                entry(name.clone().into(), filter("stage", &name))
                    .color(label_color(stage.color, cx))
            })
            .collect();
        let tags: Vec<MenuEntry> = lists
            .tags
            .iter()
            .map(|used| {
                let tag = used.tag.to_string();
                entry(tag.clone().into(), filter("tag", &tag))
            })
            .collect();
        let browsers: Vec<MenuEntry> = ENGINES
            .iter()
            .map(|engine| {
                entry(engine_name(engine), filter("engine", engine.as_str()))
                    .logo(engine_logo(engine))
            })
            .collect();
        let devices = DeviceKind::ALL.map(|kind| {
            let name = device::name(kind, cx);
            entry(name, filter("device", device::key(kind))).icon(device::icon(kind))
        });
        let ready = |entries: Vec<MenuEntry>| -> Entries { Rc::new(move |_| entries.clone()) };
        let settings = settings(cx);
        let (order, dense) = (settings.order, settings.dense);
        let orders = ORDERS.map(|(kind, key)| {
            MenuEntry::item(text(key), move |_, cx| change(cx, |list| list.order = kind))
                .chosen(kind == order)
        });
        let mut all = vec![
            MenuEntry::menu(text("view.order"), ready(orders.to_vec())).icon(Icon::Order),
            MenuEntry::item(text("view.dense"), move |_, cx| {
                change(cx, |list| list.dense = !dense);
            })
            .icon(Icon::Rows)
            .chosen(dense),
            MenuEntry::separator(),
            entry(text("view.open"), filter("state", "running")).icon(Icon::Play),
            entry(text("view.failed"), filter("state", "error")).icon(Icon::Alert),
            entry(text("view.pinned"), filter("pinned", "yes")).icon(Icon::Pin),
            entry(text("view.locked"), filter("locked", "yes")).icon(Icon::Lock),
            MenuEntry::menu(text("profiles.stage"), ready(stages)).icon(Icon::Flag),
        ];
        if !tags.is_empty() {
            all.push(MenuEntry::menu(text("profiles.tags"), ready(tags)).icon(Icon::Tag));
        }
        all.push(MenuEntry::menu(text("profiles.browser"), ready(browsers)).icon(Icon::Compass));
        let devices = MenuEntry::menu(text("device.title"), ready(devices.into()));
        all.push(devices.icon(Icon::Phone));
        all.push(MenuEntry::separator());
        all.extend(saved(&screen, &query, settings, cx));
        all
    })
}

/// The saved searches, and saving or forgetting the present one.
fn saved(
    screen: &Entity<ProfilesScreen>,
    query: &SharedString,
    settings: &ProfileListSettings,
    cx: &App,
) -> Vec<MenuEntry> {
    let present = query.trim().to_owned();
    let mut entries: Vec<MenuEntry> = settings
        .saved_searches
        .iter()
        .map(|search| {
            let (screen, search) = (screen.clone(), search.clone());
            let chosen = search == present;
            MenuEntry::item(search.clone(), move |window, cx| {
                screen.update(cx, |screen, cx| screen.search_for(&search, window, cx));
            })
            .icon(Icon::Search)
            .chosen(chosen)
        })
        .collect();
    let is_saved = settings.saved_searches.contains(&present);
    let key = if is_saved { "view.forget" } else { "view.save" };
    let enabled = !present.is_empty();
    entries.push(
        MenuEntry::item(i18n::text(key, cx), move |_, cx| {
            change(cx, |list| {
                if is_saved {
                    list.saved_searches.retain(|search| *search != present);
                } else {
                    list.saved_searches.push(present.clone());
                }
            });
        })
        .icon(if is_saved { Icon::Bin } else { Icon::Plus })
        .enabled(enabled),
    );
    entries
}

/// What a row tells besides the name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Browser,
    /// A press changes it.
    Proxy,
    Group,
    Stage,
    Tags,
    Launched,
}

/// The room of a name: enough to tell one from another, and enough to read it.
const NAME: [Pixels; 2] = [px(150.), px(280.)];
/// The room of a proxy.
const PROXY: [Pixels; 2] = [px(148.), px(240.)];
/// The most room between two values. The least is [`metrics::ROW_VALUE_SPACE`].
const SPACE: Pixels = px(72.);
/// The most room of a word the person has thought of.
const LABEL: Pixels = px(150.);
/// Between the dot of a label and its name.
const DOT_SPACE: Pixels = px(8.);

impl Column {
    const ALL: [Self; 6] = [
        Self::Browser,
        Self::Proxy,
        Self::Group,
        Self::Stage,
        Self::Tags,
        Self::Launched,
    ];

    /// Which columns go first when there is little room. Rows of two lines tell under the name
    /// when the profile was opened.
    fn by_worth(dense: bool) -> &'static [Self] {
        if dense {
            &[
                Self::Tags,
                Self::Launched,
                Self::Group,
                Self::Browser,
                Self::Proxy,
                Self::Stage,
            ]
        } else {
            &[
                Self::Tags,
                Self::Group,
                Self::Stage,
                Self::Proxy,
                Self::Browser,
            ]
        }
    }

    /// How much of the name has to be left beside it.
    fn leaves(self) -> Pixels {
        let [least, whole] = NAME;
        match self {
            Self::Group | Self::Tags | Self::Launched => whole,
            Self::Browser | Self::Proxy | Self::Stage => least,
        }
    }

    /// As wide as the widest value in it, so that the room between the columns is the same
    /// for the eye as well.
    pub fn width(
        self,
        dense: bool,
        rows: &Rows,
        lists: &Lists,
        window: &Window,
        cx: &App,
    ) -> Pixels {
        let widest = |role: TextRole, words: &mut dyn Iterator<Item = SharedString>| {
            words
                .map(|words| role.width(words, window))
                .fold(px(0.), Pixels::max)
        };
        let label = |names: &mut dyn Iterator<Item = SharedString>| {
            (DOT + DOT_SPACE + widest(TextRole::Body, names)).min(LABEL)
        };
        match self {
            Self::Browser => {
                let kinds = &mut DeviceKind::ALL.iter().map(|kind| device::name(*kind, cx));
                let words = if dense {
                    widest(TextRole::Body, kinds)
                } else {
                    let engines = &mut ENGINES.iter().map(engine_name);
                    widest(TextRole::Body, engines).max(widest(TextRole::Small, kinds))
                };
                metrics::LOGO + BROWSER_SPACE + words
            }
            Self::Proxy => PROXY[0],
            Self::Group => {
                let groups = rows.groups().iter().filter_map(|id| lists.group(*id));
                label(&mut groups.map(|group| group.name.to_string().into()))
            }
            Self::Stage => {
                let stages = rows.stages().iter().filter_map(|id| lists.stage(*id));
                label(&mut stages.map(|stage| stage.name.to_string().into()))
            }
            Self::Tags => LABEL,
            Self::Launched => px(120.),
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Browser => "profiles.browser",
            Self::Proxy => "proxies.one",
            Self::Group => "profiles.group",
            Self::Stage => "profiles.stage",
            Self::Tags => "profiles.tags",
            Self::Launched => "view.launched",
        }
    }

    fn order(self) -> Option<ListOrder> {
        match self {
            Self::Stage => Some(ListOrder::Stage),
            Self::Launched => Some(ListOrder::Launched),
            Self::Browser | Self::Proxy | Self::Group | Self::Tags => None,
        }
    }

    /// What stands there and how a screen reader says it.
    fn content(
        self,
        card: &ProfileCard,
        dense: bool,
        lists: &Lists,
        cx: &App,
    ) -> Option<(AnyElement, SharedString)> {
        let label = |name: String, color| {
            let told = named(&i18n::text(self.title(), cx), &name);
            let label = div()
                .flex()
                .min_w_0()
                .items_center()
                .gap(DOT_SPACE)
                .child(dot(label_color(color, cx)))
                .child(div().truncate().child(name));
            (label.into_any_element(), told)
        };
        let text = |text: SharedString| {
            let shown = div().truncate().child(text.clone());
            (shown.into_any_element(), text)
        };
        match self {
            Self::Browser => (!card.is_locked()).then(|| {
                let device = device::name(card.device, cx);
                let told = format!("{}, {device}", engine_name(&card.engine));
                (browser_of(card, dense, cx).into_any_element(), told.into())
            }),
            Self::Proxy => (!card.is_locked()).then(|| {
                let (picture, name, _) = way_of(card, lists, cx);
                let way = div().flex().items_center().gap(px(8.));
                let words = div().flex_1().min_w_0().truncate().child(name.clone());
                let way = way.child(form::sign(picture)).child(words);
                (way.into_any_element(), name)
            }),
            Self::Group => {
                let group = card.group_id.and_then(|id| lists.group(id));
                group.map(|group| label(group.name.to_string(), group.color))
            }
            Self::Stage => {
                let stage = card.stage_id.and_then(|id| lists.stage(id));
                stage.map(|stage| label(stage.name.to_string(), stage.color))
            }
            Self::Tags => {
                let tags: Vec<&str> = card.tags.iter().map(Tag::as_str).collect();
                Some(text(tags.join(", ").into()))
            }
            Self::Launched => card.last_launch_at.map(|at| text(format::moment(at, cx))),
        }
    }
}

/// The columns the list has room for, from left to right, with their widths.
#[derive(Debug, Clone)]
pub struct Columns {
    shown: Vec<(Column, Pixels)>,
    /// Between the name, the columns and the button.
    space: Pixels,
    dense: bool,
}

impl Columns {
    /// `width`: how much room a column needs, or `None` when it says nothing in these rows. The
    /// room nobody needs makes the name and the proxy easier to read first, then it goes in
    /// equal parts between all the columns.
    pub fn fitting(room: Pixels, dense: bool, width: impl Fn(Column) -> Option<Pixels>) -> Self {
        let by_worth = Column::by_worth(dense);
        let mut shown: Vec<_> = Column::ALL
            .into_iter()
            .filter(|column| by_worth.contains(column))
            .filter_map(|column| Some((column, width(column)?)))
            .collect();
        let head = if dense {
            metrics::ROW_HEAD_DENSE
        } else {
            metrics::ROW_HEAD
        };
        let room = room - head - metrics::ROW_ACTION;
        let spaces = |shown: &[(Column, Pixels)]| count(shown.len() + 1);
        // What the columns leave of the room when they are as narrow as they can be.
        let left = |shown: &[(Column, Pixels)]| {
            let taken = shown.iter().map(|(_, width)| *width).sum::<Pixels>();
            room - taken - metrics::ROW_VALUE_SPACE * spaces(shown)
        };
        for column in by_worth {
            if left(&shown) >= column.leaves() {
                break;
            }
            shown.retain(|(other, _)| other != column);
        }
        let mut spare = (left(&shown) - NAME[0]).max(px(0.));
        let mut take = |most: Pixels, share: f32| {
            let taken = most.min(spare * share);
            spare -= taken;
            taken
        };
        if let Some((_, width)) = shown
            .iter_mut()
            .find(|(column, _)| *column == Column::Proxy)
        {
            *width = (*width + take(PROXY[1] - PROXY[0], 0.5)).floor();
        }
        take(NAME[1] - NAME[0], 1.);
        let spaces = spaces(&shown);
        let most = (SPACE - metrics::ROW_VALUE_SPACE) * spaces;
        let more = take(most, spaces / (spaces + 1.)) / spaces;
        Self {
            shown,
            space: (metrics::ROW_VALUE_SPACE + more).floor(),
            dense,
        }
    }

    pub fn has(&self, column: Column) -> bool {
        self.shown.iter().any(|(shown, _)| *shown == column)
    }

    /// Puts the values of a profile into its row. `screen` gets the press on the proxy; without
    /// one nothing can be changed here.
    pub fn fill(
        &self,
        row: ListRow,
        card: &ProfileCard,
        lists: &Lists,
        screen: Option<&Entity<ProfilesScreen>>,
        cx: &App,
    ) -> ListRow {
        let row = row.space(self.space);
        self.shown.iter().fold(row, |row, (column, width)| {
            if let (Column::Proxy, Some(screen), false) = (column, screen, card.is_locked()) {
                return row.field(*width, proxy_field(card, lists, screen.clone(), cx));
            }
            let (shown, told) = column.content(card, self.dense, lists, cx).unzip();
            row.value(*width, div().children(shown), told.unwrap_or_default())
        })
    }
}

#[allow(clippy::cast_precision_loss, reason = "there are at most seven")]
fn count(count: usize) -> f32 {
    count as f32
}

/// The way a profile goes online: its picture, its name and whether it is another one than the
/// person has chosen. Until it closes, an open profile may go another way than its own.
pub fn way_of(card: &ProfileCard, lists: &Lists, cx: &App) -> (AnyElement, SharedString, bool) {
    let route = lists.way_of(card.id).unwrap_or(card.route_id);
    let is_other = route != card.route_id;
    let icon = |icon| Glyph::new(icon, metrics::ICON_SMALL).into_any_element();
    let picture = if is_other {
        icon(Icon::Alert)
    } else if route == RouteId::DIRECT {
        icon(Icon::Door)
    } else {
        proxies::flag(route, cx).unwrap_or_else(|| icon(Icon::Globe))
    };
    (picture, proxies::words::name(route, cx), is_other)
}

/// The proxy of a profile, as a field that changes it.
fn proxy_field(
    card: &ProfileCard,
    lists: &Lists,
    screen: Entity<ProfilesScreen>,
    cx: &App,
) -> RowField {
    let id = card.id;
    let (picture, name, is_other) = way_of(card, lists, cx);
    let label = i18n::text_with("proxies.change", "name", &name, cx);
    RowField::new(
        format!("proxy-{id}"),
        picture,
        name,
        label,
        move |window, cx| {
            screen.update(cx, |screen, cx| {
                screen.run(Work::GiveProxy, vec![id], window, cx);
            });
        },
    )
    .alarming(is_other)
}

/// Between a heading to press and the ring of the keyboard round it.
const HEADING_SIDE: Pixels = px(6.);

/// The names of the columns. Pressing one puts the list into its order.
pub fn header(columns: &Columns, cx: &App) -> impl IntoElement + use<> {
    let t = tokens(cx);
    let order = settings(cx).order;
    let title = |key: &'static str, sorts: Option<ListOrder>| {
        let (title, is_current) = (i18n::text(key, cx), sorts == Some(order));
        let color = if is_current {
            t.text.primary
        } else {
            t.text.tertiary
        };
        let face = div().text_color(color).child(title.clone());
        let Some(sorts) = sorts else {
            return face.into_any_element();
        };
        let face = face
            .flex()
            .items_center()
            .gap(px(6.))
            .px(HEADING_SIDE)
            .hover(|this| this.text_color(t.text.primary))
            .children(is_current.then(|| Glyph::new(Icon::Down, metrics::ICON_SMALL)));
        let name = named(&i18n::text("view.order", cx), &title);
        let press = move |_: &mut Window, cx: &mut App| change(cx, |list| list.order = sorts);
        let button = BareButton::new(key, name, face, press);
        // The words stand over the values all the same.
        let button = div().flex().mx(-HEADING_SIDE).child(button);
        button.into_any_element()
    };
    div()
        .flex()
        .flex_none()
        .h(metrics::ROW_HEADER)
        .items_center()
        .text_role(TextRole::Small)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .pl(metrics::ROW_HEAD_DENSE)
                .pr(columns.space)
                .child(title("profiles.name", Some(ListOrder::Name))),
        )
        .children(columns.shown.iter().map(|(column, width)| {
            div()
                .flex_none()
                .w(*width)
                .mr(columns.space)
                .child(title(column.title(), column.order()))
        }))
        .child(div().flex_none().w(metrics::ROW_ACTION))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn width(column: Column) -> Pixels {
        match column {
            Column::Browser => px(98.),
            Column::Proxy => PROXY[0],
            Column::Group | Column::Stage => px(90.),
            Column::Tags => LABEL,
            Column::Launched => px(120.),
        }
    }

    #[test]
    fn a_name_can_be_read_beside_the_columns_in_any_room() {
        for dense in [false, true] {
            for room in 600..=1700_u16 {
                let room = px(f32::from(room));
                let columns = Columns::fitting(room, dense, |column| Some(width(column)));
                let widths = columns
                    .shown
                    .iter()
                    .map(|(_, width)| *width + columns.space);
                let taken = widths.sum::<Pixels>() + columns.space;
                let name = room - metrics::ROW_HEAD - metrics::ROW_ACTION - taken;
                assert!(name >= px(130.), "{name:?} of {room:?}, dense: {dense}");
            }
        }
    }

    #[test]
    fn a_column_that_says_nothing_leaves_its_room_to_the_others() {
        let room = px(1300.);
        let all = Columns::fitting(room, false, |column| Some(width(column)));
        let some = |column| (column != Column::Group).then(|| width(column));
        let some = Columns::fitting(room, false, some);
        assert!(all.has(Column::Group) && !some.has(Column::Group));
        assert_eq!(some.shown.len() + 1, all.shown.len());
        assert!(some.space > all.space);
    }
}
