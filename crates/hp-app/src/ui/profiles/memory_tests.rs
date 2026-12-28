//! The driver that keeps disposable profiles off the disk is offered once.
#![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

use gpui_kit::{Modifiers, TestAppContext};
use hp_domain::ProfileId;
use hp_domain::command::memory::MemoryStatus;
use hp_domain::command::profiles::ProfileClone;
use hp_domain::engine::EngineState;
use hp_domain::memory::InMemory;
use hp_domain::profile::{EngineId, ProfileKind};

use super::gate;
use crate::ui::testing::Page;
use crate::ui::{engines, in_memory};

impl Page {
    /// On a computer without the driver.
    fn with_disposable(cx: &mut TestAppContext) -> (Self, ProfileId) {
        let mut page = Self::new(cx);
        let card = page.create("Shop", 1).remove(0);
        let copy = page.ask(ProfileClone {
            profile_id: card.id,
            name: card.name.clone(),
            engine: None,
            kind: Some(ProfileKind::Disposable),
        });
        page.window.update(|_, cx| {
            in_memory::pretend(InMemory::NeedsDriver, cx);
            engines::pretend_state(&EngineId::ALIASMODE, EngineState::Installed, cx);
        });
        (page, copy.id)
    }

    fn open(&mut self, id: ProfileId) {
        self.window.update(|_, cx| gate::launch(vec![id], cx));
        self.settle();
    }

    fn is_offered(&mut self) -> bool {
        self.window.update(|window, _| window.refresh());
        self.window.run_until_parked();
        self.window.debug_bounds("driver-install").is_some()
    }
}

#[gpui_kit::test]
fn the_driver_is_offered_once(cx: &mut TestAppContext) {
    let (mut page, id) = Page::with_disposable(cx);
    page.open(id);
    assert!(page.is_offered());
    // Whoever only closes the window has not answered, and the profile stays closed.
    page.press("escape");
    assert!(!page.has_dialog());
    page.open(id);
    page.click("driver-later");
    assert!(!page.is_offered());
    page.click("gate-cancel");
    page.open(id);
    assert!(!page.is_offered() && page.has_dialog());
}

/// The driver was there when the program started, and has gone since.
#[gpui_kit::test]
fn a_driver_that_has_gone_is_offered(cx: &mut TestAppContext) {
    let (mut page, id) = Page::with_disposable(cx);
    let becomes = |page: &mut Page, status| {
        page.window.update(|_, cx| in_memory::pretend(status, cx));
    };
    becomes(&mut page, InMemory::Yes);
    page.open(id);
    assert!(!page.is_offered());
    page.click("gate-cancel");
    becomes(&mut page, InMemory::OldDriver);
    page.open(id);
    assert!(page.is_offered());
    page.press("escape");
    // It is not in the way of anybody who cannot do anything about it now.
    becomes(&mut page, InMemory::NeedsRestart);
    page.open(id);
    assert!(!page.is_offered() && page.has_dialog());
}

/// Whoever closes the window while Windows installs the driver has it all the same.
#[gpui_kit::test]
fn the_driver_is_there_without_its_window_too(cx: &mut TestAppContext) {
    let (mut page, id) = Page::with_disposable(cx);
    page.open(id);
    assert!(page.is_offered());
    let install = page.bounds("driver-install").center();
    page.window.simulate_click(install, Modifiers::default());
    page.press("escape");
    let known = page.window.update(|_, cx| in_memory::status(cx));
    assert_eq!(known, Some(page.ask(MemoryStatus {})));
}

#[gpui_kit::test]
fn only_a_disposable_profile_needs_the_driver(cx: &mut TestAppContext) {
    let (mut page, copy) = Page::with_disposable(cx);
    let cards = page.lists().profiles;
    let usual = cards.iter().find(|card| card.id != copy).unwrap().id;
    page.open(usual);
    assert!(!page.is_offered() && page.has_dialog());
}

#[gpui_kit::test]
fn whoever_installs_the_driver_goes_on(cx: &mut TestAppContext) {
    let (mut page, id) = Page::with_disposable(cx);
    page.open(id);
    page.click("driver-install");
    // Nobody answers in a test, so the driver comes only where it is already.
    let is_here = page.ask(MemoryStatus {}) == InMemory::Yes;
    assert_eq!(page.is_offered(), !is_here);
    let known = page.window.update(|_, cx| in_memory::status(cx)).unwrap();
    assert_eq!(known == InMemory::Yes, is_here);
    page.click(if is_here {
        "gate-cancel"
    } else {
        "driver-later"
    });
}
