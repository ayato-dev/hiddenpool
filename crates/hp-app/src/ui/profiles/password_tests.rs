//! Passwords of profiles as a person meets them.
#![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

use gpui_kit::TestAppContext;
use hp_domain::ProfileId;
use hp_domain::command::profiles::StageCreate;
use hp_domain::command::seals::{ProfileLock, ProfileSeal};
use hp_domain::profile::{LabelColor, ProfileCard, StageName};
use hp_domain::route::Password;
use hp_domain::session::{LaunchProblem, SealProblem, SessionState};

use super::labels;
use super::opening::{Press, press};
use super::password::{self, Work};
use super::tests::session;
use crate::ui::testing::Page;
use crate::ui::{self, Ui};

const PASSWORD: &str = "seven quiet lamps under water";

impl Page {
    pub fn sealed(&mut self, name: &str) -> ProfileId {
        let card = self.create(name, 1).remove(0);
        self.ask(ProfileSeal {
            profile_ids: vec![card.id],
            password: Password::new(PASSWORD.to_owned()),
        });
        self.until(card.id, |card| card.seal.is_some());
        card.id
    }

    fn card(&mut self, id: ProfileId) -> ProfileCard {
        self.lists().profile(id).unwrap().clone()
    }

    /// The work with the data goes on after the answer.
    fn until(&mut self, id: ProfileId, is_so: impl Fn(&ProfileCard) -> bool) {
        for _ in 0..40 {
            let is_idle = self.lists().session(id).is_none();
            if is_idle && is_so(&self.card(id)) {
                return;
            }
            self.settle();
        }
        let card = self.card(id);
        assert!(is_so(&card), "{card:?}");
    }

    fn password(&mut self, work: Work, id: ProfileId) {
        self.window
            .update(|window, cx| password::run(work, vec![id], window, cx));
        self.settle();
        assert!(self.has_dialog());
    }
}

#[gpui_kit::test]
fn a_profile_gets_a_password_only_when_the_person_knows_what_it_means(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let id = page.create("Shop", 1).remove(0).id;
    page.password(Work::Give, id);
    page.write("short");
    page.press("enter");
    page.write("shorter");
    page.press("enter");
    assert!(page.has_dialog(), "they differ");
    // From the second field back to the first one, and once more.
    page.press("secondary-a");
    page.write("short");
    page.click("password-understand");
    page.click("password-yes");
    assert!(page.has_dialog(), "the core does not take a short one");
    page.press("escape");
    assert!(!page.has_dialog());
    assert_eq!(page.card(id).seal, None);

    page.password(Work::Give, id);
    page.write(PASSWORD);
    page.press("enter");
    page.write(PASSWORD);
    page.press("enter");
    assert!(page.has_dialog(), "nobody has said that they understand");
    page.click("password-understand");
    page.click("password-yes");
    assert!(!page.has_dialog());
    page.until(id, |card| card.seal.is_some());
    assert!(!page.card(id).is_locked());
}

#[gpui_kit::test]
fn a_locked_profile_asks_for_its_password_and_opens(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let id = page.sealed("Shop");
    page.press("secondary-shift-l");
    assert!(page.card(id).is_locked());
    page.press("home");
    page.press("secondary-enter");
    assert!(page.has_dialog());
    page.write("not the password at all");
    page.press("enter");
    assert!(page.has_dialog() && page.card(id).is_locked());
    page.write(PASSWORD);
    page.press("enter");
    assert!(!page.card(id).is_locked());
    // It has neither a browser nor a proxy, and those are the next questions.
    page.click("browser-yes");
    page.click("gate-direct");
    let waits = SessionState::AwaitsBrowser;
    assert_eq!(page.lists().session(id), Some(&waits));
}

/// A crash has left its data open, and nobody but the person knows how to encrypt them.
#[gpui_kit::test]
fn whoever_presses_encrypt_on_a_locked_profile_is_asked_for_its_password(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let id = page.sealed("Shop");
    page.ask(ProfileLock::default());
    page.settle();
    page.window.update(|_, cx| press(Press::Seal, vec![id], cx));
    page.settle();
    assert!(page.has_dialog());
    page.write(PASSWORD);
    page.press("enter");
    assert!(!page.has_dialog() && !page.card(id).is_locked());
}

/// The menu is about all that are chosen, and some of them may have no password.
#[gpui_kit::test]
fn a_password_opens_the_locked_ones_among_the_chosen(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let locked = page.sealed("Shop");
    let others = page.create("Ads", 2);
    page.ask(ProfileLock::default());
    let ids = others.iter().map(|card| card.id).chain([locked]).collect();
    page.window
        .update(|window, cx| password::run(Work::Unlock, ids, window, cx));
    page.settle();
    page.write(PASSWORD);
    page.press("enter");
    assert!(!page.has_dialog() && !page.card(locked).is_locked());
}

#[gpui_kit::test]
fn whoever_locks_an_open_profile_hears_that_it_is_locked_later(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let (open, closed) = (page.sealed("Shop"), page.sealed("Ads"));
    for (id, toasts) in [(closed, 0), (open, 1)] {
        page.window.update(|window, cx| {
            let store = Ui::global(cx).profiles.clone();
            let runs = session(open, SessionState::Running { since: 0 });
            store.update(cx, |store, cx| store.take_sessions(vec![runs], cx));
            password::run(Work::Lock, vec![id], window, cx);
        });
        page.settle();
        assert_eq!(page.toasts(), toasts);
    }
}

#[gpui_kit::test]
fn a_password_is_taken_away_only_by_whoever_knows_it(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let id = page.sealed("Shop");
    page.password(Work::Take, id);
    page.write("not the password at all");
    page.press("enter");
    assert!(page.has_dialog() && page.card(id).seal.is_some());
    page.press("secondary-a");
    page.write(PASSWORD);
    page.press("enter");
    assert!(!page.has_dialog());
    page.until(id, |card| card.seal.is_none());
}

/// Nobody can see whether they are at it.
#[gpui_kit::test]
fn a_stage_is_not_taken_from_locked_profiles_without_a_question(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let stage = page.ask(StageCreate {
        name: StageName::new("Warm up").unwrap(),
        color: LabelColor::Blue,
    });
    page.sealed("Shop");
    page.ask(ProfileLock::default());
    page.window
        .update(|window, cx| labels::open(labels::List::Stages, window, cx));
    page.settle();
    page.click(format!("stage-{}-delete", stage.id).leak());
    assert_eq!(page.lists().stages.len(), 1);
    assert!(page.window.debug_bounds("confirm-yes").is_some());
}

#[gpui_kit::test]
fn of_a_locked_profile_there_is_only_a_name_to_see(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    let id = page.sealed("Shop");
    page.ask(ProfileLock::default());
    page.press("home");
    page.press("enter");
    assert!(page.window.debug_bounds("fingerprint-check").is_none());
    page.click("profile-press");
    assert!(page.has_dialog());
    page.press("escape");
    let screen = page.screen();
    page.window.update(|window, cx| {
        let screen = screen.clone();
        screen.update(cx, |screen, cx| {
            screen.search_for("engine:aliasmode", window, cx);
        });
    });
    page.settle();
    assert_eq!(page.shown(), [] as [&str; 0]);
    let locked = page
        .window
        .update(|_, cx| Ui::global(cx).profiles.read(cx).lists().open_count());
    assert_eq!((locked, page.card(id).is_locked()), (0, true));
}

/// Data that are not encrypted would lie there without the program.
#[gpui_kit::test]
fn whoever_quits_is_asked_about_data_that_lie_open(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.sealed("Shop");
    let not_sealed = LaunchProblem::NotSealed(SealProblem::NoRoom);
    for (problem, is_asked) in [(LaunchProblem::Blocked, false), (not_sealed, true)] {
        let question = page.window.update(|_, cx| {
            let store = Ui::global(cx).profiles.clone();
            store.update(cx, |store, cx| store.pretend_failed(problem, cx));
            ui::ends_with_the_program(cx)
        });
        assert_eq!(question.is_some(), is_asked);
    }
}
