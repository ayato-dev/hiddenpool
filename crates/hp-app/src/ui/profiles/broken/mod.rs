//! The small window over everything that tells of a proxy (03 §9): that it has broken off and
//! nothing goes out of its profiles any more, or that it shows another address and pages go on. It
//! comes by itself, as nothing else here does: whoever works in a browser does not look at the list
//! of profiles. There is never more than one, and stopped traffic goes first.

mod changed;
mod news;
mod stopped;
mod window;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Entity, Global, Task, WindowBounds, WindowKind,
    WindowOptions, px, size,
};
use hp_domain::error::CommandError;
use hp_domain::session::SessionState;
use hp_domain::{ProfileId, RouteId};
use hp_ui::components::window_bar;

use super::entries;
use crate::ui::Ui;
use crate::ui::sounds::{self, Sound};
use changed::{Changed, Wish};
use news::{Heard, Told};
use stopped::{CutId, Stopped};
use window::{Topic, Work};

pub use changed::{restart_alert, restart_line, setting};
pub use stopped::line;
pub use window::Broken;
#[cfg(feature = "test-support")]
pub use window::{Moment, SIZE};

#[derive(Default)]
struct Alarm {
    is_opening: bool,
    shown: Option<Shown>,
    /// The person waits for these to come back. The list of profiles still tells of them.
    put_off: HashSet<CutId>,
    /// The person wants to hear nothing of stopped traffic there until the profile closes.
    quiet: HashSet<ProfileId>,
    /// The same of new addresses.
    ignored: HashSet<ProfileId>,
    heard: Heard,
    /// When the window may tell of the next addresses, and who waits for that.
    next: Option<(Instant, Task<()>)>,
}

struct Shown {
    window: AnyWindowHandle,
    broken: Entity<Broken>,
}

impl Global for Alarm {}

/// What the person has heard once they have answered, and will hear again if nothing comes of it.
enum Said {
    Cuts(Vec<CutId>),
    Addresses(Vec<Told>),
}

/// An answer as the topic of the window takes it.
struct Taken {
    /// Whom it is for: each proxy with those of its profiles.
    by_way: Vec<(RouteId, Vec<ProfileId>)>,
    /// What is to be saved first.
    wishes: Vec<Wish>,
    said: Said,
}

/// Watches the profiles from the start of the program to its end.
pub fn init(cx: &mut App) {
    cx.set_global(Alarm::default());
    let (profiles, proxies) = (
        Ui::global(cx).profiles.clone(),
        Ui::global(cx).proxies.clone(),
    );
    cx.observe(&profiles, |_, cx| {
        forget_closed(cx);
        look(cx);
    })
    .detach();
    // One whose new addresses were ignored may be told of again.
    cx.observe(&proxies, |_, cx| look(cx)).detach();
}

/// A profile that closes only to open again is still the one the person has answered for.
fn forget_closed(cx: &mut App) {
    let lists = entries::lists(cx);
    let sessions = Arc::clone(&lists.sessions);
    let is_open = |id: &ProfileId| sessions.get(id).is_some_and(SessionState::is_active);
    let runs = |id| matches!(sessions.get(&id), Some(SessionState::Running { .. }));
    let used = sessions.keys().filter(|id| is_open(id));
    let used: HashSet<RouteId> = used.filter_map(|id| lists.way_of(*id)).collect();
    let alarm = cx.global_mut::<Alarm>();
    alarm.put_off.retain(|(id, _)| is_open(id));
    alarm.quiet.retain(is_open);
    alarm.ignored.retain(is_open);
    alarm
        .heard
        .forget(runs, |route_id| used.contains(&route_id));
}

/// Something has changed: the open window follows it, or the next one comes.
fn look(cx: &mut App) {
    let alarm = cx.global::<Alarm>();
    if alarm.is_opening {
        return;
    }
    if let Some(Shown { broken, .. }) = &alarm.shown {
        broken.clone().update(cx, Broken::follow);
    } else if let Some(route_id) = stopped::waiting(cx) {
        sounds::play(Sound::Failed, cx);
        open_about(Topic::Stopped(Stopped::new(route_id, cx)), cx);
    } else if let Some(route_ids) = due(cx) {
        open_about(Topic::Changed(Changed::new(route_ids)), cx);
    }
}

/// The proxies whose new addresses the person hears of now. If that is later, somebody waits for
/// it.
fn due(cx: &mut App) -> Option<Vec<RouteId>> {
    let news = changed::unheard(cx);
    let now = cx.background_executor().now();
    let alarm = cx.global_mut::<Alarm>();
    let comes_at = alarm.heard.comes_at(&news, now);
    if comes_at.is_some_and(|comes_at| comes_at <= now) {
        alarm.next = None;
        let routes: HashSet<RouteId> = news.iter().map(|(_, new)| new.route_id).collect();
        return Some(routes.into_iter().collect());
    }
    if alarm.next.as_ref().map(|(at, _)| *at) != comes_at {
        let waits = comes_at.map(|comes_at| {
            let task = cx.spawn(async move |cx| {
                let executor = cx.background_executor().clone();
                // The timers of Windows may wake a moment too early, and nobody else would look.
                while let Some(rest) = comes_at.checked_duration_since(executor.now())
                    && !rest.is_zero()
                {
                    executor.timer(rest).await;
                }
                cx.update(look);
            });
            (comes_at, task)
        });
        cx.global_mut::<Alarm>().next = waits;
    }
    None
}

/// Tells of stopped traffic, whatever the person has said to it before.
pub fn show(cx: &mut App) {
    let alarm = cx.global_mut::<Alarm>();
    alarm.put_off.clear();
    if alarm.is_opening {
        return;
    }
    if let Some(Shown { window, broken }) = &alarm.shown {
        let (window, broken) = (*window, broken.clone());
        let shown = window.update(cx, |_, window, cx| {
            broken.update(cx, Broken::tell_of_stopped);
            window.activate_window();
        });
        if shown.is_ok() {
            return;
        }
        cx.global_mut::<Alarm>().shown = None;
    }
    if let Some(route_id) = stopped::first(cx, |_, _| true) {
        open_about(Topic::Stopped(Stopped::new(route_id, cx)), cx);
    }
}

fn open_about(topic: Topic, cx: &mut App) {
    let broken = cx.new(|_| Broken::new(topic));
    open(broken, cx);
}

fn open(broken: Entity<Broken>, cx: &mut App) {
    cx.global_mut::<Alarm>().is_opening = true;
    broken.update(cx, |broken, _| broken.appear());
    let headless = Ui::global(cx).headless;
    let bounds = Bounds::centered(None, size(px(window::SIZE.0), px(window::SIZE.1)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        is_resizable: false,
        is_minimizable: false,
        kind: WindowKind::PopUp,
        show: !headless,
        // Whoever types in the browser goes on typing there and presses nothing here.
        focus: false,
        ..window_bar::window_options()
    };
    let view = broken.clone();
    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
        let this = view.clone();
        window.on_window_should_close(cx, move |_, cx| {
            // It goes by itself, as soon as what the person has chosen is saved. Not before the
            // system is done with asking.
            let this = this.clone();
            cx.spawn(async move |cx| cx.update(|cx| this.update(cx, Broken::leave)))
                .detach();
            false
        });
        view
    });
    cx.spawn(async move |cx| {
        let opened = opening.await;
        cx.update(|cx| {
            let alarm = cx.global_mut::<Alarm>();
            alarm.is_opening = false;
            match opened {
                Ok((window, _)) => {
                    alarm.shown = Some(Shown { window, broken });
                    // Something may have changed meanwhile.
                    look(cx);
                }
                Err(error) => tracing::error!(%error, "cannot tell of a proxy"),
            }
        });
    })
    .detach();
}

/// The window goes, and there may be something else to tell of.
fn dismiss(broken: &Entity<Broken>, cx: &mut App) {
    let shown = &mut cx.global_mut::<Alarm>().shown;
    if let Some(Shown { window, .. }) = shown.take_if(|shown| shown.broken == *broken) {
        let _ = window.update(cx, |_, window, _| window.remove_window());
        look(cx);
    }
}

/// Nothing has come of the answer, and the window says why. The person may have left it, and it may
/// be about something else by now.
fn come_to_nothing(
    broken: &Entity<Broken>,
    work: &Work,
    said: &Said,
    error: &CommandError,
    cx: &mut App,
) {
    let alarm = cx.global_mut::<Alarm>();
    match said {
        Said::Cuts(cuts) => alarm.put_off.retain(|cut| !cuts.contains(cut)),
        Said::Addresses(told) => alarm.heard.take_back(told),
    }
    let is_there = |shown: &Shown| shown.broken == *broken;
    let is_there = alarm.shown.as_ref().is_some_and(is_there);
    let may_come = alarm.shown.is_none() && !alarm.is_opening;
    let problem = window::refusal(work.answer, error, cx);
    let failed = broken.update(cx, |broken, cx| broken.fail(work, problem.clone(), cx));
    if is_there {
        look(cx);
    }
    if failed && (is_there || may_come) && broken.read(cx).asks_again(cx) {
        if may_come {
            open(broken.clone(), cx);
        }
    } else {
        crate::ui::window::tell_error(&problem, cx);
    }
}
