//! The one window of the program: opening it, remembering its place, and what closing means
//! (01 §9.3, 07 §2.1).

use std::time::Duration;

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Global, SharedString, Task, Window, WindowOptions,
};
use hp_domain::error::CommandError;
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::components::window_bar;

use super::placement::Spot;
use super::profiles::entries;
use super::settings_store::SettingsStore;
use super::shell::Shell;
use super::sounds::{self, Sound};
use super::{Failure, Ui, UiError, appearance, close_question, i18n, placement, tray};

/// Troubles that wait for the window: a program without it may run into the same ones for days.
const MOST_UNTOLD: usize = 3;
/// The place of the window is saved this long after it was last moved.
const SETTLED: Duration = Duration::from_millis(500);

/// What is to be done in the window.
type Act = Box<dyn FnOnce(&mut Window, &mut App)>;

/// The window as far as the program knows; the person may have closed an open one.
enum Presence {
    /// With what waits for it.
    Opening(Vec<Act>),
    Open(AnyWindowHandle),
}

impl Global for Presence {}

/// What went wrong while there was no window to tell it in, the last ones.
#[derive(Default)]
struct Untold(Vec<SharedString>);

impl Global for Untold {}

/// Opens the window at the start of the program. A program without a window and without a way
/// to say so would be a riddle, so a failure ends it.
pub fn open_first(failure: Failure, cx: &mut App) {
    let opening = open(cx);
    cx.spawn(async move |cx| {
        if let Err(error) = opening.await {
            failure.set(Some(error));
            cx.update(super::quit);
        }
    })
    .detach();
}

/// Brings the window to the person, opening it if it is closed.
pub fn show(cx: &mut App) {
    show_and(cx, |_, _| {});
}

/// [`show`] that runs `act` on the window as soon as it is there.
pub fn show_and(cx: &mut App, act: impl FnOnce(&mut Window, &mut App) + 'static) {
    // Whoever calls from the window itself holds it until its event is over, and it would look
    // as if it were closed.
    cx.defer(move |cx| come(Box::new(act), cx));
}

fn come(act: Act, cx: &mut App) {
    if cx.has_global::<Presence>()
        && let Presence::Opening(acts) = cx.global_mut()
    {
        acts.push(act);
        return;
    }
    #[cfg(target_os = "macos")]
    super::mac::come_forward(cx);
    if with_window(cx, |window, _| window.activate_window()).is_some() {
        with_window(cx, act);
        return;
    }
    let opening = open(cx);
    cx.spawn(async move |cx| match opening.await {
        Ok(()) => cx.update(|cx| {
            with_window(cx, act);
        }),
        Err(error) => tracing::error!(%error, "cannot open the window again"),
    })
    .detach();
}

/// Runs `act` on the window if it is open. Does nothing while the window itself is busy with
/// an event: from there, defer the call.
pub fn with_window<T>(cx: &mut App, act: impl FnOnce(&mut Window, &mut App) -> T) -> Option<T> {
    let Some(&Presence::Open(handle)) = cx.try_global::<Presence>() else {
        return None;
    };
    handle.update(cx, |_, window, cx| act(window, cx)).ok()
}

/// Tells about a failure with a toast and a sound. Without a window the toast comes as soon as there
/// is one.
pub fn tell_error(text: &SharedString, cx: &mut App) {
    let shown = with_window(cx, |window, cx| tell_error_in(text.clone(), window, cx));
    if shown.is_none() {
        tracing::warn!(%text, "an error came while the window was closed");
        sounds::play(Sound::Failed, cx);
        let Untold(untold) = cx.default_global();
        untold.retain(|known| known != text);
        untold.push(text.clone());
        let too_many = untold.len().saturating_sub(MOST_UNTOLD);
        untold.drain(..too_many);
    }
}

/// The sound of them has been heard already.
fn tell_the_untold(cx: &mut App) {
    let Untold(untold) = std::mem::take(cx.default_global());
    with_window(cx, |window, cx| {
        for text in untold {
            toast::show(ToastKind::Error, text, None, window, cx);
        }
    });
}

/// The same in the window it belongs to, which need not be that of the program.
pub fn tell_error_in(text: SharedString, window: &mut Window, cx: &mut App) {
    toast::show(ToastKind::Error, text, None, window, cx);
    sounds::play(Sound::Failed, cx);
}

fn open(cx: &mut App) -> Task<Result<(), UiError>> {
    let saved = &SettingsStore::read(cx).ui.windows;
    open_at(placement::restore(saved, cx), cx)
}

pub(super) fn open_at(spot: Option<Spot>, cx: &mut App) -> Task<Result<(), UiError>> {
    let headless = Ui::global(cx).headless;
    let options = WindowOptions {
        window_bounds: spot.map(|spot| spot.bounds),
        display_id: spot.map(|spot| spot.display),
        window_min_size: Some(placement::min_size()),
        show: !headless,
        focus: !headless,
        ..window_bar::window_options()
    };
    cx.set_global(Presence::Opening(Vec::new()));
    let opening = gpui_kit::open_window(options, cx, |window, cx| {
        window.on_window_should_close(cx, should_close);
        cx.new(|cx| Shell::new(window, cx))
    });
    cx.spawn(async move |cx| {
        let opened = opening.await;
        cx.update(|cx| match opened {
            Ok((handle, _)) => {
                let before = std::mem::replace(cx.global_mut(), Presence::Open(handle));
                if let Presence::Opening(acts) = before {
                    for act in acts {
                        with_window(cx, act);
                    }
                }
                tell_the_untold(cx);
                // Windows may have changed its theme while there was no window to notice it.
                appearance::follow(cx);
                Ok(())
            }
            Err(e) => {
                cx.remove_global::<Presence>();
                Err(UiError::Window(e.to_string()))
            }
        })
    })
}

/// Saves where the window is once it has stopped moving. The returned task is the wait: the
/// next move replaces it.
pub fn remember_place(cx: &App) -> Task<()> {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(SETTLED).await;
        cx.update(|cx| {
            let saved = SettingsStore::read(cx).ui.windows.clone();
            let places = with_window(cx, |window, cx| placement::remember(&saved, window, cx));
            let Some(places) = places.flatten() else {
                return;
            };
            if places != saved {
                let settings = Ui::global(cx).settings.clone();
                settings.update(cx, |settings, cx| settings.remember_windows(&places, cx));
            }
        });
    })
}

/// What closing the window does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Closing {
    /// The person has not decided yet.
    Ask,
    /// The window goes, the program works on next to the clock.
    KeepWorking,
    Quit,
}

impl Closing {
    /// When nothing could bring the window back, closing always quits.
    fn decide(keep_working: Option<bool>, can_come_back: bool) -> Self {
        match keep_working {
            _ if !can_come_back => Self::Quit,
            None => Self::Ask,
            Some(true) => Self::KeepWorking,
            Some(false) => Self::Quit,
        }
    }
}

/// Whether the person can open the window again: from the icon next to the clock, or from the
/// Dock of a Mac.
pub fn can_come_back(cx: &App) -> bool {
    let is_in_dock = cfg!(target_os = "macos") && !Ui::global(cx).headless;
    is_in_dock || tray::is_there(cx)
}

/// What the button of the window does, for keys and menus.
#[cfg(target_os = "macos")]
pub fn close(cx: &mut App) {
    with_window(cx, |window, cx| {
        if should_close(window, cx) {
            window.remove_window();
        }
    });
}

fn should_close(window: &mut Window, cx: &mut App) -> bool {
    let keep_working = SettingsStore::read(cx).app.close_to_tray;
    match Closing::decide(keep_working, can_come_back(cx)) {
        Closing::Ask => {
            close_question::ask(window, cx);
            false
        }
        Closing::KeepWorking => true,
        Closing::Quit => {
            super::quit(cx);
            // The window stays until the core has saved everything and the program ends.
            false
        }
    }
}

/// The text of a refusal of the core. A refused value comes with a reason that has words of
/// its own, and what one of many profiles has stopped with that profile.
pub fn explain(error: &CommandError, cx: &App) -> SharedString {
    let args = &error.message.args;
    let problem = match args.get("reason") {
        Some(reason) => i18n::text(&format!("refusals.{reason}"), cx),
        None => i18n::text(&error.message.key, cx),
    };
    let lists = entries::lists(cx);
    let profile = args.get("profile_id").and_then(|id| id.parse().ok());
    let profile = profile.and_then(|id| lists.profile(id).or_else(|| lists.bin.card(id)));
    let Some(profile) = profile else {
        return problem;
    };
    let values = [("name", profile.name.as_str()), ("problem", &*problem)];
    i18n::locale(cx).fill("errors.of_profile", &values).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_never_hides_the_window_where_nothing_could_bring_it_back() {
        assert_eq!(Closing::decide(Some(true), false), Closing::Quit);
        assert_eq!(Closing::decide(None, false), Closing::Quit);
    }

    #[test]
    fn closing_asks_once_and_then_does_what_was_answered() {
        assert_eq!(Closing::decide(None, true), Closing::Ask);
        assert_eq!(Closing::decide(Some(true), true), Closing::KeepWorking);
        assert_eq!(Closing::decide(Some(false), true), Closing::Quit);
    }
}
