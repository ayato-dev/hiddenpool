//! How the list is shown: its order, the dense rows with their columns, the filters and the
//! saved searches (07 §3.3, §3.4, §3.6). All of it is behind one button.

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};
use hp_domain::RouteId;
use hp_domain::identity::DeviceKind;
use hp_domain::profile::{EngineId, ProfileCard, Tag};
use hp_domain::query::edit::{filter, has_filter, toggle_filter};
use hp_domain::settings::{ListOrder, ProfileListSettings};
use hp_ui::components::dot;
use hp_ui::components::menu::{Entries, MenuButton, MenuEntry};
use hp_ui::{Glyph, Icon, TextRole, TextStyled as _, metrics, tokens};

use super::screen::{ProfilesScreen, Work};
use super::store::Lists;
use super::{browser_of, device, engine_logo, engine_name, entries, label_color};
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
        let browsers: Vec<MenuEntry> = [EngineId::ALIASMODE, EngineId::CAMOUCAT]
            .iter()
            .map(|engine| {
                entry(engine_name(engine), filter("engine", engine.as_str()))
                    .logo(engine_logo(engine))
            })
            .collect();
        let devices = DeviceKind::ALL.map(|kind| {
            let name = device::name(kind, cx);
            let device = entry(name, filter("device", device::key(kind)));
            match device::logo(kind) {
                Some(logo) => device.logo(Some(logo)),
                None => device.icon(device::THIS),
            }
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
            entry(text("password.locked"), filter("locked", "yes")).icon(Icon::Lock),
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

/// From this room on the columns need not be as narrow as they can.
const AMPLE: Pixels = px(900.);

impl Column {
    /// Those that fit beside a name one can still read, in the order they stand in. Rows of two
    /// lines need more room for the name.
    pub fn fitting(room: Pixels, dense: bool) -> impl Iterator<Item = Self> {
        let columns = if dense {
            [
                (Self::Browser, px(760.)),
                (Self::Proxy, px(620.)),
                (Self::Group, px(960.)),
                (Self::Stage, px(0.)),
                (Self::Tags, px(1360.)),
                (Self::Launched, px(1160.)),
            ]
        } else {
            [
                (Self::Browser, px(0.)),
                (Self::Proxy, px(620.)),
                (Self::Group, px(1040.)),
                (Self::Stage, px(700.)),
                (Self::Tags, px(1500.)),
                (Self::Launched, px(1300.)),
            ]
        };
        columns
            .into_iter()
            .filter(move |(_, needs)| room >= *needs)
            .map(|(column, _)| column)
    }

    fn width(self, room: Pixels) -> Pixels {
        let is_ample = room >= AMPLE;
        match self {
            Self::Browser if !is_ample => px(126.),
            Self::Proxy if !is_ample => px(148.),
            Self::Stage if !is_ample => px(96.),
            Self::Browser => px(136.),
            Self::Proxy => px(200.),
            Self::Stage | Self::Launched => px(140.),
            Self::Group => px(150.),
            Self::Tags => px(170.),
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

    /// `screen` gets the press on the proxy; without one nothing can be changed here.
    pub fn cell(
        self,
        card: &ProfileCard,
        lists: &Lists,
        room: Pixels,
        screen: Option<&Entity<ProfilesScreen>>,
        cx: &App,
    ) -> AnyElement {
        let label = |name: String, color| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(dot(label_color(color, cx)))
                .child(div().truncate().child(name))
                .into_any_element()
        };
        let text = |text: SharedString| div().truncate().child(text).into_any_element();
        let content = match self {
            Self::Browser => (!card.is_locked()).then(|| browser_of(card, cx).into_any_element()),
            Self::Proxy => (!card.is_locked()).then(|| proxy_of(card, lists, screen, cx)),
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
        };
        div()
            .flex_none()
            .w(self.width(room))
            .pr(px(if room >= AMPLE { 16. } else { 8. }))
            .text_role(TextRole::Body)
            .text_color(tokens(cx).text.secondary)
            .children(content)
            .into_any_element()
    }
}

/// The proxy of a profile with its flag, as a button that changes it.
fn proxy_of(
    card: &ProfileCard,
    lists: &Lists,
    screen: Option<&Entity<ProfilesScreen>>,
    cx: &App,
) -> AnyElement {
    let t = tokens(cx);
    let id = card.id;
    // Until it closes, an open one may go another way than its own.
    let other = lists.other_ways.get(&id).copied();
    let route = other.unwrap_or(card.route_id);
    let sign = if other.is_some() {
        Glyph::new(Icon::Alert, metrics::ICON_SMALL).into_any_element()
    } else {
        let flag = Some(route).filter(|route| *route != RouteId::DIRECT);
        let flag = flag.and_then(|route| proxies::flag(route, cx));
        let icon = if route == RouteId::DIRECT {
            Icon::Door
        } else {
            Icon::Globe
        };
        flag.unwrap_or_else(|| Glyph::new(icon, metrics::ICON_SMALL).into_any_element())
    };
    let name = proxies::words::name(route, cx);
    let label = i18n::text_with("proxies.change", "name", &name, cx);
    let proxy = div()
        .id(SharedString::from(format!("proxy-{id}")))
        .flex()
        .max_w_full()
        .w_full()
        .h(px(36.))
        .items_center()
        .gap(px(8.))
        .px(px(10.))
        .rounded(px(12.))
        .text_role(TextRole::Small)
        .text_color(if other.is_some() {
            t.signal.fg
        } else {
            t.text.secondary
        })
        .child(sign)
        .child(div().flex_1().min_w_0().truncate().child(name));
    let Some(screen) = screen.cloned() else {
        return proxy.into_any_element();
    };
    proxy
        .debug_selector(move || format!("proxy-{id}"))
        .role(Role::Button)
        .aria_label(label)
        .bg(t.bg.hover)
        .hover(|this| this.bg(t.bg.pressed).text_color(t.text.primary))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            screen.update(cx, |screen, cx| {
                screen.run(Work::GiveProxy, vec![id], window, cx);
            });
        })
        .into_any_element()
}

/// The names of the columns. Pressing one puts the list into its order.
pub fn header(room: Pixels, cx: &App) -> impl IntoElement + use<> {
    let t = tokens(cx);
    let order = settings(cx).order;
    let title = |key: &'static str, sorts: Option<ListOrder>| {
        let current = sorts == Some(order);
        div()
            .id(key)
            .flex()
            .items_center()
            .gap(px(6.))
            .text_color(if current {
                t.text.primary
            } else {
                t.text.tertiary
            })
            .child(i18n::text(key, cx))
            .children(current.then(|| Glyph::new(Icon::Down, metrics::ICON_SMALL)))
            .when_some(sorts, |this, sorts| {
                this.hover(|this| this.text_color(t.text.primary))
                    .on_click(move |_, _, cx| change(cx, |list| list.order = sorts))
            })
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
                .child(title("profiles.name", Some(ListOrder::Name))),
        )
        .children(Column::fitting(room, true).map(|column| {
            div()
                .flex_none()
                .w(column.width(room))
                .child(title(column.title(), column.order()))
        }))
        .child(div().flex_none().w(metrics::ROW_ACTION))
}
