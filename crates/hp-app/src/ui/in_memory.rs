//! Whether disposable profiles stay off the disk, and the driver Windows needs for that (09 §8).

use std::rc::Rc;

use gpui_kit::{App, AppContext as _, Context, IntoElement, ParentElement as _, Render, Window};
use hp_domain::command::memory::{MemoryInstallDriver, MemoryStatus};
use hp_domain::memory::InMemory;
use hp_domain::profile::{ProfileCard, ProfileKind};
use hp_ui::components::Callback;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::dialog::Contents;

use super::awaited::{self, Awaited, Awaits};
use super::card::{trouble, words};
use super::settings_store::SettingsStore;
use super::{Ui, i18n};

/// What this computer can do. Lives as long as the program.
#[derive(Default)]
pub struct MemoryStore {
    /// `None`: the core has not told yet.
    status: Option<InMemory>,
    /// What the core would tell on another computer, for pictures and tests.
    #[cfg(feature = "test-support")]
    pretended: Option<InMemory>,
}

pub fn status(cx: &App) -> Option<InMemory> {
    Ui::global(cx).memory.read(cx).status
}

fn learn(status: InMemory, cx: &mut App) {
    let store = Ui::global(cx).memory.clone();
    store.update(cx, |store, cx| {
        store.status = Some(status);
        cx.notify();
    });
}

/// Asks the core how it is now, and goes on with `then`. Other programs bring the driver and take it
/// away as well.
pub fn look_again(cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
    let answer = Ui::global(cx).core.call(MemoryStatus {});
    cx.spawn(async move |cx| {
        let answer = answer.await;
        cx.update(|cx| {
            #[cfg(feature = "test-support")]
            let answer = Ui::global(cx).memory.read(cx).pretended.map_or(answer, Ok);
            match answer {
                Ok(status) => learn(status, cx),
                Err(error) => tracing::warn!(%error, "nobody knows whether data stay in memory"),
            }
            then(cx);
        });
    })
    .detach();
}

pub fn is_disposable(card: &ProfileCard) -> bool {
    card.kind == ProfileKind::Disposable
}

/// Whether to ask about the driver now. Whoever has said no is not asked again.
pub fn is_to_offer<'a>(cards: impl IntoIterator<Item = &'a ProfileCard>, cx: &App) -> bool {
    matches!(
        status(cx),
        Some(InMemory::NeedsDriver | InMemory::OldDriver)
    ) && SettingsStore::db(cx).launch_offer_driver
        && cards.into_iter().any(is_disposable)
}

/// Offers the driver. `then` comes after the answer, whatever it is.
pub fn offer(then: impl Fn(&mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) {
    let offer = cx.new(|_| Offer {
        awaited: Awaited::default(),
        then: Rc::new(then),
    });
    let title = |_: &Offer, cx: &App| {
        i18n::text(
            match status(cx) {
                Some(InMemory::NeedsRestart) => "in_memory.restart_title",
                _ => "in_memory.title",
            },
            cx,
        )
    };
    awaited::open(&offer, title, window, cx);
}

struct Offer {
    awaited: Awaited,
    then: Callback,
}

impl Awaits for Offer {
    fn awaited(&mut self) -> &mut Awaited {
        &mut self.awaited
    }
}

impl Offer {
    fn install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.awaited.begin() {
            return;
        }
        cx.notify();
        let answer = Ui::global(cx).core.call(MemoryInstallDriver {});
        cx.spawn_in(window, async move |this, cx| {
            let Some(status) = awaited::hear(&this, answer, cx).await else {
                return;
            };
            // The person may have closed this window meanwhile.
            let _ = cx.update(|_, cx| learn(status, cx));
            let _ = this.update_in(cx, |this, window, cx| {
                if status == InMemory::Yes {
                    this.go_on(true, window, cx);
                } else {
                    // The person has said no to Windows and may still change their mind, or the
                    // window tells now that the computer has to be started again.
                    this.awaited.end();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `is_wanted`: a driver that goes one day is offered again.
    fn go_on(&self, is_wanted: bool, window: &mut Window, cx: &mut Context<Self>) {
        if SettingsStore::db(cx).launch_offer_driver != is_wanted {
            let settings = Ui::global(cx).settings.clone();
            settings.update(cx, |settings, cx| settings.offer_driver(is_wanted, cx));
        }
        self.awaited.close(window, cx);
        // One window cannot open while the other is still there.
        let then = Rc::clone(&self.then);
        window.defer(cx, move |window, cx| then(window, cx));
    }
}

impl Render for Offer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let goes_on = |is_wanted: bool, cx: &mut Context<Self>| {
            let this = cx.entity();
            move |window: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| this.go_on(is_wanted, window, cx));
            }
        };
        if status(cx) == Some(InMemory::NeedsRestart) {
            let ok = i18n::text("notice.ok", cx);
            let ok = Action::new("driver-ok", ok, ActionLook::Main, goes_on(true, cx));
            return Contents::new()
                .child(words(i18n::text("in_memory.restart", cx), cx))
                .buttons([ok]);
        }
        let (text, install) = match status(cx) {
            Some(InMemory::OldDriver) => ("in_memory.text_old", "in_memory.update"),
            _ => ("in_memory.text", "in_memory.install"),
        };
        let later = Action::new(
            "driver-later",
            i18n::text("in_memory.later", cx),
            ActionLook::Quiet,
            goes_on(false, cx),
        );
        let this = cx.entity();
        let install = Action::new(
            "driver-install",
            i18n::text(install, cx),
            ActionLook::Main,
            move |window, cx| this.update(cx, |this, cx| this.install(window, cx)),
        );
        Contents::new()
            .child(words(i18n::text(text, cx), cx))
            .children(self.awaited.problem().map(|text| trouble(text, cx)))
            .buttons([later, install.busy(self.awaited.is_busy())])
    }
}

/// From now on the core seems to tell this when it is asked.
#[cfg(feature = "test-support")]
pub fn pretend(status: InMemory, cx: &mut App) {
    let store = Ui::global(cx).memory.clone();
    store.update(cx, |store, _| store.pretended = Some(status));
}
