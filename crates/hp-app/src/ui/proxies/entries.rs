//! The entries of the menus of proxies.

use std::rc::Rc;

use gpui_kit::{App, Entity, WeakEntity, Window};
use hp_domain::RouteId;
use hp_domain::route::tor::Bridges;
use hp_domain::route::{Cipher, LONGEST_CHAIN, PasswordState, Protocol, RouteCard, Way};
use hp_ui::Icon;
use hp_ui::components::menu::{Entries, MenuEntry};

use super::screen::{ProxiesScreen, Work};
use super::words;
use crate::ui::{Ui, actions, i18n};

/// The kinds a person can choose from.
pub const PROTOCOLS: [Protocol; 5] = [
    Protocol::Socks5,
    Protocol::Http,
    Protocol::Https {
        server_name: None,
        insecure: false,
    },
    Protocol::Socks4,
    Protocol::Shadowsocks {
        cipher: Cipher::Aes256Gcm,
    },
];

/// Two protocols are the same kind whatever their details are.
pub fn same_kind(one: &Protocol, other: &Protocol) -> bool {
    std::mem::discriminant(one) == std::mem::discriminant(other)
}

pub fn protocols(
    current: Protocol,
    offered: Vec<Protocol>,
    choose: impl Fn(Protocol, &mut Window, &mut App) + 'static,
) -> Entries {
    let choose = Rc::new(choose);
    Rc::new(move |cx| {
        let entry = |protocol: &Protocol| {
            let (choose, protocol) = (Rc::clone(&choose), protocol.clone());
            let chosen = same_kind(&protocol, &current);
            let label = if protocol == Protocol::Unknown {
                i18n::text("proxies.find_out", cx)
            } else {
                words::protocol(&protocol, cx)
            };
            MenuEntry::item(label, move |window, cx| {
                choose(protocol.clone(), window, cx);
            })
            .chosen(chosen)
        };
        offered.iter().map(entry).collect()
    })
}

pub fn ciphers(
    current: Cipher,
    choose: impl Fn(Cipher, &mut Window, &mut App) + 'static,
) -> Entries {
    let choose = Rc::new(choose);
    Rc::new(move |_| {
        let entry = |cipher: Cipher| {
            let choose = Rc::clone(&choose);
            MenuEntry::item(cipher.name(), move |window, cx| choose(cipher, window, cx))
                .chosen(cipher == current)
        };
        Cipher::ALL.into_iter().map(entry).collect()
    })
}

/// Where a person may want to come out of Tor: the countries with the most ways out.
const COUNTRIES: [&str; 16] = [
    "AT", "CA", "CH", "CZ", "DE", "ES", "FI", "FR", "GB", "LU", "NL", "NO", "PL", "RO", "SE", "US",
];

pub fn countries(
    current: Option<String>,
    choose: impl Fn(Option<String>, &mut Window, &mut App) + 'static,
) -> Entries {
    let choose = Rc::new(choose);
    Rc::new(move |cx| {
        let entry = |country: Option<String>, name| {
            let (choose, chosen) = (Rc::clone(&choose), country == current);
            MenuEntry::item(name, move |window, cx| {
                choose(country.clone(), window, cx);
            })
            .chosen(chosen)
        };
        let known = COUNTRIES.map(|code| (words::country(code, cx), code));
        let mut known = known.to_vec();
        known.sort();
        let known = known
            .into_iter()
            .map(|(name, code)| entry(Some(code.to_owned()), name));
        let any = entry(None, i18n::text("proxies.tor.any", cx));
        std::iter::once(any).chain(known).collect()
    })
}

pub fn bridges(
    current: Bridges,
    choose: impl Fn(Bridges, &mut Window, &mut App) + 'static,
) -> Entries {
    let choose = Rc::new(choose);
    Rc::new(move |cx| {
        let entry = |bridges: Bridges| {
            let choose = Rc::clone(&choose);
            MenuEntry::item(words::bridges(bridges, cx), move |window, cx| {
                choose(bridges, window, cx);
            })
            .chosen(bridges == current)
        };
        [
            Bridges::None,
            Bridges::Obfs4,
            Bridges::Snowflake,
            Bridges::Own,
        ]
        .map(entry)
        .into()
    })
}

/// What can be done with these proxies. One proxy gets a few entries more. `ids` is asked only
/// while the menu is open: a list has one for every row.
pub fn proxies(
    screen: &Entity<ProxiesScreen>,
    ids: impl Fn(&App) -> Vec<RouteId> + 'static,
) -> Entries {
    let screen = screen.clone();
    Rc::new(move |cx| {
        let ids = ids(cx);
        let menu = ProxyMenu {
            screen: &screen,
            ids: &ids,
            cx,
        };
        let mut entries = vec![menu.work("proxies.check", Icon::Check, Work::Check)];
        if let Some(card) = menu.only() {
            entries.push(menu.work("proxies.open", Icon::Gear, Work::Open));
            entries.extend(menu.of_one(card));
        } else {
            entries.push(menu.chain());
        }
        entries.extend([MenuEntry::separator(), menu.delete()]);
        entries
    })
}

/// What can be done with a proxy besides what its window shows. The page keeps the window and with
/// it these entries, so they must not keep the page.
pub fn in_window(screen: WeakEntity<ProxiesScreen>, id: RouteId) -> Entries {
    Rc::new(move |cx| {
        let Some(screen) = screen.upgrade() else {
            return Vec::new();
        };
        let menu = ProxyMenu {
            screen: &screen,
            ids: &[id],
            cx,
        };
        let mut entries = menu.only().map_or_else(Vec::new, |card| menu.of_one(card));
        if !entries.is_empty() {
            entries.push(MenuEntry::separator());
        }
        entries.push(menu.delete());
        entries
    })
}

/// The menu of some proxies while it is made.
struct ProxyMenu<'a> {
    screen: &'a Entity<ProxiesScreen>,
    ids: &'a [RouteId],
    cx: &'a App,
}

impl<'a> ProxyMenu<'a> {
    fn work(&self, label: &str, icon: Icon, work: Work) -> MenuEntry {
        let (screen, ids) = (self.screen.clone(), self.ids.to_vec());
        MenuEntry::item(i18n::text(label, self.cx), move |window, cx| {
            screen.update(cx, |screen, cx| {
                screen.run(work, ids.clone(), window, cx);
            });
        })
        .icon(icon)
        .keys(actions::keys_for(label))
    }

    fn card(&self, id: RouteId) -> Option<&'a RouteCard> {
        Ui::global(self.cx).proxies.read(self.cx).card(id)
    }

    /// The proxy when there is one alone.
    fn only(&self) -> Option<&'a RouteCard> {
        match *self.ids {
            [id] => self.card(id),
            _ => None,
        }
    }

    fn of_one(&self, card: &RouteCard) -> Vec<MenuEntry> {
        let has_password = card.password == PasswordState::Set;
        let link = Work::CopyLink { whole: false };
        let link = || self.work("proxies.copy_link", Icon::Link, link);
        let whole = Work::CopyLink { whole: true };
        let whole = || self.work("proxies.copy_whole", Icon::Key, whole);
        let links = match card.way {
            Way::Proxy(_) if has_password => {
                let drop = "proxies.drop_password";
                let drop = self.work(drop, Icon::LockOpen, Work::DropPassword);
                vec![link(), whole(), drop]
            }
            Way::Proxy(_) => vec![link()],
            // Without its key such a link is of no use to anybody.
            Way::Xray(_) if has_password => vec![whole()],
            _ => Vec::new(),
        };
        let users = "proxies.show_profiles";
        let users = (card.profiles > 0).then(|| self.work(users, Icon::Users, Work::ShowProfiles));
        let line = (users.is_some() && !links.is_empty()).then(MenuEntry::separator);
        users.into_iter().chain(line).chain(links).collect()
    }

    fn chain(&self) -> MenuEntry {
        let is_proxy =
            |id: &RouteId| matches!(self.card(*id).map(|card| &card.way), Some(Way::Proxy(_)));
        let fits = (2..=LONGEST_CHAIN).contains(&self.ids.len());
        let chain = self.work("proxies.make_chain", Icon::Link, Work::MakeChain);
        chain.enabled(fits && self.ids.iter().all(is_proxy))
    }

    fn delete(&self) -> MenuEntry {
        self.work("proxies.delete", Icon::Bin, Work::Delete)
            .danger()
    }
}
