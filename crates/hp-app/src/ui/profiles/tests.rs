//! The page with the profiles on a platform without a screen, with a real core behind it.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Mutex;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{App, Modifiers, TestAppContext, VisualTestContext, Window, point, px, size};
use hp_domain::command::engines::{EngineCancel, EngineList};
use hp_domain::command::fingerprints::{
    Checking, FingerprintGet, FingerprintRestore, FingerprintUpdate, PresetCreate,
};
use hp_domain::command::profiles::{
    GroupCreate, ProfileClone, ProfilePatch, ProfileTrash, ProfileUpdate, StageCreate,
};
use hp_domain::command::routes::RouteCreate;
use hp_domain::engine::EngineState;
use hp_domain::error::{CommandError, ErrorCode};
use hp_domain::identity::{Computer, DeviceKind, DeviceParts, Monitor, Os, OsFamily};
use hp_domain::profile::{
    EngineId, GroupName, LabelColor, ProfileKind, ProfileName, Shape, StageName,
};
use hp_domain::route::NetProblem;
use hp_domain::session::{LaunchProblem, NetworkState, Session, SessionState};
use hp_domain::settings::{DirectPolicy, ListOrder, ProfileListSettings};
use hp_domain::{ProfileId, RouteId};
use serde_json::json;

use super::rows::Tab;
use super::screen::Work;
use super::{Changed, ProfilesStore, fingerprint, gate, labels, opening, presets, view};
use crate::ui::Ui;
use crate::ui::actions::DELETE;
use crate::ui::proxies::pick;
use crate::ui::testing::Page;
use crate::ui::{engines, i18n, window};

#[gpui_kit::test]
fn a_profile_is_made_from_the_keyboard_alone(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.press("secondary-n");
    // The suggested name is selected: typing replaces it.
    page.write("Shop");
    page.press("enter");
    assert_eq!(page.names(), ["Shop"]);
    // Its browser is not here, and that is the next question.
    page.press("escape");

    // Untouched, the suggestion is the name.
    page.press("secondary-n");
    page.press("enter");
    page.press("escape");
    page.press("secondary-n");
    page.press("enter");
    assert_eq!(page.names(), ["Shop", "Профиль 1", "Профиль 2"]);
}

/// Whoever quits hears whether something is going to be deleted.
#[gpui_kit::test]
fn an_open_disposable_profile_is_known_before_the_end(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let kept = page.create("Shop", 1).remove(0).id;
    let copy = page.ask(ProfileClone {
        profile_id: kept,
        name: ProfileName::new("Guest").unwrap(),
        engine: None,
        kind: Some(ProfileKind::Disposable),
    });
    page.settle();
    let mut with_open = |id: ProfileId| {
        page.window.update(|_, cx| {
            let store = Ui::global(cx).profiles.clone();
            store.update(cx, |store, cx| {
                let runs = SessionState::Running { since: 0 };
                store.take_sessions(vec![session(id, runs)], cx);
                store.lists().is_disposable_open()
            })
        })
    };
    assert!(!with_open(kept));
    assert!(with_open(copy.id));
}

#[gpui_kit::test]
fn a_second_press_does_not_make_a_second_profile(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.press("secondary-n");
    page.write("Shop");
    // Both arrive before the core has answered.
    page.key("enter");
    page.press("enter");
    assert_eq!(page.names(), ["Shop"]);
}

#[gpui_kit::test]
fn an_empty_name_is_refused_in_the_panel(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.press("secondary-n");
    page.press("backspace");
    page.press("enter");
    assert_eq!(page.names(), [""; 0]);
}

#[gpui_kit::test]
fn an_open_window_keeps_the_keyboard_until_escape(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 2);
    page.press("home");
    page.press("enter");
    let is_open = |page: &mut Page| page.window.debug_bounds("card-close").is_some();
    // More times than there is anything to stop at.
    for _ in 0..60 {
        page.key("tab");
        assert!(is_open(&mut page));
    }
    page.press("escape");
    assert!(!is_open(&mut page), "the keyboard has left the window");
    // It is back in the list.
    page.press("down");
    page.press(DELETE);
    assert_eq!(page.names(), ["Shop 1"]);
}

#[gpui_kit::test]
fn a_list_inside_a_menu_is_walked_with_the_keys(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    let group = page.ask(GroupCreate {
        name: GroupName::new("Ads").unwrap(),
        color: LabelColor::Blue,
    });
    page.press("secondary-a");
    page.click("chosen-more");
    // The pointer may be on any of the lines by now.
    let to_groups = [
        "home", "down", "down", "down", "down", "down", "down", "down",
    ];
    for key in to_groups.into_iter().chain(["right", "left"]) {
        page.key(key);
    }
    // Out of the list again: the walk begins anew.
    let to_ads = ["right", "home", "down", "down", "enter"];
    for key in to_groups.into_iter().chain(to_ads) {
        page.key(key);
    }
    page.settle();
    assert_eq!(page.lists().profiles[0].group_id, Some(group.id));
    // The menu is gone and the list has the keyboard again.
    page.press("escape");
    assert!(page.window.debug_bounds("chosen-more").is_none());
}

/// A copy, another browser, the pin, three files, the number and the bin, with two lines between.
#[gpui_kit::test]
fn the_menu_of_a_window_is_short_and_works(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    page.press("home");
    page.press("enter");
    page.choose("profile-more", "menu-2");
    assert!(page.lists().profiles[0].pinned);
    page.click("profile-more");
    assert!(page.window.debug_bounds("menu-10").is_none());
    page.click("menu-9");
    assert_eq!(page.lists().profiles.len(), 0);
    assert!(page.window.debug_bounds("profile-more").is_none());
}

#[gpui_kit::test]
fn a_profile_gets_the_picture_that_was_pressed(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    page.press("home");
    page.press("enter");
    page.click("picture");
    page.click("shapes-5");
    page.click("colors-4");
    let picture = |page: &mut Page| page.lists().profiles[0].picture;
    let chosen = picture(&mut page).unwrap();
    assert_eq!((chosen.shape, chosen.color), (Shape::Mail, LabelColor::Red));
    page.click("picture-own");
    assert_eq!(picture(&mut page), None);
}

#[gpui_kit::test]
fn the_list_is_searched_and_sorted_the_way_people_count(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 11);
    page.create("Ads", 1);
    let shown = page.shown();
    assert_eq!(shown[..3], ["Ads", "Shop 1", "Shop 2"]);
    assert_eq!(shown[11], "Shop 11");

    page.press("secondary-f");
    page.write("shop 1");
    assert_eq!(page.shown(), ["Shop 1", "Shop 10", "Shop 11"]);
    // A field that does not exist keeps the last result on screen.
    page.write(" grup:x");
    assert_eq!(page.shown(), ["Shop 1", "Shop 10", "Shop 11"]);
}

#[gpui_kit::test]
fn chosen_profiles_go_to_the_bin_and_come_back(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 3);
    page.press("home");
    page.press("space");
    page.press("down");
    page.press("space");
    page.press(DELETE);
    assert_eq!(page.names(), ["Shop 3"]);
    assert_eq!(page.lists().bin.len(), 2);
    page.press("secondary-z");
    assert_eq!(page.names(), ["Shop 1", "Shop 2", "Shop 3"]);
}

#[gpui_kit::test]
fn a_key_on_a_button_of_the_bar_is_not_for_the_rows(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 3);
    page.press("home");
    page.press("space");
    page.press("down");
    page.press("space");
    // Opening, the proxy, more, and the bin.
    for _ in 0..4 {
        page.press("tab");
    }
    page.tap("space");
    assert_eq!(page.names(), ["Shop 3"]);
    assert!(!page.is_open(), "the window of a profile was not asked for");
}

/// A screen reader is told of the row the arrows have come to, and of the line of a menu.
#[gpui_kit::test]
fn the_row_under_the_keyboard_is_told_to_a_screen_reader(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 2);
    page.press("home");
    page.press("down");
    let told = page.told();
    let row = told.under_the_arrows().unwrap()["label"].as_str().unwrap();
    assert!(row.contains("Shop 2"), "{row}");
    page.press("space");
    page.click("chosen-more");
    page.press("down");
    let told = page.told();
    assert_eq!(told.under_the_arrows().unwrap()["role"], "MenuItem");
}

/// Whoever does not see a row hears no more of it than its name while going through the list.
#[gpui_kit::test]
fn a_row_tells_a_screen_reader_all_that_is_in_it(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let id = page.create("Shop", 1).remove(0).id;
    page.ask(ProfileUpdate {
        profile_id: id,
        patch: ProfilePatch {
            pinned: Some(true),
            ..ProfilePatch::default()
        },
    });
    let row = |page: &mut Page| {
        page.press("home");
        let told = page.told();
        let label = &told.under_the_arrows().unwrap()["label"];
        label.as_str().unwrap().to_owned()
    };
    let closed = "Shop, Закреплён, Не открывался, Chrome, Реальный, Без прокси";
    assert_eq!(row(&mut page), closed);
    page.hear(vec![session(id, SessionState::Running { since: 0 })]);
    assert!(row(&mut page).starts_with("Shop, Открыт, Закреплён, "));
    page.window.update(|_, cx| {
        let store = Ui::global(cx).profiles.clone();
        store.update(cx, |store, cx| {
            store.pretend_failed(LaunchProblem::NoMemory, cx);
        });
    });
    let reason = page
        .window
        .update(|_, cx| opening::explain(&LaunchProblem::NoMemory, cx));
    let failed = format!("Shop, Закреплён, {reason}, ");
    assert!(row(&mut page).starts_with(&failed), "{}", row(&mut page));
}

/// A button in a line of a window is called by the name of the line and by what it shows.
#[gpui_kit::test]
fn a_value_is_told_with_its_name(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    page.press("home");
    page.press("enter");
    let all = page.told().all();
    for called in [
        "Прокси: Без прокси",
        "Отпечаток: Реальный",
        "Группа: Без группы",
    ] {
        assert!(all.iter().any(|words| words == called), "{called}: {all:?}");
    }
}

/// Not everything there is to press looks like a button.
#[gpui_kit::test]
fn the_keyboard_comes_to_pictures_and_to_headings(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    page.press("home");
    page.press("enter");
    page.tab_to("Аватар профиля");
    page.tap("enter");
    assert!(page.has_dialog());
    page.press("escape");
    page.press("escape");
    let order = |page: &mut Page| page.window.update(|_, cx| view::settings(cx).order);
    page.window.update(|_, cx| {
        let settings = Ui::global(cx).settings.clone();
        let list = ProfileListSettings {
            dense: true,
            ..ProfileListSettings::default()
        };
        settings.update(cx, |settings, cx| settings.set_profile_list(&list, cx));
    });
    page.settle();
    assert_ne!(order(&mut page), ListOrder::Stage);
    page.tab_to("Сортировка: Этап");
    page.tap("space");
    assert_eq!(order(&mut page), ListOrder::Stage);
}

#[gpui_kit::test]
fn a_question_is_told_to_a_screen_reader_before_its_buttons(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let id = page.create("Shop", 1).remove(0).id;
    page.window
        .update(|window, cx| gate::ask_about_direct(vec![id], vec![id], window, cx));
    page.settle();
    let [title, text] = page.window.update(|_, cx| {
        let title = i18n::text_counted("gate.direct.title", 1, cx);
        [title, i18n::text("gate.direct.text", cx)].map(|words| words.to_string())
    });
    let said = page.told().on_the_way_in();
    let place = |words: &String| said.iter().position(|said| said == words);
    assert!(place(&title).is_some(), "{said:?}");
    assert!(place(&title) < place(&text), "{said:?}");
}

#[gpui_kit::test]
fn a_screen_reader_hears_why_something_did_not_work(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    let reason = page.window.update(|_, cx| {
        let store = Ui::global(cx).profiles.clone();
        store.update(cx, |store, cx| {
            store.pretend_failed(LaunchProblem::NoMemory, cx);
        });
        opening::explain(&LaunchProblem::NoMemory, cx).to_string()
    });
    page.press("home");
    page.press("enter");
    let all = page.told().all();
    assert!(all.contains(&reason), "{all:?}");
    page.press("escape");

    // The field that is left to be corrected tells what is wrong with it.
    page.press("secondary-n");
    page.press("backspace");
    page.press("enter");
    let called = page.window.update(|_, cx| {
        let [name, refused] = ["name", "name_empty"];
        let text = |key| i18n::text(&format!("profiles.{key}"), cx);
        format!("{}. {}", text(name), text(refused))
    });
    let said = page.told().on_the_way_in();
    assert!(said.contains(&called), "{said:?}");
}

impl Page {
    /// Presses the button of the only toast on the screen, which stands in its corner.
    fn press_toast(&mut self) {
        let size = self.window.update(|window, _| window.viewport_size());
        let button = point(size.width - px(80.), size.height - px(60.));
        self.window.simulate_click(button, Modifiers::default());
        self.settle();
    }

    /// As if the core had told what its profiles are doing.
    fn hear(&mut self, sessions: Vec<Session>) {
        self.window.update(|_, cx| {
            let profiles = Ui::global(cx).profiles.clone();
            profiles.update(cx, |profiles, cx| profiles.take_sessions(sessions, cx));
        });
        self.settle();
    }

    fn is_open(&mut self) -> bool {
        self.window.debug_bounds("card-close").is_some()
    }
}

pub(super) fn session(profile_id: ProfileId, state: SessionState) -> Session {
    Session {
        profile_id,
        state,
        network: None,
        cut: None,
        new_address: None,
        route_id: None,
        hold: None,
    }
}

#[gpui_kit::test]
fn the_button_of_a_toast_takes_back_what_the_toast_tells_of(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 3);
    page.press("home");
    page.press(DELETE);
    assert_eq!(page.names(), ["Shop 2", "Shop 3"]);
    // A later change has no toast, only the keys.
    page.press("home");
    page.press("secondary-p");
    page.press_toast();
    assert_eq!(page.names(), ["Shop 1", "Shop 2", "Shop 3"]);
    let pinned = |page: &mut Page| {
        let lists = page.lists();
        lists.profiles.iter().filter(|card| card.pinned).count()
    };
    assert_eq!(pinned(&mut page), 1);
    page.press("secondary-z");
    assert_eq!(pinned(&mut page), 0);
}

/// `Ctrl+Z` is for the last thing the person has done, and for nothing else.
#[gpui_kit::test]
fn the_keys_take_back_the_last_change_alone(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let id = page.create("Shop", 1)[0].id;
    let group = page.ask(GroupCreate {
        name: GroupName::new("Ads").unwrap(),
        color: LabelColor::Blue,
    });
    let now = |page: &mut Page| {
        let card = page.lists().profiles[0].clone();
        (card.pinned, card.group_id)
    };
    page.press("home");
    page.press("secondary-p");
    // Somebody else changes it meanwhile.
    page.ask(ProfileUpdate {
        profile_id: id,
        patch: ProfilePatch {
            group_id: Some(Some(group.id)),
            ..ProfilePatch::default()
        },
    });
    assert_eq!(now(&mut page), (true, Some(group.id)));
    page.press("secondary-z");
    assert_eq!(now(&mut page), (false, Some(group.id)));

    // A change in the window of the profile is the last one as well.
    page.press("secondary-p");
    page.press("enter");
    page.choose("profile-group", "menu-0");
    page.press("escape");
    assert_eq!(now(&mut page), (true, None));
    page.press("secondary-z");
    assert_eq!(now(&mut page), (true, Some(group.id)));
    page.press("secondary-z");
    assert_eq!(
        now(&mut page),
        (true, Some(group.id)),
        "there is one way back"
    );
}

/// The person wants the last change back, and not the one before it.
#[gpui_kit::test]
fn the_keys_do_nothing_after_what_cannot_be_taken_back(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 2);
    let pinned = |page: &mut Page| {
        let cards = page.lists().profiles;
        let pinned = cards.iter().filter(|card| card.pinned);
        pinned.map(|card| card.id).collect::<Vec<_>>()
    };
    let acts: [fn(&mut Page); 4] = [
        |page| {
            page.press("secondary-n");
            page.press("enter");
            // Its browser is not here yet.
            page.press("escape");
        },
        |page| {
            page.press("secondary-d");
            page.press("escape");
            page.press("escape");
        },
        |page| {
            let id = page.lists().profiles[0].id;
            page.window
                .update(|window, cx| fingerprint::renew(&[id], window, cx));
            page.settle();
        },
        |page| {
            let device = presets::Source::Profile(page.lists().profiles[0].id);
            page.window
                .update(|window, cx| presets::save(device, window, cx));
            page.settle();
            page.write("Office");
            page.press("enter");
            assert_eq!(page.lists().presets.len(), 1);
        },
    ];
    for act in acts {
        page.press("home");
        page.press("secondary-p");
        let before = pinned(&mut page);
        act(&mut page);
        page.press("secondary-z");
        assert_eq!(pinned(&mut page), before);
    }
}

#[gpui_kit::test]
fn an_old_change_is_not_taken_back_by_the_keys(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    page.press("home");
    page.press("secondary-p");
    page.window.executor().advance_clock(super::undo::IN_MIND);
    page.press("secondary-z");
    assert!(page.lists().profiles[0].pinned);
}

#[gpui_kit::test]
fn a_window_goes_with_its_profile(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let id = page.create("Shop", 1)[0].id;
    page.press("home");
    page.press("enter");
    assert!(page.is_open());
    // Somebody else does it.
    page.ask(ProfileTrash {
        profile_ids: vec![id],
    });
    assert!(!page.is_open());
    // Nothing lies over the page any more.
    page.click("new-profile");
    assert!(page.is_open());
}

#[gpui_kit::test]
fn nothing_but_the_bin_is_for_what_is_in_it(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    page.press("home");
    page.press(DELETE);
    let screen = page.screen();
    page.window
        .update(|_, cx| screen.update(cx, |screen, cx| screen.open_tab(Tab::Bin, cx)));
    page.settle();
    for keys in ["f2", "secondary-p", "secondary-d", "secondary-enter"] {
        page.press("home");
        page.press(keys);
        assert!(!page.has_dialog(), "{keys}");
        // No window lies over the page.
        page.click("empty-bin");
        assert!(page.has_dialog(), "{keys}");
        page.press("escape");
    }
    assert_eq!(page.lists().bin.len(), 1);
}

#[gpui_kit::test]
fn what_is_chosen_stays_chosen_after_a_refusal(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 3);
    page.press("home");
    page.press("secondary-enter");
    page.click("browser-yes");
    page.click("gate-direct");
    // One of the two waits for its browser, so neither goes to the bin.
    page.press("space");
    page.press("down");
    page.press("space");
    page.press(DELETE);
    assert_eq!(page.names().len(), 3);
    page.press("secondary-p");
    let lists = page.lists();
    let pinned = lists.profiles.iter().filter(|card| card.pinned);
    assert_eq!(pinned.count(), 2);
}

#[gpui_kit::test]
fn questions_wait_for_each_other(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let cards = page.create("Shop", 2);
    page.window
        .update(|window, cx| labels::open(labels::List::Groups, window, cx));
    page.settle();
    let foreign = LaunchProblem::ForeignExtensions {
        names: vec!["Switch".to_owned()],
    };
    let changes = Vec::new();
    let problems = [LaunchProblem::Computer { changes }, foreign];
    let ids = cards.iter().map(|card| card.id);
    let sessions = ids.zip(problems.map(SessionState::Failed));
    page.hear(sessions.map(|(id, state)| session(id, state)).collect());
    let is_there = |page: &mut Page, button| page.window.debug_bounds(button).is_some();
    let buttons = ["confirm-yes", "gate-fit-computer"];
    assert!(buttons.iter().all(|button| !is_there(&mut page, button)));
    page.press("escape");
    assert!(is_there(&mut page, "confirm-yes"), "the groups are closed");
    page.press("escape");
    assert!(is_there(&mut page, "gate-fit-computer"));
    page.press("escape");
    assert!(!page.has_dialog());
}

/// The browser has met the same extension again before anybody has looked.
#[gpui_kit::test]
fn a_question_that_comes_back_at_once_is_asked_again(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let id = page.create("Shop", 1)[0].id;
    let asks = || {
        let names = vec!["Switch".to_owned()];
        let problem = LaunchProblem::ForeignExtensions { names };
        vec![session(id, SessionState::Failed(problem))]
    };
    page.hear(asks());
    page.press("escape");
    assert!(!page.has_dialog());
    page.window.update(|_, cx| {
        let profiles = Ui::global(cx).profiles.clone();
        profiles.update(cx, |profiles, cx| {
            profiles.learn_sessions(vec![session(id, SessionState::Queued)], cx);
            profiles.take_sessions(asks(), cx);
        });
    });
    page.settle();
    assert!(page.has_dialog());
}

/// A new profile with a proxy, and that proxy.
fn behind_a_proxy(page: &mut Page) -> (ProfileId, RouteId) {
    let id = page.create("Shop", 1)[0].id;
    let proxy = json!({ "kind": "proxy", "protocol": "socks5", "host": "127.0.0.1", "port": 1080 });
    let proxy = serde_json::from_value::<RouteCreate>(proxy).unwrap();
    let route_id = page.ask(proxy).id;
    let patch = json!({ "profile_id": id, "patch": { "route_id": route_id } });
    page.ask(serde_json::from_value::<ProfileUpdate>(patch).unwrap());
    (id, route_id)
}

/// Its browser has not started, so there is no stopped traffic to tell of either.
#[gpui_kit::test]
fn a_profile_whose_proxy_does_not_work_gets_another_and_opens(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let (id, broken) = behind_a_proxy(&mut page);
    let reason = NetProblem::ServerSilent;
    let problems = [
        LaunchProblem::Proxy { hop: 0, reason },
        LaunchProblem::ExitUnknown,
    ];
    let [silent, unknown] =
        problems.map(|problem| vec![session(id, SessionState::Failed(problem))]);
    let waits = SessionState::AwaitsBrowser;
    page.press("home");
    page.press("secondary-enter");
    page.click("browser-yes");
    page.hear(silent);
    page.click("gate-again");
    assert_eq!(page.lists().session(id), Some(&waits));
    page.hear(unknown.clone());
    page.click("gate-choose");
    page.write("socks5://198.51.100.1:1080");
    page.press("enter");
    let given = page.lists().profiles[0].route_id;
    assert!(given != broken && given != RouteId::DIRECT);
    assert_eq!(page.lists().session(id), Some(&waits));

    // This computer is offline, and no proxy would help.
    let patch = json!({ "profile_id": id, "patch": { "route_id": RouteId::DIRECT } });
    page.ask(serde_json::from_value::<ProfileUpdate>(patch).unwrap());
    page.hear(unknown);
    assert!(!page.has_dialog());
}

/// Whoever has forbidden to go without a proxy is offered no way around that.
#[gpui_kit::test]
fn a_proxy_that_is_switched_off_is_asked_about(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let (id, _) = behind_a_proxy(&mut page);
    let asks = |is_sure| {
        let problem = LaunchProblem::Bare {
            is_sure,
            place: None,
        };
        vec![session(id, SessionState::Failed(problem))]
    };
    page.press("home");
    page.press("secondary-enter");
    page.click("browser-yes");
    page.hear(asks(true));
    page.click("gate-bare");
    let waits = SessionState::AwaitsBrowser;
    assert_eq!(page.lists().session(id), Some(&waits));

    page.window.update(|_, cx| {
        let settings = Ui::global(cx).settings.clone();
        settings.update(cx, |settings, cx| {
            settings.set_direct_policy(DirectPolicy::Deny, cx);
        });
    });
    page.settle();
    page.hear(asks(false));
    assert!(page.has_dialog());
    assert!(page.window.debug_bounds("gate-bare").is_none());
    assert!(page.window.debug_bounds("gate-choose").is_some());
}

#[gpui_kit::test]
fn a_profile_that_got_its_proxy_goes_on_to_open(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let id = page.create("Shop", 1)[0].id;
    page.press("home");
    page.press("secondary-enter");
    page.click("browser-yes");
    page.click("gate-choose");
    page.write("socks5://198.51.100.1:1080");
    page.press("enter");
    assert_ne!(page.lists().profiles[0].route_id, RouteId::DIRECT);
    let waits = SessionState::AwaitsBrowser;
    assert_eq!(page.lists().session(id), Some(&waits));
}

#[gpui_kit::test]
fn an_open_profile_is_asked_about_another_proxy_only(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let id = page.create("Shop", 1)[0].id;
    let give = |page: &mut Page, route| {
        page.window
            .update(|window, cx| gate::give(vec![id], |_, _| {})(vec![route], window, cx));
        page.settle();
    };
    page.window.update(|window, cx| {
        pick::open(None, gate::give(vec![id], |_, _| {}), window, cx);
    });
    page.settle();
    page.write("socks5://198.51.100.1:1080");
    page.press("enter");
    let own = page.lists().profiles[0].route_id;
    let goes = |route_id| Session {
        route_id: Some(route_id),
        ..session(id, SessionState::Running { since: 0 })
    };
    // Until it closes it goes the way it has opened with, whatever it has got since.
    for (route, is_another) in [
        (own, false),
        (RouteId::DIRECT, true),
        (RouteId::DIRECT, true),
        (own, false),
    ] {
        page.hear(vec![goes(own)]);
        assert_eq!(page.lists().way_of(id), Some(own));
        give(&mut page, route);
        assert_eq!(page.has_dialog(), is_another);
        page.press("escape");
        assert_eq!(page.lists().profiles[0].route_id, route);
    }
}

/// Each of them gets a proxy of its own, and none of the open ones goes through it yet.
#[gpui_kit::test]
fn open_profiles_are_asked_about_several_proxies_too(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let ids: Vec<_> = page.create("Shop", 3).iter().map(|card| card.id).collect();
    let goes_bare = |id: &ProfileId| Session {
        route_id: Some(RouteId::DIRECT),
        ..session(*id, SessionState::Running { since: 0 })
    };
    page.hear(ids[..2].iter().map(goes_bare).collect());
    page.window
        .update(move |window, cx| pick::open(None, gate::give(ids, |_, _| {}), window, cx));
    page.settle();
    // Nobody listens there.
    page.write("socks5://127.0.0.1:1 socks5://127.0.0.1:2 socks5://127.0.0.1:3");
    page.press("enter");
    assert!(page.has_dialog());
    page.click("proxy-now");
    assert!(page.has_dialog(), "it says which of them do not work");
}

/// Nothing has been given, so there is nothing to ask about.
#[gpui_kit::test]
fn a_proxy_that_was_refused_is_not_asked_about(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let id = page.create("Shop", 1)[0].id;
    page.hear(vec![session(id, SessionState::Running { since: 0 })]);
    page.window.update(|window, cx| {
        gate::give(vec![id], |_, _| {})(vec![RouteId::new()], window, cx);
    });
    page.settle();
    assert_eq!((page.has_dialog(), page.toasts()), (false, 1));
}

#[gpui_kit::test]
fn what_goes_wrong_without_the_window_is_told_when_it_opens_again(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.reopen_after(|cx| {
        for text in ["one", "two", "one"] {
            window::tell_error(&text.into(), cx);
        }
    });
    assert_eq!(page.toasts(), 2);
    page.reopen();
    assert_eq!(page.toasts(), 0);
}

#[gpui_kit::test]
fn a_refusal_names_the_profile_that_is_in_the_way(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let shop = page.create("Shop", 2)[1].id;
    let mut told = |id: ProfileId| {
        let id = id.to_string();
        let error = CommandError::new(ErrorCode::ProfileRunning, [("profile_id", &*id)]);
        page.window
            .update(|_, cx| window::explain(&error, cx).to_string())
    };
    let one = "Ничего не изменено. «Shop 2»: Сначала закройте этот профиль.";
    assert_eq!(told(shop), one);
    let unknown = "Сначала закройте этот профиль.";
    assert_eq!(told(ProfileId::new()), unknown);
}

/// Whoever is in the name of a profile has not changed it by that.
#[gpui_kit::test]
fn a_field_nobody_wrote_in_follows_the_core(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.window.update(|window, _| window.activate_window());
    let id = page.create("Shop", 1)[0].id;
    let rename = |page: &mut Page, name: &str| {
        let patch = ProfilePatch {
            name: Some(ProfileName::new(name).unwrap()),
            ..ProfilePatch::default()
        };
        page.ask(ProfileUpdate {
            profile_id: id,
            patch,
        });
    };
    page.press("home");
    page.press("f2");
    rename(&mut page, "Store");
    page.press("tab");
    assert_eq!(page.names(), ["Store"]);
    page.press("escape");

    // What was written wins, whoever changes it meanwhile.
    page.press("home");
    page.press("f2");
    page.write("Mine");
    rename(&mut page, "Theirs");
    page.press("enter");
    assert_eq!(page.names(), ["Mine"]);
}

/// The traffic of an open profile changes every second, and how far its data are encrypted ten times
/// as often. Nothing is searched or read for either, and for the traffic nothing is drawn.
#[gpui_kit::test]
fn what_goes_on_in_a_profile_changes_no_list(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let id = page.create("Shop", 1)[0].id;
    let heard = Rc::new(Cell::new((0, 0)));
    let (changed, noticed) = (Rc::clone(&heard), Rc::clone(&heard));
    let _subscriptions = page.window.update(|_, cx| {
        let profiles = Ui::global(cx).profiles.clone();
        let count = |heard: &Cell<(usize, usize)>, lists, any| {
            let (before, all) = heard.get();
            heard.set((before + lists, all + any));
        };
        [
            cx.subscribe(&profiles, move |_, _: &Changed, _| count(&changed, 1, 0)),
            cx.observe(&profiles, move |_, _| count(&noticed, 0, 1)),
        ]
    });
    let with_traffic = |down| Session {
        network: Some(NetworkState {
            down,
            ..NetworkState::default()
        }),
        ..session(id, SessionState::Running { since: 0 })
    };
    for down in [0, 1000, 2000] {
        page.hear(vec![with_traffic(down)]);
        assert_eq!(heard.get(), (1, 1));
    }
    page.window.update(|_, cx| {
        let traffic = Ui::global(cx).profiles.read(cx).traffic(id);
        assert_eq!(traffic.unwrap().down, 2000);
    });

    page.hear(Vec::new());
    heard.set((0, 0));
    for (done, expected) in [(1, (1, 1)), (2, (1, 2))] {
        let state = SessionState::Sealing { done, whole: 9 };
        page.hear(vec![session(id, state)]);
        assert_eq!(heard.get(), expected);
    }
}

#[gpui_kit::test]
fn a_pin_puts_the_profile_on_top(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 3);
    page.press("end");
    page.press("secondary-p");
    assert_eq!(page.shown(), ["Shop 3", "Shop 1", "Shop 2"]);
    page.press("secondary-p");
    assert_eq!(page.shown(), ["Shop 1", "Shop 2", "Shop 3"]);
}

#[gpui_kit::test]
fn a_new_name_is_saved_however_the_person_leaves_the_field(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 2);
    // A field learns that it was left only in the window people work with.
    page.window.update(|window, _| window.activate_window());
    page.settle();
    for (leave, name) in [
        ("enter", "By Enter"),
        ("tab", "By Tab"),
        ("escape", "By Esc"),
    ] {
        page.press("home");
        page.press("f2");
        page.write(name);
        page.press(leave);
        assert!(page.names().contains(&name.to_owned()), "{leave}");
        page.press("escape");
    }

    // The panel is replaced by that of another profile.
    page.press("home");
    page.press("f2");
    page.write("By click");
    let other = page.lists().profiles[1].id;
    let screen = page.screen();
    page.window.update(|window, cx| {
        screen.update(cx, |screen, cx| {
            screen.run(super::screen::Work::Open, vec![other], window, cx);
        });
    });
    page.settle();
    assert!(page.names().contains(&"By click".to_owned()));
}

/// Nobody tells the field that it has been left.
#[gpui_kit::test]
fn what_is_being_typed_outlives_the_window_and_the_program(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    let rename = |page: &mut Page, name| {
        page.press("home");
        page.press("f2");
        page.write(name);
    };
    rename(&mut page, "Store");
    page.reopen();
    assert_eq!(page.names(), ["Store"]);
    rename(&mut page, "Market");
    assert_eq!(page.quit().profiles[0].name.as_str(), "Market");
}

fn typing_a_name(cx: &mut TestAppContext) -> Page {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    page.press("home");
    page.press("f2");
    page.write("Market");
    page
}

/// The person types while a new version waits for its turn.
#[gpui_kit::test]
fn what_is_being_typed_outlives_an_end_nobody_in_the_window_has_asked_for(cx: &mut TestAppContext) {
    let page = typing_a_name(cx);
    assert_eq!(page.end_by_the_core().profiles[0].name.as_str(), "Market");
}

#[gpui_kit::test]
fn the_program_saves_everything_before_the_system_ends_it(cx: &mut TestAppContext) {
    let page = typing_a_name(cx);
    assert_eq!(
        page.end_with_the_system().profiles[0].name.as_str(),
        "Market"
    );
}

#[gpui_kit::test]
fn a_copy_has_a_name_of_its_own(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    page.press("home");
    page.press("secondary-d");
    assert_eq!(page.names(), ["Shop", "Shop копия"]);
    // Its name is ready to be written over.
    page.write("Store");
    page.press("enter");
    assert_eq!(page.names(), ["Shop", "Store"]);
}

#[gpui_kit::test]
fn deleting_for_good_asks_first(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let ids: Vec<_> = page.create("Shop", 3).iter().map(|card| card.id).collect();
    let trash = |page: &mut Page, ids: &[ProfileId]| {
        page.ask(ProfileTrash {
            profile_ids: ids.to_vec(),
        });
    };
    let ask = |page: &mut Page| {
        let ids = ids[..2].to_vec();
        page.window.update(|window, cx| {
            super::ask_to_purge(ids.clone(), window, cx);
            assert!(window.has_active_dialog(cx), "before the files are counted");
            super::ask_to_purge(ids, window, cx);
        });
        page.settle();
    };
    trash(&mut page, &ids[..2]);
    ask(&mut page);
    page.press("escape");
    assert!(!page.has_dialog(), "a second press asks nothing more");
    assert_eq!(page.lists().bin.len(), 2);

    // The question is about these two, whatever comes into the bin meanwhile.
    ask(&mut page);
    trash(&mut page, &ids[2..]);
    let yes = page.bounds("confirm-yes").center();
    page.window.simulate_click(yes, Modifiers::default());
    assert!(page.has_dialog(), "it stays until the core has done it");
    page.settle();
    assert!(!page.has_dialog());
    let bin = page.lists().bin;
    let left: Vec<_> = bin.iter().map(|card| card.id).collect();
    assert_eq!(left, ids[2..]);
}

#[gpui_kit::test]
fn a_group_is_added_in_its_dialog_and_deleted_groups_leave_the_panel(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.window
        .update(|window, cx| labels::open(labels::List::Groups, window, cx));
    page.settle();
    page.write("Shop");
    page.press("enter");
    page.write("shop");
    page.press("enter");
    let groups = page.lists().groups;
    assert_eq!(groups.len(), 1, "the same name in another case");
    // What was refused is still there to be corrected.
    page.write(" 2");
    page.press("enter");
    let groups = page.lists().groups;
    assert_eq!(groups[1].name.as_str(), "shop 2");
    page.press("escape");
    assert!(!page.has_dialog());
}

/// In a long list the next group comes under the pointer as soon as the first one is gone.
#[gpui_kit::test]
fn a_double_click_on_the_bin_deletes_one_group(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let groups: Vec<_> = (0..20)
        .map(|number| {
            page.ask(GroupCreate {
                name: GroupName::new(&format!("Shop {number}")).unwrap(),
                color: LabelColor::Blue,
            })
        })
        .collect();
    page.window
        .update(|window, cx| labels::open(labels::List::Groups, window, cx));
    page.settle();
    let bin = page.bounds(format!("group-{}-delete", groups[0].id).leak());
    page.click_twice(bin.center());
    assert_eq!(page.lists().groups[..], groups[1..]);
}

/// The row of the group tells of none.
#[gpui_kit::test]
fn a_group_is_not_taken_from_profiles_in_the_bin_without_a_question(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let group = page.ask(GroupCreate {
        name: GroupName::new("Shop").unwrap(),
        color: LabelColor::Blue,
    });
    let profile_id = page.create("Shop", 1)[0].id;
    page.ask(ProfileUpdate {
        profile_id,
        patch: ProfilePatch {
            group_id: Some(Some(group.id)),
            ..ProfilePatch::default()
        },
    });
    page.ask(ProfileTrash {
        profile_ids: vec![profile_id],
    });
    page.window
        .update(|window, cx| labels::open(labels::List::Groups, window, cx));
    page.settle();
    page.click(format!("group-{}-delete", group.id).leak());
    assert_eq!(page.lists().groups.len(), 1);
    page.click("confirm-yes");
    assert_eq!(page.lists().groups.len(), 0);
}

/// Many people open everything with a double click.
#[gpui_kit::test]
fn a_double_click_on_a_row_opens_its_window(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let id = page.create("Shop", 1)[0].id;
    let end = page.bounds(format!("{id}-end").leak());
    let row = point(end.left() - px(30.), end.center().y);
    page.click_twice(row);
    assert!(page.is_open(), "the second press has closed it");
}

/// Without animations a dialog goes at once, and its fields do not hear that they were left.
#[gpui_kit::test]
fn a_renamed_group_is_saved_when_the_dialog_is_closed(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.window.update(|_, cx| cx.set_reduce_motion(true));
    page.ask(GroupCreate {
        name: GroupName::new("Shop").unwrap(),
        color: LabelColor::Blue,
    });
    page.window
        .update(|window, cx| labels::open(labels::List::Groups, window, cx));
    page.settle();
    // From the field for a new one by the button that deletes to the name of the only group.
    page.press("shift-tab");
    page.press("shift-tab");
    page.press("secondary-a");
    page.write("Store");
    page.press("escape");
    assert!(!page.has_dialog());
    assert_eq!(page.lists().groups[0].name.as_str(), "Store");
}

/// The name is on its way to the core when its dialog is closed.
#[gpui_kit::test]
fn a_refused_name_of_a_closed_dialog_is_told_once(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.window.update(|_, cx| cx.set_reduce_motion(true));
    for name in ["Ads", "Shop"] {
        page.ask(GroupCreate {
            name: GroupName::new(name).unwrap(),
            color: LabelColor::Blue,
        });
    }
    page.window
        .update(|window, cx| labels::open(labels::List::Groups, window, cx));
    page.settle();
    // By the buttons that delete the last one and move it up to its name.
    for _ in 0..3 {
        page.press("shift-tab");
    }
    page.press("secondary-a");
    page.write("Ads");
    page.key("enter");
    page.press("escape");
    assert_eq!((page.has_dialog(), page.toasts()), (false, 1));
}

/// The answer comes when the dialog it belongs to is on its way out and another one is open.
#[gpui_kit::test]
fn an_answer_closes_only_its_own_dialog(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let id = page.create("Shop", 1)[0].id;
    page.window.update(|window, cx| {
        presets::save(presets::Source::Profile(id), window, cx);
    });
    page.settle();
    page.write("Old one");
    page.key("enter");
    page.key("escape");
    page.window
        .update(|window, cx| labels::open(labels::List::Groups, window, cx));
    page.settle();
    assert_eq!(page.lists().presets.len(), 1);
    assert!(page.has_dialog(), "the groups are still open");
}

/// Whoever has closed the window has not seen what was wrong in it.
#[gpui_kit::test]
fn a_refusal_is_told_even_when_its_window_is_closed(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let id = page.create("Shop", 1)[0].id;
    let taken = serde_json::json!({ "name": "Old one", "profile_id": id });
    page.ask(serde_json::from_value::<PresetCreate>(taken).unwrap());
    let save = |page: &mut Page| {
        page.window.update(|window, cx| {
            presets::save(presets::Source::Profile(id), window, cx);
        });
        page.settle();
        page.write("Old one");
    };
    save(&mut page);
    page.press("enter");
    assert!(page.has_dialog(), "it is told in the window");
    assert_eq!(page.toasts(), 0);
    page.press("escape");

    save(&mut page);
    page.key("enter");
    page.key("escape");
    page.settle();
    assert_eq!((page.has_dialog(), page.toasts()), (false, 1));
}

#[gpui_kit::test]
fn a_group_deleted_meanwhile_does_not_stop_the_creation(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let group = page.ask(GroupCreate {
        name: GroupName::new("Shop").unwrap(),
        color: LabelColor::Blue,
    });
    let stage = page.ask(StageCreate {
        name: StageName::new("New").unwrap(),
        color: LabelColor::Gray,
    });
    let screen = page.screen();
    page.window.update(|_, cx| {
        screen.update(cx, |screen, cx| screen.open_tab(Tab::Group(group.id), cx));
    });
    page.settle();
    page.press("secondary-n");
    page.ask(hp_domain::command::profiles::GroupDelete { group_id: group.id });
    page.press("enter");
    let lists = page.lists();
    let [card] = &lists.profiles[..] else {
        panic!("{:?}", lists.profiles);
    };
    assert_eq!(card.name.as_str(), "Shop 1");
    assert_eq!((card.group_id, card.stage_id), (None, Some(stage.id)));
}

/// The group of the open tab, or the one that was chosen in the window.
#[gpui_kit::test]
fn a_new_profile_is_in_no_group_nobody_has_chosen(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let group = page.ask(GroupCreate {
        name: GroupName::new("Ads").unwrap(),
        color: LabelColor::Blue,
    });
    let screen = page.screen();
    let turn_to = |page: &mut Page, tab| {
        page.window
            .update(|_, cx| screen.update(cx, |screen, cx| screen.open_tab(tab, cx)));
        page.settle();
    };
    turn_to(&mut page, Tab::Group(group.id));
    page.press("secondary-n");
    page.press("escape");
    turn_to(&mut page, Tab::All);
    page.press("secondary-n");
    page.write("Shop");
    page.press("enter");
    assert_eq!(page.lists().profiles[0].group_id, None);
    page.press("escape");

    page.press("secondary-n");
    page.write("Shop 2");
    page.click("new-more");
    page.choose("new-group", "menu-1");
    page.press("escape");
    page.press("secondary-n");
    page.press("enter");
    let lists = page.lists();
    let mut in_group = lists.profiles.iter().filter(|card| card.group_id.is_some());
    assert_eq!(in_group.next().unwrap().name.as_str(), "Shop 2");
}

#[gpui_kit::test]
fn a_new_fingerprint_is_shown_and_can_be_taken_back(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    let id = page.lists().profiles[0].id;
    let seed = |page: &mut Page| {
        let shown = page.ask(FingerprintGet { profile_id: id });
        (shown.identity.seed, shown.history)
    };
    let (first, _) = seed(&mut page);
    let screen = page.screen();
    page.window.update(|window, cx| {
        screen.update(cx, |screen, cx| {
            screen.run(super::screen::Work::NewFingerprint, vec![id], window, cx);
        });
    });
    page.settle();
    // Nobody has seen the first one, so there was nothing to ask about.
    let (second, history) = seed(&mut page);
    assert_ne!(first, second);
    assert_eq!(history.len(), 1);
    page.ask(FingerprintRestore {
        profile_id: id,
        history_id: history[0].id,
    });
    assert_eq!(seed(&mut page).0, first);
}

/// The state of the only browser the profiles of these tests need.
fn browser(page: &mut Page) -> EngineState {
    page.ask(EngineList {})[0].state
}

#[gpui_kit::test]
fn a_new_profile_offers_to_download_its_browser(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.press("secondary-n");
    page.press("enter");
    page.click("browser-later");
    assert_eq!(browser(&mut page), EngineState::Available);

    page.press("secondary-n");
    page.press("enter");
    page.click("browser-yes");
    assert!(browser(&mut page).is_busy());
    assert!(!page.has_dialog());

    // It is on its way: there is nothing to ask about.
    page.press("secondary-n");
    page.press("enter");
    assert!(!page.has_dialog());
    let lists = page.lists();
    assert_eq!(lists.profiles.len(), 3);
    assert_eq!(lists.open_count(), 0, "nobody has pressed \"Open\"");
}

#[gpui_kit::test]
fn a_missing_browser_is_asked_about_once_and_waited_for(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 2);
    let states = |page: &mut Page| {
        let lists = page.lists();
        let ids = lists.profiles.iter().map(|card| card.id);
        ids.map(|id| lists.session(id).cloned()).collect::<Vec<_>>()
    };
    page.press("home");
    page.press("secondary-a");
    page.press("secondary-enter");
    page.click("browser-later");
    assert!(!page.has_dialog());
    assert_eq!(states(&mut page), [None, None]);
    assert_eq!(browser(&mut page), EngineState::Available);

    page.press("secondary-enter");
    page.click("browser-yes");
    // They have no proxy either, and that is the next question.
    page.click("gate-direct");
    assert!(!page.has_dialog());
    let waits = Some(SessionState::AwaitsBrowser);
    assert_eq!(states(&mut page), [waits.clone(), waits.clone()]);
    let card = page.lists().profiles[0].clone();
    page.window.update(|_, cx| {
        assert_eq!(
            opening::button(waits.as_ref(), false).press,
            opening::Press::Close
        );
        assert!(opening::waits_for(&card, waits.as_ref(), cx).is_some());
    });

    // The person has changed their mind about the download.
    page.ask(EngineCancel {
        engine: card.engine.clone(),
        version: card.engine_version.clone().unwrap(),
    });
    let missing = Some(SessionState::Failed(LaunchProblem::NotInstalled));
    assert_eq!(states(&mut page), [missing.clone(), missing.clone()]);
    page.window.update(|_, cx| {
        assert!(opening::trouble(missing.as_ref(), None, None, cx).is_some());
        let button = opening::button(missing.as_ref(), false);
        opening::press(button.press, vec![card.id], cx);
    });
    page.settle();
    page.click("browser-later");
}

#[gpui_kit::test]
fn profiles_of_an_older_browser_go_on_to_the_newest_one(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.put_browser("150.0");
    let old = page.create_on(Some("150.0"), "Old", 1).remove(0);
    let new = page.create("New", 1).remove(0);
    let update = |page: &mut Page, ids: &[ProfileId]| {
        page.window
            .update(|window, cx| engines::update(ids, window, cx));
        page.settle();
    };
    let version = |page: &mut Page| page.lists().profile(old.id).unwrap().engine_version.clone();
    // There is nothing newer for it.
    update(&mut page, &[new.id]);
    assert!(!page.has_dialog());

    // The newest one is not here yet.
    update(&mut page, &[old.id, new.id]);
    page.click("browser-later");
    assert_eq!(version(&mut page), old.engine_version);
    page.put_browser("159.0");
    update(&mut page, &[old.id, new.id]);
    page.click("confirm-yes");
    assert!(!page.has_dialog());
    assert_eq!(version(&mut page), new.engine_version);
}

#[gpui_kit::test]
fn a_browser_that_is_put_off_does_not_keep_the_others(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let chrome = page.create("Shop", 1).remove(0);
    let fox = page.ask(ProfileClone {
        profile_id: chrome.id,
        name: chrome.name.clone(),
        engine: Some(EngineId::CAMOUCAT),
        kind: None,
    });
    page.press("home");
    page.press("secondary-a");
    page.press("secondary-enter");
    page.click("browser-later");
    page.click("browser-yes");
    page.click("gate-direct");
    assert!(!page.has_dialog());
    let lists = page.lists();
    let states = [chrome.id, fox.id].map(|id| lists.session(id));
    assert_eq!(states, [Some(&SessionState::AwaitsBrowser), None]);
}

#[gpui_kit::test]
fn the_only_browser_that_is_here_is_suggested(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.window.update(|_, cx| {
        engines::pretend_state(&EngineId::CAMOUCAT, EngineState::Installed, cx);
    });
    page.press("secondary-n");
    page.press("enter");
    assert_eq!(page.lists().profiles[0].engine, EngineId::CAMOUCAT);
}

#[gpui_kit::test]
fn the_list_stands_in_the_wanted_order_and_shows_what_is_wanted(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("B", 1);
    page.create("A", 1);
    assert_eq!(page.shown(), ["A", "B"]);
    let list = |order, dense| ProfileListSettings {
        order,
        dense,
        ..ProfileListSettings::default()
    };
    let set = |page: &mut Page, wanted: ProfileListSettings| {
        page.window.update(|_, cx| {
            let settings = Ui::global(cx).settings.clone();
            settings.update(cx, |settings, cx| settings.set_profile_list(&wanted, cx));
        });
        page.settle();
    };
    set(&mut page, list(ListOrder::Created, true));
    assert_eq!(page.shown(), ["A", "B"]);
    page.create("0", 1);
    assert_eq!(page.shown(), ["0", "A", "B"]);
    page.create("Z", 1);
    assert_eq!(page.shown(), ["Z", "0", "A", "B"]);
    set(&mut page, list(ListOrder::Name, false));
    assert_eq!(page.shown(), ["0", "A", "B", "Z"]);

    let screen = page.screen();
    page.window.update(|window, cx| {
        screen.update(cx, |screen, cx| screen.search_for("name:=A", window, cx));
    });
    page.settle();
    assert_eq!(page.shown(), ["A"]);
}

#[gpui_kit::test]
fn a_check_of_the_fingerprint_that_cannot_run_tells_why(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    let id = page.lists().profiles[0].id;
    // High enough for the whole window of the profile.
    page.window.simulate_resize(size(px(1280.), px(1600.)));
    page.press("home");
    page.press("enter");
    page.click("profile-fingerprint");
    page.click("fingerprint-check");
    let shown = loop {
        page.settle();
        let shown = page.ask(FingerprintGet { profile_id: id });
        if shown.checking != Some(Checking::Running) {
            break shown;
        }
    };
    // Its browser has not been downloaded.
    let problem = LaunchProblem::NotInstalled;
    assert_eq!(shown.checking, Some(Checking::Failed { problem }));
    page.window.update(|_, cx| {
        let parts = super::fingerprint::checkup(id, &shown, cx);
        assert_eq!(parts.len(), 2, "the button and the reason");
    });
}

#[gpui_kit::test]
fn a_place_of_the_person_can_be_given_back(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    let id = page.lists().profiles[0].id;
    let edit = serde_json::json!({ "profile_id": id, "time_zone": "Asia/Tokyo" });
    let edit: FingerprintUpdate = serde_json::from_value(edit).unwrap();
    assert!(page.ask(edit).identity.has_own_place);
    page.press("home");
    page.press("enter");
    // Tall enough for the whole panel.
    page.window
        .simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(1600.)));
    page.settle();
    page.click("profile-fingerprint");
    page.click("fingerprint-follow");
    let shown = page.ask(FingerprintGet { profile_id: id });
    assert!(!shown.identity.has_own_place);
    // No site has seen the one in between.
    assert_eq!(shown.history.len(), 1);
}

#[gpui_kit::test]
fn a_new_profile_passes_for_the_device_that_was_pressed(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.window.simulate_resize(size(px(1280.), px(1200.)));
    page.press("secondary-n");
    page.click("new-device-4");
    page.click("create");
    assert_eq!(page.lists().profiles[0].device, DeviceKind::Android);

    // A whole phone from the list.
    let old = page.lists().profiles[0].id;
    page.press("escape");
    page.press("secondary-n");
    page.click("new-model");
    page.write("SM-S911B");
    page.press("down");
    page.press("enter");
    page.click("create");
    let made = page.lists().profiles.clone();
    let made = made.iter().find(|card| card.id != old).unwrap();
    let shown = page.ask(FingerprintGet {
        profile_id: made.id,
    });
    let device = shown.identity.device.unwrap();
    assert_eq!(device.model, "SM-S911B");

    // What was chosen before stays only where it fits.
    page.press("escape");
    page.press("secondary-n");
    page.click("new-engine-1");
    // Firefox has no phones.
    assert!(page.window.debug_bounds("new-device-4").is_none());
    page.click("create");
    let lists = page.lists();
    let fox = lists.profiles.iter();
    let mut fox = fox.filter(|card| card.engine == EngineId::CAMOUCAT);
    assert_eq!(fox.next().unwrap().device, DeviceKind::This);
}

fn gpu_of(page: &mut Page, id: ProfileId) -> String {
    let shown = page.ask(FingerprintGet { profile_id: id });
    shown.identity.device.unwrap().gpu.name().to_owned()
}

#[gpui_kit::test]
fn a_device_put_together_by_hand_becomes_a_profile_and_a_preset(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.window.simulate_resize(size(px(1280.), px(1400.)));
    page.press("secondary-n");
    page.click("new-device-1");
    page.click("new-model");
    page.click("choose-foot-0");
    page.click("fingerprint-gpu");
    page.write("1050 Ti");
    page.press("enter");
    page.click("build-preset");
    page.write("Old one");
    page.press("enter");
    assert!(!page.has_dialog());
    let presets = page.lists().presets;
    assert_eq!(presets[0].name.as_str(), "Old one");
    page.click("build-done");
    // The way back leads to the usual page with the device in it.
    assert!(page.window.debug_bounds("build-done").is_none());
    page.click("create");
    let first = page.lists().profiles[0].clone();
    assert_eq!(first.device, DeviceKind::Windows);
    let card = "NVIDIA GeForce GTX 1050 Ti";
    assert_eq!(gpu_of(&mut page, first.id), card);

    // The next one gets it from the list.
    page.press("escape");
    page.press("secondary-n");
    page.click("new-device-0");
    page.click("new-model");
    page.write("Old one");
    page.press("enter");
    page.click("create");
    let made = page.lists().profiles.clone();
    let second = made.iter().find(|made| made.id != first.id).unwrap();
    assert_eq!(gpu_of(&mut page, second.id), card);
}

#[gpui_kit::test]
fn a_device_that_is_being_put_together_is_not_lost(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.window.simulate_resize(size(px(1280.), px(1400.)));
    let is_there = |page: &mut Page, button| page.window.debug_bounds(button).is_some();
    page.press("secondary-n");
    page.click("new-device-1");
    page.click("new-model");
    page.click("choose-foot-0");
    page.click("fingerprint-gpu");
    page.write("1050 Ti");
    page.press("enter");
    // The way out leads back to the first page of the window, and only then out of it.
    page.press("escape");
    assert!(!is_there(&mut page, "build-done") && is_there(&mut page, "create"));
    page.press("escape");
    assert!(!is_there(&mut page, "create"));
    page.press("secondary-n");
    page.click("new-model");
    page.click("choose-foot-0");
    // The cross closes the window from everywhere, and the next one begins with its first page.
    page.click("card-close");
    page.press("secondary-n");
    assert!(is_there(&mut page, "create"));
    page.click("new-model");
    page.click("choose-foot-0");
    page.click("build-done");
    page.click("create");
    let made = page.lists().profiles[0].clone();
    assert_eq!(gpu_of(&mut page, made.id), "NVIDIA GeForce GTX 1050 Ti");
}

/// None of the ready devices fits it, and that is no reason to have none.
#[gpui_kit::test]
fn on_a_weak_computer_a_device_can_still_be_put_together(cx: &mut TestAppContext) {
    let weak = || Computer {
        cores: 1,
        memory_gb: Some(1),
        monitor: Some(Monitor {
            width: 800,
            height: 600,
            scale_percent: 100,
        }),
        ..hp_platform::os::computer()
    };
    let mut page = Page::on(weak, cx);
    page.press("secondary-n");
    page.click("new-device-1");
    page.click("new-model");
    assert!(page.window.debug_bounds("choose-foot-1").is_none());
    page.click("choose-foot-0");
    page.click("build-done");
    page.click("create");
    assert_eq!(page.lists().profiles[0].device, DeviceKind::Windows);
}

#[gpui_kit::test]
fn a_preset_is_given_renamed_and_deleted(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let source = page.create("Source", 1).remove(0);
    let others = page.create("Shop", 2);
    page.window.simulate_resize(size(px(1280.), px(1800.)));
    let screen = page.screen();
    let run = |page: &mut Page, work, ids| {
        page.window.update(|window, cx| {
            screen.update(cx, |screen, cx| screen.run(work, ids, window, cx));
        });
        page.settle();
    };
    run(&mut page, Work::Fingerprint, vec![source.id]);
    page.click("fingerprint-device-4");
    page.choose("fingerprint-more", "menu-2");
    page.write("Phone");
    page.press("enter");
    let preset = page.lists().presets[0].clone();
    assert_eq!(preset.parts.device, Some(DeviceKind::Android));
    page.press("escape");

    let ids: Vec<ProfileId> = others.iter().map(|card| card.id).collect();
    run(&mut page, Work::Preset, ids.clone());
    page.press("enter");
    let gpu = preset.parts.gpu.unwrap();
    for id in ids {
        assert_eq!(gpu_of(&mut page, id), gpu.name());
    }

    page.window.update(presets::edit);
    page.settle();
    page.click(format!("rename-{}", preset.id).leak());
    page.write("Old phone");
    page.press("enter");
    assert_eq!(page.lists().presets[0].name.as_str(), "Old phone");
    page.click(format!("delete-{}", preset.id).leak());
    page.click("confirm-yes");
    assert!(page.lists().presets.is_empty());
}

#[gpui_kit::test]
fn the_page_of_the_fingerprint_changes_the_device_and_the_habit(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    let id = page.lists().profiles[0].id;
    page.window.simulate_resize(size(px(1280.), px(1800.)));
    page.press("home");
    page.press("enter");
    page.click("profile-fingerprint");
    page.click("fingerprint-device-2");
    let card = |page: &mut Page| page.lists().profiles[0].clone();
    assert_eq!(card(&mut page).device, DeviceKind::Mac);
    let shown = page.ask(FingerprintGet { profile_id: id });
    assert!(shown.user_agent.contains("Macintosh"));
    assert_eq!(shown.history.len(), 1);

    page.click("fingerprint-fresh");
    assert!(card(&mut page).launch.new_fingerprint);
    // Its values will not live to the next start, so there is nothing to change them with.
    assert!(page.window.debug_bounds("fingerprint-battery").is_none());
    page.click("fingerprint-fresh");
    assert!(!card(&mut page).launch.new_fingerprint);
    assert!(page.window.debug_bounds("fingerprint-battery").is_some());

    page.click("fingerprint-return");
    assert!(page.window.debug_bounds("profile-press").is_some());
}

/// The fonts of Windows 11 are not on a computer with Windows 10.
#[gpui_kit::test]
fn a_value_that_is_not_offered_any_more_can_be_left(cx: &mut TestAppContext) {
    static VERSION: Mutex<&str> = Mutex::new("11");
    let computer = || Computer {
        os: Os {
            family: OsFamily::Windows,
            version: (*VERSION.lock().unwrap()).to_owned(),
        },
        cores: 8,
        memory_gb: Some(16),
        monitor: None,
        ..hp_platform::os::computer()
    };
    let mut page = Page::on(computer, cx);
    page.create("Shop", 1);
    let id = page.lists().profiles[0].id;
    let parts = DeviceParts {
        device: Some(DeviceKind::Windows),
        model: Some("optiplex-7060".to_owned()),
        system: Some("11".to_owned()),
        ..DeviceParts::default()
    };
    page.ask(FingerprintUpdate {
        profile_id: id,
        edit: parts.into(),
    });
    *VERSION.lock().unwrap() = "10";
    page.window.simulate_resize(size(px(1280.), px(1800.)));
    page.press("home");
    page.press("enter");
    page.click("profile-fingerprint");
    page.choose("fingerprint-system", "menu-0");
    let shown = page.ask(FingerprintGet { profile_id: id });
    assert_eq!(shown.identity.os.version, "10");
    // Now there is nothing to choose from.
    assert!(page.window.debug_bounds("fingerprint-system").is_none());
}

#[gpui_kit::test]
fn a_pasted_user_agent_becomes_the_device(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    page.window.simulate_resize(size(px(1280.), px(1800.)));
    page.press("home");
    page.press("enter");
    page.click("profile-fingerprint");
    page.choose("fingerprint-more", "menu-1");
    page.write("Mozilla/5.0 (Linux; Android 10; K) Chrome/150.0.0.0 Mobile Safari/537.36");
    page.settle();
    page.click("typed-save");
    assert!(!page.has_dialog());
    assert_eq!(page.lists().profiles[0].device, DeviceKind::Android);

    // Nothing is understood, so nothing can be applied.
    page.choose("fingerprint-more", "menu-1");
    page.write("hello");
    page.settle();
    page.click("typed-save");
    assert!(page.has_dialog());
}

/// The proxy is changed where it is seen.
#[gpui_kit::test]
fn a_press_on_the_proxy_of_a_row_changes_it(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    let button = format!("proxy-{}", page.lists().profiles[0].id);
    page.click(button.leak());
    assert!(page.has_dialog(), "a press opens the list of proxies");
    page.write("socks5://198.51.100.1:1080");
    page.press("enter");
    assert!(
        !page.has_dialog(),
        "a closed profile has nothing to ask about"
    );
    assert_ne!(page.lists().profiles[0].route_id, RouteId::DIRECT);
}

/// It was opened without a proxy, and the one it has got since is for its next start.
#[gpui_kit::test]
fn an_open_profile_goes_the_way_it_was_opened_with(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let id = page.create("Shop", 1)[0].id;
    let give = move |routes, window: &mut Window, cx: &mut App| {
        gate::give(vec![id], |_, _| {})(routes, window, cx);
    };
    page.window
        .update(move |window, cx| pick::open(None, give, window, cx));
    page.settle();
    page.write("socks5://198.51.100.1:1080");
    page.press("enter");
    let own = page.lists().profiles[0].route_id;
    page.hear(vec![Session {
        route_id: Some(RouteId::DIRECT),
        ..session(id, SessionState::Running { since: 0 })
    }]);
    assert_eq!(page.lists().way_of(id), Some(RouteId::DIRECT));
    page.window
        .update(move |window, cx| give(vec![own], window, cx));
    page.settle();
    assert!(page.has_dialog(), "it does not go through its proxy yet");
}

/// Whoever works in a browser does not look at the list.
#[gpui_kit::test]
fn a_broken_proxy_tells_of_itself_in_a_window_of_its_own(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 3);
    let ids = page.lists().profiles.iter().map(|card| card.id).collect();
    page.window
        .update(move |window, cx| pick::open(None, gate::give(ids, |_, _| {}), window, cx));
    page.settle();
    page.write("socks5://198.51.100.1:1080");
    page.press("enter");
    let breaks = |page: &mut Page| {
        page.window.update(|_, cx| {
            let profiles = Ui::global(cx).profiles.clone();
            profiles.update(cx, ProfilesStore::pretend_broken).unwrap();
        });
        page.settle();
    };
    breaks(&mut page);
    let windows = page.window.windows();
    assert_eq!(windows.len(), 2);
    let mut small = VisualTestContext::from_window(windows[1], &page.window);
    for button in [
        "broken-wait",
        "broken-replace",
        "broken-stop",
        "broken-anyway",
    ] {
        assert!(small.debug_bounds(button).is_some(), "{button}");
    }
    let button = |page: &mut Page| {
        let lists = page.lists();
        let id = *lists.cuts.keys().next().unwrap();
        opening::button(lists.session(id), true).press
    };
    assert_eq!(button(&mut page), opening::Press::GoOn);

    // The list for another one has no way without a proxy: `Enter` must not lead there.
    let picked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let heard = std::rc::Rc::clone(&picked);
    let broken = page.lists().cuts.values().next().unwrap().route_id;
    page.window.update(move |window, cx| {
        let take = move |ids: Vec<RouteId>, _: &mut _, _: &mut _| *heard.borrow_mut() = ids;
        pick::open_instead_of(broken, take, window, cx);
    });
    page.settle();
    page.press("enter");
    assert_eq!(*picked.borrow(), []);
    page.press("escape");

    // Put off, it does not come again by itself, but the row brings it back.
    let wait = small.debug_bounds("broken-wait").unwrap().center();
    small.simulate_click(wait, Modifiers::default());
    page.settle();
    assert_eq!(page.window.windows().len(), 1);
    breaks(&mut page);
    assert_eq!(page.window.windows().len(), 1);
    page.window
        .update(|_, cx| opening::press(opening::Press::GoOn, Vec::new(), cx));
    page.settle();
    assert_eq!(page.window.windows().len(), 2);

    // The proxy is back: nothing is left to say.
    page.window.update(|_, cx| {
        let profiles = Ui::global(cx).profiles.clone();
        profiles.update(cx, ProfilesStore::refresh);
    });
    page.settle();
    assert_eq!(page.window.windows().len(), 1);
}
