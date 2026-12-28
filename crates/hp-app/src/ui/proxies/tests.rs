//! The page with the proxies on a platform without a screen, with a real core behind it.
#![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{App, ClipboardItem, Modifiers, Pixels, TestAppContext, Window, px, size};
use hp_domain::command::profiles::ProfileUpdate;
use hp_domain::command::routes::{RouteDelete, RouteImport, RouteLink, RouteUpdate};
use hp_domain::command::sessions::ProfileStop;
use hp_domain::profile::{ProfileCard, RouteName};
use hp_domain::route::tor::Bridges;
use hp_domain::route::{PasswordState, Protocol, RouteCard, Way};
use hp_domain::session::{LaunchProblem, SessionState};
use hp_domain::settings::DirectPolicy;
use hp_domain::{RouteId, SubscriptionId};
use hp_ui::metrics;
use serde_json::json;

use super::add::Added;
use super::pick;
use super::screen::{ProxiesScreen, Work};
use super::{Changed, Checked};
use crate::ui::Ui;
use crate::ui::profiles::{gate, opening};
use crate::ui::section::Section;
use crate::ui::testing::Page;

impl Page {
    fn on_proxies(cx: &mut TestAppContext) -> Self {
        let mut page = Self::new(cx);
        page.go_to(Section::Routes);
        page
    }

    fn proxies(&mut self) -> Vec<RouteCard> {
        self.window
            .update(|_, cx| Ui::global(cx).proxies.read(cx).cards().to_vec())
    }

    fn proxy_names(&mut self) -> Vec<String> {
        let shell = self.shell();
        self.window.update(|_, cx| {
            let screen = shell.read(cx).proxies().clone();
            screen.read(cx).shown(cx)
        })
    }

    fn import(&mut self, text: &str) {
        let request: RouteImport = serde_json::from_value(json!({ "text": text })).unwrap();
        self.ask(request);
    }

    fn paste(&mut self, text: &str) {
        let shell = self.shell();
        self.window.update(|window, cx| {
            let screen = shell.read(cx).proxies().clone();
            screen.update(cx, |screen, cx| screen.pretend_paste(text, window, cx));
        });
        self.settle();
    }

    fn work(&mut self, work: Work, names: &[&str]) {
        let cards = self.proxies();
        let ids = names
            .iter()
            .map(|name| cards.iter().find(|card| card.name.as_str() == *name));
        let ids = ids.map(|card| card.unwrap().id).collect();
        let shell = self.shell();
        self.window.update(|window, cx| {
            let screen = shell.read(cx).proxies().clone();
            screen.update(cx, |screen, cx| screen.run(work, ids, window, cx));
        });
        self.settle();
    }

    fn profile(&mut self, name: &str) -> ProfileCard {
        let lists = self.lists();
        let mut cards = lists.profiles.iter();
        cards
            .find(|card| card.name.as_str() == name)
            .unwrap()
            .clone()
    }

    fn top(&mut self, button: &'static str) -> Pixels {
        // What was moving when it was last drawn has come to its place by now.
        self.window.update(|window, _| window.refresh());
        self.window.run_until_parked();
        self.window.debug_bounds(button).unwrap().top()
    }

    fn in_window(&mut self, act: impl FnOnce(&mut Window, &mut App)) {
        self.window.update(act);
        self.settle();
    }
}

const THREE: &str = "socks5://198.51.100.1:1080#Paris\nhttp://198.51.100.2:80#Oslo\n\
                     socks5://198.51.100.3:1080#Rome";

#[gpui_kit::test]
fn a_pasted_list_becomes_proxies(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.paste("socks5://198.51.100.1:1080#Paris\nrubbish\nhttp://198.51.100.2:80#Oslo\n");
    assert_eq!(page.proxies().len(), 0, "nothing is saved before the press");
    page.click("add-pasted");
    assert_eq!(page.proxy_names(), ["Oslo", "Paris"]);
}

#[gpui_kit::test]
fn the_file_of_a_vpn_is_taken_in_the_same_place(cx: &mut TestAppContext) {
    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
    let mut page = Page::on_proxies(cx);
    let file = format!(
        "[Interface]\nPrivateKey = {KEY}\nAddress = 10.0.0.2/32\n\n[Peer]\n\
         PublicKey = {KEY}\nEndpoint = vpn.example.com:51820\nAllowedIPs = 0.0.0.0/0\n"
    );
    page.paste(&file.replace("Endpoint", "Nothing"));
    page.click("add-pasted");
    assert_eq!(
        page.proxies().len(),
        0,
        "a file with a mistake is not saved"
    );
    page.paste(&file);
    page.click("add-pasted");
    assert_eq!(page.proxy_names(), ["vpn.example.com"]);

    // The same server with other settings is no second one.
    page.paste(&file.replace("[Peer]", "DNS = 10.0.0.1\n\n[Peer]"));
    page.click("add-pasted");
    let dns = page.proxies().into_iter().map(|card| match card.way {
        Way::Tunnel(tunnel) => tunnel.dns.len(),
        _ => 0,
    });
    assert_eq!(dns.collect::<Vec<_>>(), [1]);

    // Files are added at once and called after themselves.
    let folder = tempfile::tempdir().unwrap();
    let paths = [
        ("wg-oslo.conf", file.replace("vpn.", "oslo.")),
        ("list.txt", THREE.to_owned()),
    ];
    let paths = paths.map(|(name, text)| {
        let path = folder.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    });
    let shell = page.shell();
    page.in_window(move |window, cx| {
        let screen = shell.read(cx).proxies().clone();
        screen.update(cx, |screen, cx| screen.take_files(paths.into(), window, cx));
    });
    assert_eq!(
        page.proxy_names(),
        ["Oslo", "Paris", "Rome", "vpn.example.com", "wg-oslo"]
    );
}

#[gpui_kit::test]
fn a_proxy_is_added_by_its_fields(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.click("add-proxies");
    page.write("proxy.example.com");
    page.press("enter");
    assert_eq!(page.proxies().len(), 0, "there is no port yet");
    // The keyboard is already where something is missing.
    page.write("1080");
    page.press("tab");
    page.write("alice");
    page.press("tab");
    page.write("s3cret");
    page.press("enter");
    assert_eq!(page.proxy_names(), ["proxy.example.com:1080"]);
    let card = page.proxies().remove(0);
    assert_eq!(card.password, PasswordState::Set);
    assert!(matches!(
        &card.way,
        Way::Proxy(proxy) if proxy.login == "alice" && proxy.protocol == Protocol::Unknown
    ));
    // The next one begins with empty fields.
    page.click("add-proxies");
    page.click("add-proxy");
    assert_eq!(page.proxies().len(), 1);
}

#[gpui_kit::test]
fn a_link_falls_into_the_fields_and_a_list_goes_to_the_list(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    let paste = |page: &mut Page, text: &'static str| {
        let shell = page.shell();
        page.in_window(move |window, cx| {
            let screen = shell.read(cx).proxies().clone();
            let add = screen.update(cx, |screen, cx| screen.pretend_add(window, cx));
            add.update(cx, |add, cx| add.pretend_line(text, window, cx));
        });
    };
    paste(
        &mut page,
        "trojan://secret@203.0.113.5:443?sni=a.example#Work",
    );
    page.click("add-proxy");
    assert_eq!(page.proxy_names(), ["Work"]);
    assert!(matches!(&page.proxies()[0].way, Way::Xray(_)));
    paste(&mut page, THREE);
    page.click("add-pasted");
    assert_eq!(page.proxy_names(), ["Oslo", "Paris", "Rome", "Work"]);
}

#[gpui_kit::test]
fn a_link_that_is_refused_does_not_stay_in_the_address(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.click("add-proxies");
    let refused = "vless://id@h.example:443?type=kcp#NL Server";
    for text in [refused, "proxy.example.com"] {
        let copied = ClipboardItem::new_string(text.to_owned());
        page.window.update(|_, cx| cx.write_to_clipboard(copied));
        page.press("secondary-v");
    }
    page.press("tab");
    page.write("1080");
    page.press("enter");
    assert_eq!(page.proxy_names(), ["proxy.example.com:1080"]);
}

/// The kit puts every dialog higher than all dialogs before it.
#[gpui_kit::test]
fn a_menu_lies_above_the_window_it_is_opened_in(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.in_window(|window, cx| {
        for _ in 0..200 {
            window.open_dialog(cx, |dialog, _, _| dialog);
            window.close_all_dialogs(cx);
        }
    });
    page.press("secondary-n");
    page.in_window(super::pretend_add_over);
    page.click("new-proxy-what-2");
    page.choose("new-tor-country", "menu-1");
    page.click("add-proxy");
    let card = page.proxies().remove(0);
    assert!(matches!(&card.way, Way::Tor(tor) if tor.country.is_some()));
}

/// Escape and Enter are for the menu, not for the dialog it was opened in.
#[gpui_kit::test]
fn the_keys_of_a_menu_do_not_reach_the_dialog_under_it(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.press("secondary-n");
    page.in_window(super::pretend_add_over);
    page.click("new-proxy-what-2");
    page.click("new-tor-country");
    page.press("escape");
    assert!(page.has_dialog(), "only the menu has closed");
    assert!(page.window.debug_bounds("menu-0").is_none());
    page.click("new-tor-country");
    page.press("down");
    page.press("down");
    page.press("enter");
    assert!(page.window.debug_bounds("menu-0").is_none());
    page.click("add-proxy");
    let card = page.proxies().remove(0);
    assert!(matches!(&card.way, Way::Tor(tor) if tor.country.is_some()));
}

#[gpui_kit::test]
fn tor_needs_no_fields(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.click("add-proxies");
    page.click("new-proxy-what-2");
    page.click("add-proxy");
    assert_eq!(page.proxy_names(), ["Tor"]);
    let card = &page.proxies()[0];
    assert!(matches!(&card.way, Way::Tor(tor) if tor.country.is_none()));
}

#[gpui_kit::test]
fn a_proxy_added_from_the_choice_is_the_chosen_one(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    let shop = page.profile("Shop").id;
    page.in_window(move |window, cx| {
        pick::open(None, gate::give(vec![shop], |_, _| {}), window, cx);
    });
    page.click("pick-add");
    assert!(page.has_dialog());
    page.write("198.51.100.1");
    page.press("tab");
    page.write("1080");
    page.press("enter");
    assert!(!page.has_dialog());
    let added = page.proxies()[0].id;
    assert_eq!(page.profile("Shop").route_id, added);
}

#[gpui_kit::test]
fn the_address_of_a_subscription_is_known_from_a_proxy(cx: &mut TestAppContext) {
    use std::io::{Read as _, Write as _};

    let provider = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = provider.local_addr().unwrap();
    std::thread::spawn(move || {
        let list = "trojan://a@h.example:443#A\ntrojan://b@h.example:443#B";
        for stream in provider.incoming() {
            let mut stream = stream.unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let length = list.len();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {length}\r\n\r\n{list}"
            );
        }
    });
    let mut page = Page::on_proxies(cx);
    page.paste(&format!("http://{address}/sub?token=a"));
    page.click("add-pasted");
    assert_eq!(page.proxy_names(), ["A", "B"]);
    // The panel with the subscriptions shows the new one, and there is a way to it.
    page.click("subscriptions");
}

#[gpui_kit::test]
fn every_word_of_the_search_narrows_the_list(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.import(THREE);
    assert_eq!(page.proxy_names(), ["Oslo", "Paris", "Rome"]);
    page.press("secondary-f");
    page.write("socks5 198.51.100");
    assert_eq!(page.proxy_names(), ["Paris", "Rome"]);
    page.write(" rom");
    assert_eq!(page.proxy_names(), ["Rome"]);
}

/// Thousands of them may be checked at once, and nobody reads or sorts all of them for each.
#[gpui_kit::test]
fn a_check_changes_only_its_own_proxy(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.import(THREE);
    page.press("secondary-f");
    page.write("berlin");
    assert_eq!(page.proxy_names(), [""; 0]);
    let lists = Rc::new(Cell::new(0));
    let count = Rc::clone(&lists);
    let _subscription = page.window.update(|_, cx| {
        let proxies = Ui::global(cx).proxies.clone();
        cx.subscribe(&proxies, move |_, _: &Changed, _| {
            count.set(count.get() + 1);
        })
    });
    let mut card = page.proxies().remove(0);
    let report = json!({ "checked_at": 0, "exit": "known", "ip": "198.51.100.20",
        "datagrams": "yes", "place": { "country": "DE", "city": "Berlin" } });
    card.last_check = serde_json::from_value(report).unwrap();
    let is_checking = false;
    page.in_window(move |_, cx| {
        let proxies = Ui::global(cx).proxies.clone();
        proxies.update(cx, |proxies, cx| {
            proxies.learn_checks(vec![Checked { card, is_checking }], cx);
        });
    });
    assert_eq!(
        (page.proxy_names(), lists.get()),
        (vec!["Oslo".to_owned()], 0)
    );
}

/// Somebody has given the proxy another name between its check and the news of it.
#[gpui_kit::test]
fn a_check_takes_nothing_back(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.import(THREE);
    let old = page.proxies().remove(0);
    let mut new = old.clone();
    new.name = RouteName::new("Zagreb").unwrap();
    new.profiles = 2;
    let id = new.id;
    page.in_window(move |_, cx| {
        let proxies = Ui::global(cx).proxies.clone();
        proxies.update(cx, |proxies, cx| {
            proxies.learn(new.clone(), cx);
            let checked = |card| Checked {
                card,
                is_checking: false,
            };
            proxies.learn_checks(vec![checked(old)], cx);
            assert_eq!(proxies.card(id), Some(&new));
        });
    });
}

#[gpui_kit::test]
fn a_proxy_is_found_by_its_id_wherever_its_name_puts_it(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.import(THREE);
    let mut first = page.proxies().remove(0);
    first.name = RouteName::new("Zagreb").unwrap();
    page.window.update(|_, cx| {
        let store = Ui::global(cx).proxies.clone();
        store.update(cx, |store, cx| store.learn(first.clone(), cx));
        let store = store.read(cx);
        assert_eq!(store.cards().last(), Some(&first));
        for card in store.cards().iter() {
            assert_eq!(store.card(card.id), Some(card));
        }
        assert!(store.card(RouteId::new()).is_none());
    });
    assert_eq!(page.proxy_names().last().unwrap(), "Zagreb");
}

#[gpui_kit::test]
fn a_new_name_and_address_are_saved_when_the_person_leaves_the_field(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.import("socks5://198.51.100.1:1080#Paris");
    page.press("home");
    page.press("enter");
    // The first field of the window is the name.
    page.press("tab");
    page.press("secondary-a");
    page.write("Lyon");
    page.press("enter");
    assert_eq!(page.proxy_names(), ["Lyon"]);
    page.press("tab");
    page.press("secondary-a");
    page.write("198.51.100.9:99999");
    page.press("enter");
    let address = |page: &mut Page| match &page.proxies()[0].way {
        hp_domain::route::Way::Proxy(proxy) => proxy.address(),
        other => format!("{other:?}"),
    };
    assert_eq!(
        address(&mut page),
        "198.51.100.1:1080",
        "a port has five digits at most"
    );
    page.press("secondary-a");
    page.write("198.51.100.9:1090");
    page.press("enter");
    assert_eq!(address(&mut page), "198.51.100.9:1090");
    page.press("tab");
    page.press("secondary-a");
    page.write("1091");
    page.press("enter");
    assert_eq!(address(&mut page), "198.51.100.9:1091");
    page.press("shift-tab");
    page.press("secondary-a");
    page.write("proxy.example.com");
    page.press("enter");
    assert_eq!(address(&mut page), "proxy.example.com:1091");
}

#[gpui_kit::test]
fn a_whole_proxy_may_be_pasted_as_the_address(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.import("socks5://alice:old@198.51.100.1:1080#Paris");
    page.press("home");
    page.press("enter");
    page.press("tab");
    page.press("tab");
    for (pasted, wanted) in [
        (
            "http://bob:new@198.51.100.9:3128",
            "http://bob:new@198.51.100.9:3128#Paris",
        ),
        // An address alone changes nothing else.
        (
            "198.51.100.8:3129",
            "http://bob:new@198.51.100.8:3129#Paris",
        ),
        (
            "198.51.100.7:3130:carol:s3cret",
            "http://carol:s3cret@198.51.100.7:3130#Paris",
        ),
        (
            "socks5://198.51.100.6:1080",
            "socks5://198.51.100.6:1080#Paris",
        ),
    ] {
        page.press("secondary-a");
        page.write(pasted);
        page.press("enter");
        let request = RouteLink {
            route_id: page.proxies()[0].id,
            with_password: true,
        };
        assert_eq!(page.ask(request).link, wanted, "{pasted}");
    }
}

/// The core has not answered to the first change yet when the second one is made.
#[gpui_kit::test]
fn quick_changes_do_not_undo_each_other(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.window.update(|window, _| window.activate_window());
    page.import("socks5://198.51.100.1:1080#Paris");
    page.press("home");
    page.press("enter");
    page.press("tab");
    page.press("tab");
    page.key("secondary-a");
    page.window.simulate_input("198.51.100.9");
    page.key("tab");
    page.key("secondary-a");
    page.window.simulate_input("1090");
    page.key("tab");
    page.settle();
    let address = |page: &mut Page| match &page.proxies()[0].way {
        Way::Proxy(proxy) => proxy.address(),
        other => format!("{other:?}"),
    };
    assert_eq!(address(&mut page), "198.51.100.9:1090");

    // The same when the window goes away with the last one.
    page.press("shift-tab");
    page.key("secondary-a");
    page.window.simulate_input("1091");
    page.key("shift-tab");
    page.key("secondary-a");
    page.window.simulate_input("198.51.100.8");
    page.press("escape");
    assert_eq!(address(&mut page), "198.51.100.8:1091");
}

/// The core is asked in the message of the system: no task of the window runs after it.
#[gpui_kit::test]
fn an_address_is_saved_before_the_system_ends_the_program(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.import("socks5://198.51.100.1:1080#Paris");
    page.press("home");
    page.press("enter");
    page.press("tab");
    page.press("tab");
    page.press("secondary-a");
    page.write("198.51.100.9");
    let routes = page.end_with_the_system().routes;
    let paris = routes.iter().find(|card| card.name.as_str() == "Paris");
    let address = match &paris.unwrap().way {
        Way::Proxy(proxy) => proxy.address(),
        other => format!("{other:?}"),
    };
    assert_eq!(address, "198.51.100.9:1080");
}

/// What the last one of the window says about a proxy is told where it is seen.
#[gpui_kit::test]
fn a_complaint_stays_with_what_it_is_about(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.import("socks5://198.51.100.1:1080#Paris");
    page.press("home");
    page.press("enter");
    page.press("tab");
    page.press("tab");
    page.press("tab");
    page.press("secondary-a");
    page.write("99999");
    page.press("enter");
    let with_complaint = page.top("proxy-kind");
    // Another field is saved, and the list is read again.
    page.press("tab");
    page.press("tab");
    page.write("alice");
    page.press("enter");
    let login = |page: &mut Page| match &page.proxies()[0].way {
        Way::Proxy(proxy) => proxy.login.clone(),
        other => format!("{other:?}"),
    };
    assert_eq!(login(&mut page), "alice");
    assert_eq!(page.top("proxy-kind"), with_complaint);
    // The wrong port is still there: one letter less makes it right.
    page.press("shift-tab");
    page.press("shift-tab");
    page.press("end");
    page.press("backspace");
    page.press("enter");
    assert!(page.top("proxy-kind") < with_complaint);
    assert!(matches!(&page.proxies()[0].way, Way::Proxy(proxy) if proxy.port.get() == 9999));
}

#[gpui_kit::test]
fn a_second_mistake_does_not_hide_the_first(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.import("socks5://198.51.100.1:1080#Paris");
    page.press("home");
    page.press("enter");
    page.press("tab");
    page.press("tab");
    let write = |page: &mut Page, text: &str| {
        page.press("secondary-a");
        page.write(text);
        page.press("enter");
        page.top("proxy-kind")
    };
    let with_one = write(&mut page, "198.51.100.9:99999");
    page.press("tab");
    assert!(write(&mut page, "99999") > with_one, "each has its line");
    assert_eq!(write(&mut page, "1090"), with_one, "the first one is left");
}

#[gpui_kit::test]
fn a_refusal_after_the_window_is_told_once(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.import("socks5://alice:s3cret@198.51.100.1:1080#Paris");
    page.press("home");
    page.press("enter");
    page.click("proxy-kind");
    // SOCKS4 has no passwords, and the window is closed before the core has said so.
    let socks4 = page.bounds("menu-3").center();
    page.window.simulate_click(socks4, Modifiers::default());
    page.press("escape");
    assert!(page.window.debug_bounds("proxy-kind").is_none());
    assert_eq!(page.toasts(), 1);
}

#[gpui_kit::test]
fn a_choice_that_is_refused_is_told(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.import("socks5://alice:s3cret@198.51.100.1:1080#Paris");
    page.press("home");
    page.press("enter");
    let before = page.top("proxy-kind");
    // SOCKS4 has no passwords.
    page.choose("proxy-kind", "menu-3");
    assert!(
        page.top("proxy-kind") > before,
        "the refusal stands above the fields"
    );
    page.choose("proxy-kind", "menu-1");
    assert_eq!(page.top("proxy-kind"), before);
    assert!(matches!(
        &page.proxies()[0].way,
        Way::Proxy(proxy) if proxy.protocol == Protocol::Http
    ));
}

#[gpui_kit::test]
fn own_bridges_are_saved_when_the_window_is_closed(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.click("add-proxies");
    page.click("new-proxy-what-2");
    page.click("add-proxy");
    page.press("home");
    page.press("enter");
    page.choose("tor-bridges", "menu-3");
    page.press("tab");
    page.write("192.0.2.3:80 0123456789ABCDEF0123456789ABCDEF01234567");
    page.press("escape");
    let card = page.proxies().remove(0);
    assert_eq!(card.password, PasswordState::Set);
    assert!(matches!(&card.way, Way::Tor(tor) if tor.bridges == Bridges::Own));
}

#[gpui_kit::test]
fn a_window_goes_with_what_it_is_about(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.import("socks5://198.51.100.1:1080#Paris");
    page.press("home");
    page.press("enter");
    let is_open = |page: &mut Page| page.window.debug_bounds("card-close").is_some();
    assert!(is_open(&mut page));
    // Somebody else does it.
    let route_ids = vec![page.proxies()[0].id];
    page.ask(RouteDelete {
        route_ids,
        reassign_to: None,
    });
    assert!(!is_open(&mut page));
    // Nothing lies over the page any more.
    page.click("add-proxies");
    assert!(is_open(&mut page));
    page.press("escape");

    // The core knows nothing of this subscription, as if the last one had been deleted.
    let shell = page.shell();
    page.window.update(|_, cx| {
        let proxies = Ui::global(cx).proxies.clone();
        let card = json!({ "id": SubscriptionId::new(), "name": "Work", "host": "a.example",
            "refresh_hours": 24, "routes": 0, "gone": 0 });
        let card = serde_json::from_value(card).unwrap();
        proxies.update(cx, |proxies, cx| proxies.learn_subscription(card, cx));
        let screen = shell.read(cx).proxies().clone();
        screen.update(cx, ProxiesScreen::show_subscriptions);
    });
    page.window.run_until_parked();
    assert!(is_open(&mut page));
    page.import("socks5://198.51.100.1:1080#Paris");
    assert!(!is_open(&mut page));
}

#[gpui_kit::test]
fn a_late_answer_leaves_the_window_that_is_open_now(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.import("socks5://198.51.100.1:1080#Paris");
    let shell = page.shell();
    let add = page.window.update(|window, cx| {
        let screen = shell.read(cx).proxies().clone();
        screen.update(cx, |screen, cx| screen.pretend_add(window, cx))
    });
    page.press("escape");
    page.press("home");
    page.press("enter");
    let id = page.proxies()[0].id;
    for late in [Added::Proxies(vec![id]), Added::Subscription] {
        page.window
            .update(|_, cx| add.update(cx, |_, cx| cx.emit(late)));
        page.settle();
        assert!(page.window.debug_bounds("check-proxy").is_some());
    }
}

#[gpui_kit::test]
fn a_new_proxy_that_is_refused_is_told_of_when_the_window_is_closed(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.import("socks5://198.51.100.1:1080#Paris");
    let shell = page.shell();
    // The name is taken.
    page.in_window(|window, cx| {
        let screen = shell.read(cx).proxies().clone();
        let add = screen.update(cx, |screen, cx| screen.pretend_add(window, cx));
        add.update(cx, |add, cx| {
            add.pretend_line("socks5://198.51.100.2:1080#Paris", window, cx);
        });
    });
    let add = page.bounds("add-proxy").center();
    page.window.simulate_click(add, Modifiers::default());
    page.press("escape");
    assert_eq!((page.proxies().len(), page.toasts()), (1, 1));
}

/// The button that had the keyboard goes with the bar.
#[gpui_kit::test]
fn escape_chooses_nothing_wherever_the_keyboard_is(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.import(THREE);
    page.create("Shop", 3);
    let bars = [
        (Section::Routes, "chosen-check"),
        (Section::Profiles, "chosen-more"),
    ];
    for (section, button) in bars {
        page.go_to(section);
        page.press("home");
        page.press("space");
        assert!(page.window.debug_bounds(button).is_some());
        page.press("tab");
        page.press("escape");
        assert!(page.window.debug_bounds(button).is_none(), "{section:?}");
        // The keyboard is in the list again.
        page.press("down");
        page.press("enter");
        assert!(page.window.debug_bounds("card-close").is_some());
        page.press("escape");
    }
}

#[gpui_kit::test]
fn what_is_wrong_with_files_is_told(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    let folder = tempfile::tempdir().unwrap();
    let drop_files = |page: &mut Page, files: &[(&str, &[u8])]| {
        let write = |(name, text): &(&str, &[u8])| {
            let path = folder.path().join(name);
            std::fs::write(&path, text).unwrap();
            path
        };
        let paths: Vec<_> = files.iter().map(write).collect();
        let shell = page.shell();
        page.in_window(move |window, cx| {
            let screen = shell.read(cx).proxies().clone();
            screen.update(cx, |screen, cx| screen.take_files(paths, window, cx));
        });
        let is_open = page.window.debug_bounds("card-close").is_some();
        let toasts = page.window.update(|window, cx| {
            let toasts = window.notifications(cx).len();
            window.clear_notifications(cx);
            toasts
        });
        page.settle();
        (is_open, toasts)
    };
    let good = "socks5://198.51.100.1:1080#Paris";
    let with_rubbish = format!("{good}\nrubbish\n");
    // Some of it has come: the window goes, and the rest is told of beside the good news.
    let files = [
        ("a.txt", with_rubbish.as_bytes()),
        ("b.txt", &[0xff, 0xfe][..]),
    ];
    assert_eq!(drop_files(&mut page, &files), (false, 2));
    assert_eq!(page.proxy_names(), ["Paris"]);
    // Nothing has: the window says why.
    assert_eq!(
        drop_files(&mut page, &[("c.txt", good.as_bytes())]),
        (true, 0)
    );
}

/// The core has not answered yet when the person goes on.
#[gpui_kit::test]
fn what_is_given_while_something_is_added_is_not_lost(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.click("add-proxies");
    page.write("a.example.com");
    page.press("tab");
    page.write("108");
    page.key("enter");
    page.window.simulate_input("0");
    page.settle();
    assert_eq!(page.proxy_names(), ["a.example.com:108"]);
    // The next one is in the fields.
    page.click("add-proxies");
    page.click("add-proxy");
    assert_eq!(page.proxies().len(), 2);

    let folder = tempfile::tempdir().unwrap();
    let shell = page.shell();
    let screen = page.window.update(|_, cx| shell.read(cx).proxies().clone());
    let line = |number: u8| format!("socks5://198.51.100.{number}:1080#File {number}\n");
    page.window.update(|window, cx| {
        for number in [1, 2] {
            let file = folder.path().join(number.to_string());
            std::fs::write(&file, line(number)).unwrap();
            screen.update(cx, |screen, cx| screen.take_files(vec![file], window, cx));
        }
    });
    page.settle();
    assert_eq!(page.proxy_names()[2..], ["File 1", "File 2"]);

    page.paste(&line(3));
    let place = page.window.debug_bounds("add-pasted").unwrap().center();
    page.window.simulate_click(place, Modifiers::default());
    page.paste(&format!("{}{}", line(3), line(4)));
    assert_eq!(page.proxies().len(), 5);
    page.click("add-proxies");
    page.click("add-pasted");
    assert_eq!(page.proxies().len(), 6);
}

#[gpui_kit::test]
fn a_pasted_address_keeps_the_kind(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    let shell = page.shell();
    page.in_window(move |window, cx| {
        let screen = shell.read(cx).proxies().clone();
        let add = screen.update(cx, |screen, cx| screen.pretend_add(window, cx));
        add.update(cx, |add, cx| {
            add.pretend_kind("HTTP", window, cx);
            add.pretend_line("198.51.100.1:8080", window, cx);
        });
    });
    page.click("add-proxy");
    assert!(matches!(
        &page.proxies()[0].way,
        Way::Proxy(proxy) if proxy.protocol == Protocol::Http
    ));
}

#[gpui_kit::test]
fn a_chain_is_made_of_the_chosen_and_its_parts_cannot_be_deleted(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.import(THREE);
    page.work(Work::MakeChain, &["Rome", "Oslo"]);
    assert_eq!(page.proxy_names(), ["Oslo", "Paris", "Rome", "Цепочка"]);
    page.work(Work::Delete, &["Rome"]);
    page.click("confirm-yes");
    assert_eq!(page.proxies().len(), 4);
    page.work(Work::Delete, &["Цепочка", "Rome"]);
    page.click("confirm-yes");
    assert_eq!(page.proxy_names(), ["Oslo", "Paris"]);
}

/// Both links, "no password", a line and "delete": the rest is in the window itself.
#[gpui_kit::test]
fn the_menu_of_a_window_is_short_and_works(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.import("socks5://ann:s3cret@one.example:1080");
    page.press("home");
    page.press("enter");
    page.choose("proxy-more", "menu-2");
    assert_eq!(page.proxies()[0].password, PasswordState::None);
    // One link is left.
    page.click("proxy-more");
    assert!(page.window.debug_bounds("menu-3").is_none());
    page.click("menu-2");
    page.click("confirm-yes");
    assert_eq!(page.proxies(), []);
    assert!(page.window.debug_bounds("proxy-more").is_none());
}

#[gpui_kit::test]
fn the_profiles_of_a_proxy_are_shown_on_their_page(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.import(THREE);
    page.create("Shop", 3);
    let (shop, rome) = (page.profile("Shop 2").id, page.proxies()[2].id);
    page.in_window(move |window, cx| gate::give(vec![shop], |_, _| {})(vec![rome], window, cx));
    page.work(Work::ShowProfiles, &["Rome"]);
    assert_eq!(page.shown(), ["Shop 2"]);
    // A deleted proxy leaves its profiles without one.
    page.work(Work::Delete, &["Rome"]);
    page.click("confirm-yes");
    assert_eq!(page.profile("Shop 2").route_id, hp_domain::RouteId::DIRECT);
}

#[gpui_kit::test]
fn proxies_pasted_into_the_choice_are_given_out_one_by_one(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 3);
    let lists = page.lists();
    let mut ids: Vec<_> = lists
        .profiles
        .iter()
        .map(|card| (card.name.to_string(), card.id))
        .collect();
    ids.sort();
    let ids: Vec<_> = ids.into_iter().map(|(_, id)| id).collect();
    page.in_window(move |window, cx| pick::open(None, gate::give(ids, |_, _| {}), window, cx));
    page.write("socks5://198.51.100.1:1080 socks5://198.51.100.2:1080");
    page.press("enter");
    assert!(!page.has_dialog());
    assert_eq!(page.proxies().len(), 2);
    let route = |page: &mut Page, name: &str| page.profile(name).route_id;
    let first = route(&mut page, "Shop 1");
    assert_ne!(first, route(&mut page, "Shop 2"));
    assert_eq!(first, route(&mut page, "Shop 3"), "the third starts over");
    assert_ne!(first, hp_domain::RouteId::DIRECT);
}

/// The frame of a window, its row to tick and its buttons, as they are drawn.
#[gpui_kit::test]
fn a_question_has_one_left_edge_and_one_right_edge(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    let id = page.profile("Shop").id;
    page.in_window(move |_, cx| opening::press(opening::Press::Open, vec![id], cx));
    // The browser comes first: it is not here yet.
    page.click("browser-yes");
    let window = page.bounds("dialog-0");
    let row = page.bounds("gate-never-again");
    let (first, last) = (page.bounds("gate-cancel"), page.bounds("gate-choose"));
    let space = metrics::WINDOW_SPACE;
    assert_eq!(window.size.width, metrics::WINDOW);
    for (left, right) in [(row, row), (first, last)] {
        assert_eq!(left.left() - window.left(), space);
        assert_eq!(window.right() - right.right(), space);
    }
    assert_eq!(first.top() - row.bottom(), metrics::FOOT_SPACE);
    assert_eq!(window.bottom() - last.bottom(), space);
}

#[gpui_kit::test]
fn a_profile_without_a_proxy_asks_before_it_opens(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    let id = page.profile("Shop").id;
    let state = |page: &mut Page| page.lists().session(id).cloned();
    let open = |page: &mut Page| {
        page.in_window(move |_, cx| opening::press(opening::Press::Open, vec![id], cx));
    };
    let close = |page: &mut Page| {
        page.ask(ProfileStop {
            profile_ids: vec![id],
            force: false,
        });
    };
    open(&mut page);
    // Its browser is the first question, and nobody brings it in this test: that is as far as
    // the profile gets.
    page.click("browser-yes");
    assert!(page.has_dialog());
    assert_eq!(state(&mut page), None, "nothing starts before the answer");
    page.click("gate-never-again");
    page.click("gate-direct");
    let waits = Some(SessionState::AwaitsBrowser);
    assert_eq!(state(&mut page), waits);
    assert!(page.profile("Shop").skip_direct_prompt);
    close(&mut page);
    open(&mut page);
    assert!(!page.has_dialog(), "it was asked not to ask");
    assert_eq!(state(&mut page), waits);
    close(&mut page);

    let patch = json!({ "profile_id": id, "patch": { "skip_direct_prompt": false } });
    page.ask(serde_json::from_value::<ProfileUpdate>(patch).unwrap());
    page.in_window(|_, cx| {
        let settings = Ui::global(cx).settings.clone();
        settings.update(cx, |settings, cx| {
            settings.set_direct_policy(DirectPolicy::Deny, cx);
        });
    });
    open(&mut page);
    let refused = Some(SessionState::Failed(LaunchProblem::DirectForbidden));
    assert_eq!(state(&mut page), refused);
}

#[gpui_kit::test]
fn a_proxy_the_program_downloads_through_stays(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    page.import("socks5://198.51.100.1:1080#Paris");
    let paris = page.proxies()[0].id;
    let choose = |page: &mut Page, route| {
        page.in_window(move |_, cx| {
            let settings = Ui::global(cx).settings.clone();
            settings.update(cx, |settings, cx| settings.set_download_route(route, cx));
        });
    };
    choose(&mut page, Some(paris));
    page.work(Work::Delete, &["Paris"]);
    page.click("confirm-yes");
    assert_eq!(page.proxy_names(), ["Paris"]);
    choose(&mut page, None);
    page.work(Work::Delete, &["Paris"]);
    page.click("confirm-yes");
    assert_eq!(page.proxies().len(), 0);
}

/// Whoever has asked for silence in the small window finds it here again, and takes it back.
#[gpui_kit::test]
fn new_addresses_are_ignored_and_told_again_where_they_belong(cx: &mut TestAppContext) {
    let mut page = Page::on_proxies(cx);
    // High enough for everything in the windows.
    page.window.simulate_resize(size(px(1280.), px(1600.)));
    page.import("socks5://198.51.100.1:1080#Paris");
    let paris = page.proxies()[0].id;
    page.press("home");
    page.press("enter");
    for (answer, is_ignored) in [
        ("proxy-new-address-1", true),
        ("proxy-new-address-0", false),
    ] {
        page.click(answer);
        assert_eq!(page.proxies()[0].ignores_new_address, is_ignored);
    }
    page.press("escape");

    page.create("Shop", 1);
    page.go_to(Section::Profiles);
    page.press("home");
    page.press("enter");
    page.click("profile-rest");
    let is_there = |page: &mut Page| {
        page.bounds("profile-rest");
        page.window.debug_bounds("profile-new-address-1").is_some()
    };
    assert!(
        !is_there(&mut page),
        "without a proxy there is nothing to ignore"
    );
    let give = |page: &mut Page, route_id: RouteId| {
        let id = page.profile("Shop").id;
        let patch = json!({ "profile_id": id, "patch": { "route_id": route_id } });
        page.ask(serde_json::from_value::<ProfileUpdate>(patch).unwrap());
    };
    give(&mut page, paris);
    page.click("profile-new-address-1");
    assert!(page.profile("Shop").ignores_new_address);
    page.press("escape");
    page.press("secondary-z");
    assert!(
        !page.profile("Shop").ignores_new_address,
        "the keys take it back"
    );

    // What is ignored for the proxy cannot be told again here.
    page.press("enter");
    page.click("profile-rest");
    assert!(is_there(&mut page));
    let ignores = json!({ "route_id": paris, "ignores_new_address": true });
    page.ask(serde_json::from_value::<RouteUpdate>(ignores).unwrap());
    assert!(!is_there(&mut page));
}
