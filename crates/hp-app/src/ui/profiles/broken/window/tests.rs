#![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

use std::sync::{Arc, Mutex};

use gpui_kit::component::{Root, WindowExt};
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext};
use hp_core::ShutdownSignal;
use hp_domain::command::routes::RouteCreate;
use hp_domain::command::{BusFuture, Command, CommandBus, Envelope, OperationOutcome, Reply};
use hp_domain::error::ErrorCode;
use hp_domain::event::CoreEvent;
use hp_domain::id::OperationId;
use hp_domain::route::NetProblem;
use hp_domain::session::{Address, Cut, CutReason, NewAddress, Session, SessionState};
use serde_json::json;
use tokio::runtime::Handle;
use tokio::sync::broadcast;

use super::*;
use crate::ui::profiles::broken::{Alarm, restart_alert, restart_line, show};
use crate::ui::testing::Page;

/// Longer than anything but the pause after an answer.
const SOON: Duration = Duration::from_secs(10);
const AFTER_THE_PAUSE: Duration = Duration::from_secs(301);

type Small = (VisualTestContext, Entity<Broken>);

impl Page {
    /// These profiles are open, and the proxies of theirs have broken off at these moments.
    fn break_off(&mut self, cuts: &[(ProfileId, RouteId, i64)]) {
        self.take(cuts.iter().map(broken_off).collect());
    }

    fn take(&mut self, sessions: Vec<Session>) {
        self.window.update(|_, cx| {
            let profiles = Ui::global(cx).profiles.clone();
            profiles.update(cx, |profiles, cx| profiles.take_sessions(sessions, cx));
        });
        self.settle();
    }

    fn small(&mut self) -> Option<Small> {
        let window = *self.window.windows().get(1)?;
        let mut small = VisualTestContext::from_window(window, &self.window);
        let broken = small.update(|window, cx| {
            let view = Root::read(window, cx).view().clone();
            view.downcast::<Broken>().unwrap()
        });
        Some((small, broken))
    }

    fn pass(&mut self, time: Duration) {
        self.window.executor().advance_clock(time);
        self.settle();
    }

    /// The window about these, which comes a little later.
    fn told_of(&mut self, sessions: Vec<Session>) -> Small {
        self.take(sessions);
        self.pass(SOON);
        self.small().unwrap()
    }

    fn profiles(&mut self, count: u32) -> Vec<ProfileId> {
        let mut cards = self.create("Shop", count);
        cards.sort_by_key(|card| card.name.to_string());
        cards.iter().map(|card| card.id).collect()
    }

    fn proxy(&mut self, port: u16) -> RouteId {
        let way =
            json!({ "kind": "proxy", "protocol": "socks5", "host": "198.51.100.1", "port": port });
        let request = serde_json::from_value::<RouteCreate>(way).unwrap();
        self.ask(request).id
    }

    fn answer(&mut self, answer: Answer) {
        let (mut small, broken) = self.small().unwrap();
        small.update(|_, cx| broken.update(cx, |broken, cx| broken.answer(answer, cx)));
        self.settle();
    }
}

fn running(profile_id: ProfileId) -> Session {
    Session {
        profile_id,
        state: SessionState::Running { since: 0 },
        network: None,
        cut: None,
        new_address: None,
        route_id: None,
        hold: None,
    }
}

fn broken_off(&(id, route_id, since): &(ProfileId, RouteId, i64)) -> Session {
    let why = CutReason::Proxy {
        hop: 0,
        problem: NetProblem::ServerSilent,
    };
    Session {
        cut: Some(Cut {
            since,
            route_id,
            why,
        }),
        ..running(id)
    }
}

/// The proxy of an open profile shows the address that ends so.
fn moved(id: ProfileId, route_id: RouteId, last: u8, fits: bool) -> Session {
    let address = |last| Address {
        ip: [198, 51, 100, last].into(),
        place: None,
    };
    let new = NewAddress {
        since: last.into(),
        route_id,
        was: address(1),
        now: address(last),
        fits,
    };
    Session {
        new_address: Some(new),
        route_id: Some(route_id),
        ..running(id)
    }
}

/// The same way after its browser has begun to close.
fn closing(session: &Session) -> Session {
    Session {
        state: SessionState::Closing { stuck: false },
        ..session.clone()
    }
}

fn ways(broken: &Entity<Broken>, small: &mut VisualTestContext) -> (bool, Vec<RouteId>) {
    small.update(|_, cx| {
        let broken = broken.read(cx);
        let is_stopped = matches!(broken.topic, Topic::Stopped(_));
        (is_stopped, broken.says(cx).route_ids)
    })
}

/// What the window says, and the profiles its buttons are for.
fn told((small, broken): &mut Small) -> (String, Vec<ProfileId>) {
    small.update(|_, cx| {
        let broken = broken.read(cx);
        let Says { main, rest, .. } = broken.says(cx);
        let texts: Vec<_> = [main, rest].into_iter().flatten().collect();
        (texts.join("\n"), broken.ids(cx))
    })
}

fn tick((small, broken): &mut Small, scope: Scope) {
    small.update(|_, cx| {
        broken.update(cx, |broken, cx| {
            broken.tick(true, cx);
            broken.ignore_for(scope, cx);
        });
    });
}

fn step_is((small, broken): &mut Small, step: &Step) -> bool {
    small.update(|_, cx| broken.read(cx).step == *step)
}

const ASKS: Step = Step::Asks { problem: None };

#[gpui_kit::test]
fn closed_by_the_system_it_comes_again_for_the_next_one(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let (id, route) = (page.profiles(1)[0], RouteId::new());
    page.break_off(&[(id, route, 1)]);
    let (mut small, _) = page.small().unwrap();
    assert!(!small.simulate_close(), "it goes by itself");
    page.settle();
    assert!(page.small().is_none());
    page.break_off(&[(id, route, 1)]);
    assert!(page.small().is_none(), "this one was put off");
    page.break_off(&[]);
    page.break_off(&[(id, route, 2)]);
    // With the list of proxies in it, and the proxy back meanwhile.
    let (mut small, broken) = page.small().unwrap();
    small.update(|window, cx| broken.update(cx, |broken, cx| broken.pick(window, cx)));
    page.settle();
    page.break_off(&[]);
    assert!(page.small().is_some(), "the person is choosing");
    small.simulate_close();
    page.settle();
    assert!(page.small().is_none());
}

#[gpui_kit::test]
fn told_to_be_quiet_it_waits_until_the_profile_closes(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let ids = page.profiles(2);
    let (route, other) = (RouteId::new(), RouteId::new());
    page.break_off(&[(ids[0], route, 1)]);
    let leave = |page: &mut Page, is_quiet: bool| {
        let (mut small, broken) = page.small().unwrap();
        small.update(|_, cx| broken.update(cx, |broken, cx| broken.tick(is_quiet, cx)));
        page.answer(Answer::Leave);
    };
    leave(&mut page, true);
    page.break_off(&[(ids[0], route, 2)]);
    assert!(page.small().is_none(), "it breaks off again and again");
    // The others are not meant.
    page.break_off(&[(ids[0], route, 2), (ids[1], other, 3)]);
    let (mut small, broken) = page.small().unwrap();
    assert_eq!(ways(&broken, &mut small), (true, vec![other]));
    leave(&mut page, false);

    // The person asks for it themselves, and changes their mind.
    page.window.update(|_, cx| show(cx));
    page.settle();
    let (mut small, broken) = page.small().unwrap();
    assert_eq!(ways(&broken, &mut small), (true, vec![route]));
    small.update(|_, cx| assert!(broken.read(cx).says(cx).is_ticked));
    leave(&mut page, true);
    // A browser that opens again with its pages has not closed for the person.
    let restarts = [
        SessionState::Closing { stuck: false },
        SessionState::Starting,
    ];
    for state in restarts {
        let session = Session {
            state,
            ..running(ids[0])
        };
        page.take(vec![session]);
    }
    page.break_off(&[(ids[0], route, 4)]);
    assert!(page.small().is_none());
    page.take(Vec::new());
    page.break_off(&[(ids[0], route, 5)]);
    assert!(page.small().is_some(), "it was closed since");
}

impl Broken {
    /// Without the core, which has no such profiles open.
    fn pretend_work(&mut self, answer: Answer, cx: &App) {
        let ids = self.ids(cx);
        self.step = Step::Works { answer, ids };
    }
}

#[gpui_kit::test]
fn a_pressed_button_shows_its_work_until_the_browser_begins_to_close(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let (id, route) = (page.profiles(1)[0], RouteId::new());
    page.break_off(&[(id, route, 1)]);
    let (mut small, broken) = page.small().unwrap();
    small.update(|_, cx| broken.update(cx, |it, cx| it.pretend_work(Answer::Stop, cx)));
    page.break_off(&[(id, route, 1)]);
    small.update(|_, cx| assert_eq!(broken.read(cx).work(), Some(Answer::Stop)));
    page.take(vec![closing(&broken_off(&(id, route, 1)))]);
    assert!(page.small().is_none());
}

#[gpui_kit::test]
fn a_profile_that_is_cut_later_is_asked_about(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let ids = page.profiles(2);
    let (route, other) = (RouteId::new(), RouteId::new());
    page.break_off(&[(ids[0], route, 1)]);
    let mut shown = page.small().unwrap();
    let answer = Answer::Through(other);
    let (small, broken) = &mut shown;
    small.update(|_, cx| broken.update(cx, |it, cx| it.pretend_work(answer, cx)));
    page.break_off(&[(ids[0], route, 1), (ids[1], route, 2)]);
    small.update(|_, cx| assert_eq!(broken.read(cx).work(), Some(answer)));
    // The first one opens again through the other proxy.
    page.break_off(&[(ids[1], route, 2)]);
    assert!(step_is(&mut shown, &ASKS));
}

#[gpui_kit::test]
fn a_pasted_proxy_is_tried_with_the_main_window_closed(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let (id, route) = (page.profiles(1)[0], RouteId::new());
    page.break_off(&[(id, route, 1)]);
    let (mut small, broken) = page.small().unwrap();
    page.window.update(|window, _| window.remove_window());
    small.update(|window, cx| broken.update(cx, |broken, cx| broken.pick(window, cx)));
    page.settle();
    small.simulate_input("socks5://alice:s3cret@198.51.100.4:1080");
    page.settle();
    small.simulate_keystrokes("enter");
    page.settle();
    small.update(|_, cx| {
        let has_answered = match &broken.read(cx).step {
            Step::Works { .. } => true,
            Step::Asks { problem } => problem.is_some(),
            Step::Picks => false,
        };
        assert!(has_answered, "the profile was to go on through it");
    });
}

/// Whatever it tells of, the last thing in it is its tick, and below that there is room as on
/// every other side.
#[gpui_kit::test]
fn everything_it_says_fits_into_it(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let name = "Shop ".repeat(18);
    let ids: Vec<_> = page.create(&name, 3).iter().map(|card| card.id).collect();
    let route = RouteId::new();
    let cuts = ids.iter().map(|id| broken_off(&(*id, route, 1))).collect();
    let unfit = ids.iter().map(|id| moved(*id, route, 2, false)).collect();
    for sessions in [cuts, unfit] {
        page.take(Vec::new());
        let (mut small, broken) = page.told_of(sessions);
        for problem in [None, Some("Этот прокси не работает. ".repeat(4))] {
            small.update(|_, cx| {
                broken.update(cx, |broken, cx| {
                    let problem = problem.map(Into::into);
                    broken.step = Step::Asks { problem };
                    cx.notify();
                });
            });
            small.run_until_parked();
            let height = small.update(|window, _| window.bounds().size.height);
            let last = small.debug_bounds("broken-tick").unwrap();
            let below = height - last.bottom();
            assert!((below - metrics::WINDOW_SPACE).abs() < px(1.), "{below:?}");
        }
    }
}

#[gpui_kit::test]
fn what_is_chosen_for_one_proxy_never_goes_to_the_profiles_of_another(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let ids = page.profiles(2);
    let (one, other) = (RouteId::new(), RouteId::new());
    page.break_off(&[(ids[0], one, 1), (ids[1], other, 2)]);
    let (mut small, broken) = page.small().unwrap();
    assert_eq!(ways(&broken, &mut small).1, [one]);
    small.update(|window, cx| broken.update(cx, |broken, cx| broken.pick(window, cx)));
    page.settle();
    // The first one is back while the person is choosing.
    page.break_off(&[(ids[1], other, 2)]);
    assert_eq!(ways(&broken, &mut small).1, [one]);
    small.update(|window, cx| {
        broken.update(cx, |broken, cx| broken.answer(Answer::Bare, cx));
        assert!(
            broken.read(cx).step == Step::Picks,
            "there is nobody to try it for"
        );
        window.close_dialog(cx);
    });
    page.settle();
    assert_eq!(ways(&broken, &mut small).1, [other]);
}

#[gpui_kit::test]
fn new_addresses_are_told_together_and_later_ones_wait(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let ids = page.profiles(3);
    let (one, other, late) = (RouteId::new(), RouteId::new(), RouteId::new());
    page.take(vec![moved(ids[0], one, 2, true)]);
    assert!(page.small().is_none(), "there may be more");
    let mut sessions = vec![moved(ids[0], one, 2, true), moved(ids[1], other, 3, true)];
    let mut shown = page.told_of(sessions.clone());
    let (text, named) = told(&mut shown);
    assert_eq!(named, ids[..2]);
    assert_eq!(
        text, "Трафик идёт: Shop 1, Shop 2.",
        "each has an address of its own"
    );
    let title = shown.1.clone();
    let title = shown.0.update(|_, cx| title.read(cx).says(cx).title);
    assert_eq!(title, "Прокси сменили IP-адреса");

    // A third proxy does not come into a window that is being read.
    sessions.push(moved(ids[2], late, 4, true));
    page.take(sessions.clone());
    assert_eq!(told(&mut shown).1, ids[..2]);
    page.answer(Answer::Leave);
    page.pass(SOON);
    assert!(page.small().is_none(), "the person has just answered");
    page.pass(AFTER_THE_PAUSE);
    let mut shown = page.small().unwrap();
    assert_eq!(told(&mut shown).1, ids[2..]);
    // Nobody has answered to this one: whoever closes the last profile has seen enough.
    page.take(sessions[..2].to_vec());
    assert!(page.small().is_none());
}

#[gpui_kit::test]
fn the_window_follows_the_address_and_keeps_the_tick(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let (ids, route) = (page.profiles(2), RouteId::new());
    let mut shown = page.told_of(vec![moved(ids[0], route, 2, true), running(ids[1])]);
    tick(&mut shown, Scope::Proxies);
    let (small, broken) = &mut shown;
    let offers = |small: &mut VisualTestContext, broken: &Entity<Broken>| {
        small.update(|_, cx| {
            let Says { offers, .. } = broken.read(cx).says(cx);
            offers.iter().flatten().map(|it| it.id).collect::<Vec<_>>()
        })
    };
    let three = ["broken-go-on", "broken-replace", "broken-stop"];
    assert_eq!(offers(small, broken), three);
    page.take(vec![
        moved(ids[0], route, 3, true),
        moved(ids[1], route, 4, false),
    ]);
    let four = [
        "broken-go-on",
        "broken-restart",
        "broken-replace",
        "broken-stop",
    ];
    assert_eq!(offers(small, broken), four);
    let is_ticked = small.update(|_, cx| broken.read(cx).says(cx).is_ticked);
    assert!(is_ticked);
    // Only whoever has to do something is named, and only they are touched.
    let (text, named) = told(&mut shown);
    assert_eq!(named, ids[1..]);
    assert!(
        text.starts_with("Новый IP: 198.51.100.4. Отпечаток больше не"),
        "{text}"
    );
    assert!(text.ends_with("Трафик идёт: Shop 2."), "{text}");
    assert_eq!(page.window.windows().len(), 2);
    // Back at the first address: nothing was answered and nothing is saved.
    page.take(vec![running(ids[0]), running(ids[1])]);
    assert!(page.small().is_none());
    page.window.update(|_, cx| {
        let alarm = cx.global::<Alarm>();
        assert!(alarm.ignored.is_empty());
        assert!(
            alarm
                .heard
                .is_new(&(ids[0], moved(ids[0], route, 3, true).new_address.unwrap()))
        );
    });
}

/// Nothing is asked twice, and nothing is lost: its row still tells of a browser that has to open
/// again.
#[gpui_kit::test]
fn whoever_goes_on_has_heard_all_these_proxies_had_to_say(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let (ids, route) = (page.profiles(2), RouteId::new());
    let sessions = vec![
        moved(ids[0], route, 2, true),
        moved(ids[1], route, 3, false),
    ];
    let mut shown = page.told_of(sessions.clone());
    assert_eq!(told(&mut shown).1, ids[1..], "the first one is not named");
    page.answer(Answer::Leave);
    assert!(page.small().is_none());
    page.pass(AFTER_THE_PAUSE);
    page.take(sessions);
    page.pass(SOON);
    assert!(page.small().is_none());
    let line = |page: &mut Page, id| page.window.update(|_, cx| restart_line(id, cx));
    assert_eq!(line(&mut page, ids[0]), None);
    assert_eq!(line(&mut page, ids[1]).unwrap(), "Нужен перезапуск");
}

#[gpui_kit::test]
fn stopped_traffic_goes_first_and_the_change_is_told_afterwards(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let (ids, route, cut) = (page.profiles(2), RouteId::new(), RouteId::new());
    let new = moved(ids[0], route, 2, true);
    let (mut small, broken) = page.told_of(vec![new.clone()]);
    assert_eq!(ways(&broken, &mut small), (false, vec![route]));

    // While the person chooses or an answer is carried out, it waits.
    small.update(|window, cx| broken.update(cx, |broken, cx| broken.pick(window, cx)));
    page.settle();
    let both = vec![new.clone(), broken_off(&(ids[1], cut, 1))];
    page.take(both.clone());
    assert_eq!(ways(&broken, &mut small), (false, vec![route]));
    small.update(WindowExt::close_dialog);
    page.settle();
    assert_eq!(ways(&broken, &mut small), (true, vec![cut]));
    assert_eq!(page.window.windows().len(), 2, "one window for both");

    page.answer(Answer::Leave);
    let (mut small, broken) = page.small().unwrap();
    assert_eq!(ways(&broken, &mut small), (false, vec![route]));
    // The button in the row of the stopped profile brings its question back.
    page.window.update(|_, cx| show(cx));
    page.settle();
    assert_eq!(ways(&broken, &mut small), (true, vec![cut]));

    // Of a profile whose traffic is stopped nothing else is told.
    let mut stopped = broken_off(&(ids[0], route, 5));
    stopped.new_address = new.new_address;
    page.take(vec![stopped]);
    page.answer(Answer::Leave);
    page.pass(SOON);
    assert!(page.small().is_none());
}

#[gpui_kit::test]
fn a_press_meant_for_something_else_answers_nothing(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let (id, route) = (page.profiles(1)[0], RouteId::new());
    let (mut small, broken) = page.told_of(vec![moved(id, route, 2, true)]);
    let click = |small: &mut VisualTestContext, button| {
        small.update(|window, _| window.refresh());
        small.run_until_parked();
        let place = small.debug_bounds(button).unwrap().center();
        small.simulate_click(place, Modifiers::default());
        small.run_until_parked();
    };
    let appears = |small: &mut VisualTestContext| {
        small.update(|_, cx| {
            broken.update(cx, |it, cx| {
                it.face_since = Some(cx.background_executor().now());
            });
        });
    };
    // The buttons are others than a moment ago.
    page.window.update(|_, cx| {
        let profiles = Ui::global(cx).profiles.clone();
        let sessions = vec![moved(id, route, 3, false)];
        profiles.update(cx, |profiles, cx| profiles.take_sessions(sessions, cx));
    });
    page.window.run_until_parked();
    for button in [
        "broken-go-on",
        "broken-restart",
        "broken-stop",
        "broken-close",
    ] {
        appears(&mut small);
        click(&mut small, button);
        small.update(|_, cx| assert!(broken.read(cx).step == ASKS, "{button}"));
    }
    assert!(page.small().is_some());
    page.pass(DEAF_FOR);
    click(&mut small, "broken-close");
    page.settle();
    assert!(page.small().is_none());
}

#[gpui_kit::test]
fn this_session_lasts_until_the_profile_closes_and_through_a_restart(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let (id, route) = (page.profiles(1)[0], RouteId::new());
    let mut shown = page.told_of(vec![moved(id, route, 2, false)]);
    let (small, broken) = &mut shown;
    small.update(|_, cx| {
        broken.update(cx, |broken, cx| {
            broken.tick(true, cx);
            broken.ignore_for(Scope::Proxies, cx);
            // Set anew, it begins with the smallest promise.
            broken.tick(false, cx);
            broken.tick(true, cx);
        });
        let Topic::Changed(changed) = &broken.read(cx).topic else {
            return;
        };
        assert_eq!(changed.ignored_for, Some(Scope::Session));
    });
    // The cross and the system mean the same as the button.
    assert!(!small.simulate_close());
    page.settle();
    assert!(page.small().is_none());
    let line = |page: &mut Page| page.window.update(|_, cx| restart_line(id, cx));
    assert_eq!(line(&mut page), None);
    let alert = page.window.update(|_, cx| restart_alert(id, cx));
    assert!(alert.is_some(), "the window of the profile tells what is");

    let later = moved(id, route, 4, false);
    page.take(vec![closing(&later)]);
    page.take(vec![later.clone()]);
    page.pass(AFTER_THE_PAUSE);
    assert!(page.small().is_none() && line(&mut page).is_none());
    page.take(Vec::new());
    page.take(vec![later]);
    page.pass(AFTER_THE_PAUSE);
    assert!(page.small().is_some() && line(&mut page).is_some());
}

#[gpui_kit::test]
fn what_is_ignored_for_good_is_saved_with_any_answer(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let (ids, route) = (page.profiles(2), page.proxy(1080));
    let sessions = vec![
        moved(ids[0], route, 2, false),
        moved(ids[1], route, 2, true),
    ];
    let mut shown = page.told_of(sessions.clone());
    // A tick alone promises nothing.
    tick(&mut shown, Scope::Profiles);
    page.settle();
    let ignored = |page: &mut Page| {
        let lists = page.lists();
        let ignores = |id: &ProfileId| lists.profile(*id).unwrap().ignores_new_address;
        ids.iter().map(ignores).collect::<Vec<_>>()
    };
    assert_eq!(ignored(&mut page), [false, false]);
    page.answer(Answer::Leave);
    assert!(page.small().is_none());
    assert_eq!(ignored(&mut page), [true, false], "only whom it has named");

    // From there it applies to whatever comes, until the person takes it back.
    let later = moved(ids[0], route, 5, false);
    page.take(vec![later.clone()]);
    page.pass(AFTER_THE_PAUSE);
    assert!(page.small().is_none());
    let patch = json!({ "profile_id": ids[0], "patch": { "ignores_new_address": false } });
    let patch: hp_domain::command::profiles::ProfileUpdate = serde_json::from_value(patch).unwrap();
    page.ask(patch);
    let mut shown = page.told_of(vec![later.clone()]);
    tick(&mut shown, Scope::Proxies);
    page.answer(Answer::Stop);
    let ignores = |page: &mut Page| {
        let proxies = page.window.update(|_, cx| Ui::global(cx).proxies.clone());
        let card = page
            .window
            .update(|_, cx| proxies.read(cx).card(route).cloned());
        card.unwrap().ignores_new_address
    };
    assert!(ignores(&mut page));
    page.take(vec![moved(ids[1], route, 6, false)]);
    page.pass(AFTER_THE_PAUSE);
    assert!(page.small().is_none(), "for all of its profiles");
}

#[gpui_kit::test]
fn what_cannot_be_saved_is_told_and_the_answer_waits(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let (id, route) = (page.profiles(1)[0], RouteId::new());
    let mut shown = page.told_of(vec![moved(id, route, 2, false)]);
    // Nobody knows such a proxy.
    tick(&mut shown, Scope::Proxies);
    let is_told = |page: &mut Page| {
        let (mut small, broken) = page.small().unwrap();
        small.update(|_, cx| {
            let broken = broken.read(cx);
            let is_told = matches!(&broken.step, Step::Asks { problem: Some(_) });
            is_told && broken.says(cx).is_ticked && broken.ids(cx) == [id]
        })
    };
    page.answer(Answer::Leave);
    assert!(is_told(&mut page));
    // The person has closed the window meanwhile, and it comes back.
    let (small, broken) = &mut shown;
    small.update(|_, cx| {
        broken.update(cx, |broken, cx| {
            broken.answer(Answer::Restart, cx);
            broken.leave(cx);
        });
    });
    small.run_until_parked();
    assert_eq!(page.window.windows().len(), 1);
    page.settle();
    assert!(is_told(&mut page));

    // Neither is the session silent for a person who has thought better of it.
    tick(&mut page.small().unwrap(), Scope::Session);
    page.answer(Answer::Restart);
    assert!(is_told(&mut page));
    let (mut small, broken) = page.small().unwrap();
    small.update(|_, cx| broken.update(cx, |broken, cx| broken.tick(false, cx)));
    page.answer(Answer::Leave);
    assert!(page.small().is_none());
    let line = page.window.update(|_, cx| restart_line(id, cx));
    assert!(line.is_some());
}

/// Says yes to everything but what is about one proxy, and writes down what it was asked.
struct Core {
    refuses: RouteId,
    asked: Mutex<Asked>,
}

type Asked = (Vec<ProfileReroute>, Vec<ProfileStop>);

impl CommandBus for Core {
    fn dispatch(&self, envelope: Envelope) -> BusFuture<'_, Reply> {
        let mut is_refused = false;
        let mut asked = self.asked.lock().unwrap();
        match envelope.command {
            Command::ProfileReroute(request) => {
                is_refused = request.route_id == self.refuses;
                asked.0.push(request);
            }
            Command::ProfileStop(request) => asked.1.push(request),
            _ => {}
        }
        Box::pin(async move {
            if is_refused {
                return Err(CommandError::new(ErrorCode::Internal, []));
            }
            Ok(Reply::Done(json!({})))
        })
    }

    fn wait(&self, _: OperationId, _: Duration) -> BusFuture<'_, OperationOutcome> {
        Box::pin(std::future::pending())
    }

    fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
        broadcast::channel(1).1
    }
}

#[tokio::test]
async fn an_answer_goes_to_the_named_profiles_and_by_one_request_for_each_proxy() {
    let (one, other, new) = (RouteId::new(), RouteId::new(), RouteId::new());
    let ids: Vec<_> = (0..3).map(|_| ProfileId::new()).collect();
    let by_way = vec![(one, ids[..2].to_vec()), (other, ids[2..].to_vec())];
    let ask = async |answer| {
        let core = Arc::new(Core {
            refuses: one,
            asked: Mutex::default(),
        });
        let bus = Arc::clone(&core) as Arc<dyn CommandBus>;
        let link = CoreLink::new(Handle::current(), bus, ShutdownSignal::default());
        let done = carry_out(answer, by_way.clone(), &link).await;
        (
            done.is_ok(),
            std::mem::take(&mut *core.asked.lock().unwrap()),
        )
    };
    let reroute = |ids: &[ProfileId], route_id, only_now| ProfileReroute {
        profile_ids: ids.to_vec(),
        route_id,
        only_now,
    };
    assert_eq!(ask(Answer::Leave).await, (true, Asked::default()));
    // The proxy that is refused does not keep the other one from it.
    let (is_done, (asked, _)) = ask(Answer::Restart).await;
    assert!(!is_done && asked.len() == 2);
    assert!(asked.contains(&reroute(&ids[..2], one, true)));
    assert!(asked.contains(&reroute(&ids[2..], other, true)));
    // Another proxy stays with the profiles, and none is for now only.
    let all = |route_id, only_now| (true, (vec![reroute(&ids, route_id, only_now)], Vec::new()));
    assert_eq!(ask(Answer::Through(new)).await, all(new, false));
    assert_eq!(ask(Answer::Bare).await, all(RouteId::DIRECT, true));
    let stop = ProfileStop {
        profile_ids: ids.clone(),
        force: false,
    };
    assert_eq!(ask(Answer::Stop).await, (true, (Vec::new(), vec![stop])));
}
