//! What lies over a page: who has the keyboard then, and which question comes.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::TestAppContext;
use gpui_kit::component::WindowExt;

use super::close_question;
use super::confirm::{self, Question};
use super::stage::{self, Scene};
use super::testing::Page;

fn question() -> Question {
    Question {
        title: "Delete?".into(),
        text: "It cannot be undone.".into(),
        yes: "Delete".into(),
    }
}

#[gpui_kit::test]
fn a_window_keeps_the_keyboard_when_another_page_of_it_opens(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    page.press("home");
    page.press("enter");
    page.click("profile-fingerprint");
    page.press("delete");
    assert_eq!(page.lists().profiles.len(), 1, "the list under it heard it");
    page.press("escape");
    assert!(page.window.debug_bounds("card-close").is_none());
}

#[gpui_kit::test]
fn the_search_of_a_page_is_out_of_reach_under_a_window(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 1);
    page.press("home");
    page.press("enter");
    page.press("secondary-f");
    page.write("nothing like it");
    page.press("escape");
    assert_eq!(page.shown(), ["Shop"]);
}

#[gpui_kit::test]
fn enter_presses_the_button_that_has_the_keyboard(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    for (tabs, is_yes) in [(0, false), (1, true)] {
        let said = Rc::new(Cell::new(false));
        let hears = Rc::clone(&said);
        page.window.update(move |window, cx| {
            confirm::ask(question(), move |_, _| hears.set(true), window, cx);
        });
        page.settle();
        for _ in 0..tabs {
            page.press("tab");
        }
        page.tap("enter");
        assert_eq!(said.get(), is_yes);
        assert!(!page.has_dialog());
    }
}

/// The window can be closed whatever is open in it.
#[gpui_kit::test]
fn the_question_about_closing_comes_over_another_one_but_only_once(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.window.update(|window, cx| {
        confirm::ask(question(), |_, _| {}, window, cx);
        close_question::ask(window, cx);
        close_question::ask(window, cx);
    });
    page.settle();
    assert!(page.window.debug_bounds("closing-keep").is_some());
    page.window.update(WindowExt::close_dialog);
    page.settle();
    assert!(page.has_dialog(), "the first question is still there");
    page.window.update(WindowExt::close_dialog);
    page.settle();
    assert!(!page.has_dialog());
}

/// GPUI itself breaks off when a screen reader would be given two things of a window as one.
#[gpui_kit::test]
fn a_screen_reader_is_given_the_name_of_everything_there_is_to_press(cx: &mut TestAppContext) {
    let mut page = Page::new(cx);
    page.create("Shop", 5);
    page.proxy(1080);
    page.proxy(1081);
    for scene in Scene::all() {
        page.stage(|cx| stage::show(scene, cx));
        assert_eq!(page.told().nameless(), [""; 0], "{scene:?}");
        page.stage(stage::clear);
    }
}
