//! The entries of the menus of proxies.

use std::rc::Rc;

use gpui_kit::{App, Entity, Window};
use hp_domain::RouteId;
use hp_domain::route::tor::Bridges;
use hp_domain::route::{Cipher, PasswordState, Protocol, Way};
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
        let store = Ui::global(cx).proxies.read(cx);
        let work = |label: &str, icon: Icon, work: Work| {
            let (screen, ids) = (screen.clone(), ids.clone());
            MenuEntry::item(i18n::text(label, cx), move |window, cx| {
                screen.update(cx, |screen, cx| {
                    screen.run(work, ids.clone(), window, cx);
                });
            })
            .icon(icon)
            .keys(actions::keys_for(label))
        };
        let mut entries = vec![work("proxies.check", Icon::Check, Work::Check)];
        let card = match ids[..] {
            [id] => store.card(id),
            _ => None,
        };
        if let Some(card) = card {
            entries.push(work("proxies.open", Icon::Gear, Work::Open));
            if card.profiles > 0 {
                entries.push(work(
                    "proxies.show_profiles",
                    Icon::Users,
                    Work::ShowProfiles,
                ));
            }
            if matches!(card.way, Way::Proxy(_)) {
                entries.push(MenuEntry::separator());
                entries.push(work(
                    "proxies.copy_link",
                    Icon::Link,
                    Work::CopyLink { whole: false },
                ));
                if card.password == PasswordState::Set {
                    entries.push(work(
                        "proxies.copy_whole",
                        Icon::Key,
                        Work::CopyLink { whole: true },
                    ));
                    entries.push(work(
                        "proxies.drop_password",
                        Icon::LockOpen,
                        Work::DropPassword,
                    ));
                }
            }
            // Without its key such a link is of no use to anybody.
            if matches!(card.way, Way::Xray(_)) && card.password == PasswordState::Set {
                entries.push(MenuEntry::separator());
                entries.push(work(
                    "proxies.copy_whole",
                    Icon::Key,
                    Work::CopyLink { whole: true },
                ));
            }
        } else {
            let is_proxy =
                |id: &RouteId| matches!(store.card(*id).map(|card| &card.way), Some(Way::Proxy(_)));
            let fits = (2..=hp_domain::route::LONGEST_CHAIN).contains(&ids.len());
            entries.push(
                work("proxies.make_chain", Icon::Link, Work::MakeChain)
                    .enabled(fits && ids.iter().all(is_proxy)),
            );
        }
        entries.push(MenuEntry::separator());
        entries.push(work("proxies.delete", Icon::Bin, Work::Delete).danger());
        entries
    })
}
