//! The small window over everything that tells of a proxy that has broken off (03 §9): nothing
//! goes out of its profiles any more, and the person says how to go on. It comes by itself, as
//! nothing else here does: whoever works in a browser does not look at the list of profiles.

use std::collections::HashSet;
use std::sync::Arc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Bounds, Context, Global, IntoElement,
    ParentElement as _, Pixels, Render, SharedString, Styled as _, Subscription, Window,
    WindowBounds, WindowKind, WindowOptions, canvas, div, px, size,
};
use hp_domain::command::sessions::{ProfileReroute, ProfileStop};
use hp_domain::command::{Command, Request};
use hp_domain::session::{Cut, CutReason, SessionState};
use hp_domain::settings::DirectPolicy;
use hp_domain::{ProfileId, RouteId};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::check::CheckRow;
use hp_ui::components::icon_button::IconButton;
use hp_ui::components::tile::Tile;
use hp_ui::components::window_bar::{self, drags_window};
use hp_ui::{Icon, TextRole, TextStyled as _, Tone, metrics, tokens};

use super::entries;
use crate::ui::proxies::{self, pick, words};
use crate::ui::settings_store::SettingsStore;
use crate::ui::sounds::{self, Sound};
use crate::ui::{Ui, card, i18n, window};

/// Of the question, which then becomes as high as what it says, and with the list of proxies in it.
pub const SIZE: (f32, f32) = (460., 410.);
pub const SIZE_OF_LIST: (f32, f32) = (680., 720.);
/// Names told before "and more".
const NAMES: usize = 3;

/// A profile and the moment its network was cut.
type CutId = (ProfileId, i64);

#[derive(Default)]
struct Alarm {
    is_opening: bool,
    window: Option<AnyWindowHandle>,
    /// The person waits for these to come back. The list of profiles still tells of them.
    put_off: HashSet<CutId>,
    /// The person wants to hear nothing of these until they close.
    quiet: HashSet<ProfileId>,
}

impl Global for Alarm {}

/// Watches the profiles from the start of the program to its end.
pub fn init(cx: &mut App) {
    cx.set_global(Alarm::default());
    let profiles = Ui::global(cx).profiles.clone();
    cx.observe(&profiles, |_, cx| {
        let sessions = Arc::clone(&entries::lists(cx).sessions);
        let quiet = &mut cx.global_mut::<Alarm>().quiet;
        quiet.retain(|id| matches!(sessions.get(id), Some(SessionState::Running { .. })));
        look(cx);
    })
    .detach();
}

/// Brings the window back, whatever the person has said to it before.
pub fn show(cx: &mut App) {
    cx.global_mut::<Alarm>().put_off.clear();
    if let Some(shown) = cx.global::<Alarm>().window
        && shown
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    {
        return;
    }
    cx.global_mut::<Alarm>().window = None;
    if let Some(route_id) = first(cx, |_, _| true) {
        open(route_id, cx);
    }
}

/// The way that broke off first, of those that are meant.
fn first(cx: &App, is_meant: impl Fn(&ProfileId, &Cut) -> bool) -> Option<RouteId> {
    let cuts = entries::lists(cx).cuts.iter();
    let cuts = cuts.filter(|(id, cut)| is_meant(id, cut));
    let first = cuts.min_by_key(|(_, cut)| cut.since);
    first.map(|(_, cut)| cut.route_id)
}

/// The first broken way the person has not heard of.
fn waiting(cx: &App) -> Option<RouteId> {
    let Alarm { put_off, quiet, .. } = cx.global::<Alarm>();
    first(cx, |id, cut| {
        !quiet.contains(id) && !put_off.contains(&(*id, cut.since))
    })
}

fn look(cx: &mut App) {
    let alarm = cx.global::<Alarm>();
    // The window itself sees what has changed.
    if !alarm.is_opening
        && alarm.window.is_none()
        && let Some(route_id) = waiting(cx)
    {
        sounds::play(Sound::Failed, cx);
        open(route_id, cx);
    }
}

fn open(route_id: RouteId, cx: &mut App) {
    cx.global_mut::<Alarm>().is_opening = true;
    let headless = Ui::global(cx).headless;
    let bounds = Bounds::centered(None, size(px(SIZE.0), px(SIZE.1)), cx);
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
    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
        cx.new(|cx| Broken::new(route_id, window, cx))
    });
    cx.spawn(async move |cx| {
        let opened = opening.await;
        cx.update(|cx| {
            let alarm = cx.global_mut::<Alarm>();
            alarm.is_opening = false;
            match opened {
                Ok((window, _)) => alarm.window = Some(window),
                Err(error) => tracing::error!(%error, "cannot tell that a proxy has broken off"),
            }
        });
    })
    .detach();
}

/// That nothing goes out, and why, in one line.
pub fn line(cut: &Cut, cx: &App) -> SharedString {
    let key = match &cut.why {
        CutReason::Proxy { .. } => "proxy",
        CutReason::Moved { .. } if cut.route_id == RouteId::DIRECT => "own_moved",
        CutReason::Moved { .. } => "moved",
        CutReason::Bare => "bare",
        CutReason::Unclear => "unclear",
    };
    i18n::text(&format!("broken.line.{key}"), cx)
}

/// The same in full.
fn reason(cut: &Cut, cx: &App) -> SharedString {
    let is_straight = cut.route_id == RouteId::DIRECT;
    match &cut.why {
        CutReason::Proxy { problem, .. } => {
            let problem = words::net_problem(*problem, cx);
            i18n::text_with("broken.why.proxy", "problem", &problem, cx)
        }
        CutReason::Moved { place } => {
            let key = if is_straight { "own_moved" } else { "moved" };
            let place = words::place(place, cx);
            i18n::text_with(&format!("broken.why.{key}"), "place", &place, cx)
        }
        CutReason::Bare => i18n::text("broken.why.bare", cx),
        CutReason::Unclear => i18n::text("broken.why.unclear", cx),
    }
}

/// What the person is at.
#[derive(Clone, PartialEq)]
enum Step {
    /// The question and its buttons. `problem`: why the last answer came to nothing.
    Asks { problem: Option<SharedString> },
    /// The list of proxies is open, and the window is as large as it needs.
    Picks,
    /// The answer to these cuts is being carried out.
    Works { answer: Answer, cuts: Vec<CutId> },
}

#[derive(Clone, Copy, PartialEq)]
enum Answer {
    /// The browsers open again and go on this way.
    GoOn(RouteId),
    Stop,
}

/// What the window tells about one way.
pub struct Broken {
    route_id: RouteId,
    step: Step,
    /// The person wants to hear nothing more until these profiles close.
    is_quiet: bool,
    _changes: Option<Subscription>,
}

impl Broken {
    fn new(route_id: RouteId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let profiles = Ui::global(cx).profiles.clone();
        let changes = cx.observe_in(&profiles, window, |this, _, window, cx| {
            this.follow(window, cx);
        });
        // Closed by the system it is put off as well: otherwise nobody would hear of the next one.
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = this.update(cx, |this, cx| this.leave(cx));
            true
        });
        let mut this = Self {
            _changes: Some(changes),
            ..Self::about(route_id)
        };
        let quiet = &cx.global::<Alarm>().quiet;
        this.is_quiet = this.ids(cx).iter().all(|id| quiet.contains(id));
        this
    }

    fn about(route_id: RouteId) -> Self {
        Self {
            route_id,
            step: Step::Asks { problem: None },
            is_quiet: false,
            _changes: None,
        }
    }

    /// For pictures.
    #[cfg(feature = "test-support")]
    pub fn pretend(route_id: RouteId) -> Self {
        Self::about(route_id)
    }

    /// The profiles nothing goes out of, in the order of their names.
    fn profiles(&self, cx: &App) -> Vec<(ProfileId, Cut)> {
        let lists = entries::lists(cx);
        let cuts = lists.cuts.iter();
        let cuts = cuts.filter(|(_, cut)| cut.route_id == self.route_id);
        let mut cuts: Vec<(ProfileId, Cut)> = cuts.map(|(id, cut)| (*id, cut.clone())).collect();
        cuts.sort_by_key(|(id, _)| lists.profile(*id).map(|card| card.name.to_string()));
        cuts
    }

    fn cuts(&self, cx: &App) -> Vec<CutId> {
        let profiles = self.profiles(cx).into_iter();
        profiles.map(|(id, cut)| (id, cut.since)).collect()
    }

    fn ids(&self, cx: &App) -> Vec<ProfileId> {
        self.profiles(cx).into_iter().map(|(id, _)| id).collect()
    }

    /// Turns to the next way when nothing is left to say about this one. What the person is
    /// choosing is for this way, so the next one waits for the end of that.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if self.step == Step::Picks {
            return;
        }
        let left = self.cuts(cx);
        if left.is_empty() {
            if let Some(route_id) = waiting(cx) {
                self.route_id = route_id;
                self.step = Step::Asks { problem: None };
                self.is_quiet = false;
            } else {
                cx.global_mut::<Alarm>().window = None;
                window.remove_window();
            }
        } else if let Step::Works { cuts, .. } = &self.step
            && !cuts.iter().any(|cut| left.contains(cut))
        {
            // Those that are left were cut later, and nobody has answered for them.
            self.step = Step::Asks { problem: None };
        }
    }

    /// Nothing more is said about the present cuts of this way, and the window goes.
    fn leave(&self, cx: &mut Context<Self>) {
        let cuts = self.cuts(cx);
        let alarm = cx.global_mut::<Alarm>();
        for (id, since) in cuts {
            alarm.put_off.insert((id, since));
            if self.is_quiet {
                alarm.quiet.insert(id);
            } else {
                alarm.quiet.remove(&id);
            }
        }
        alarm.window = None;
        // There may be another way to tell of.
        cx.defer(look);
    }

    /// The network of the profiles stays shut until their way is back.
    pub(super) fn wait(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave(cx);
        window.remove_window();
    }

    fn pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.step = Step::Picks;
        window.resize(size(px(SIZE_OF_LIST.0), px(SIZE_OF_LIST.1)));
        window.activate_window();
        let (this, broken) = (cx.entity(), self.route_id);
        let take = move |routes: Vec<RouteId>, window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                // While a new proxy is saved, the window may have turned to the next way.
                if let Some(route_id) = routes.first()
                    && this.route_id == broken
                {
                    this.go_on(*route_id, window, cx);
                }
            });
        };
        window.defer(cx, move |window, cx| {
            pick::open_instead_of(broken, take, window, cx);
        });
        cx.notify();
    }

    /// The browsers open again with their pages. Without a proxy only until they close: the
    /// profiles keep the one they have.
    fn go_on(&mut self, route_id: RouteId, window: &mut Window, cx: &mut Context<Self>) {
        let request = ProfileReroute {
            profile_ids: self.ids(cx),
            route_id,
            only_now: route_id == RouteId::DIRECT,
        };
        // It may have come back while the person was choosing.
        if !request.profile_ids.is_empty() {
            self.ask(Answer::GoOn(route_id), request, window, cx);
        }
    }

    fn stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let request = ProfileStop {
            profile_ids: self.ids(cx),
            force: false,
        };
        self.ask(Answer::Stop, request, window, cx);
    }

    /// The window goes as soon as the last of the browsers begins to close, or says what is wrong.
    fn ask<R: Request + Into<Command>>(
        &mut self,
        answer: Answer,
        request: R,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cuts = self.cuts(cx);
        let works = Step::Works { answer, cuts };
        self.step = works.clone();
        cx.notify();
        let reply = Ui::global(cx).core.call(request);
        cx.spawn_in(window, async move |this, cx| {
            let Err(error) = reply.await else { return };
            let told = this.update_in(cx, |this, window, cx| {
                // Of cuts that are over nobody has to hear any more, and the next question is asked.
                if this.step == works {
                    let problem = Some(window::explain(&error, cx));
                    this.step = Step::Asks { problem };
                }
                this.follow(window, cx);
            });
            if told.is_err() {
                // The person has left, and does not know that nothing has come of it.
                let _ = cx.update(|_, cx| show(cx));
            }
        })
        .detach();
    }

    /// The answer that is being carried out.
    fn at_work(&self) -> Option<Answer> {
        match self.step {
            Step::Works { answer, .. } => Some(answer),
            _ => None,
        }
    }

    /// Why nothing goes out, or what is being done about it.
    fn why(&self, cx: &App) -> Option<SharedString> {
        if let Some(Answer::GoOn(route_id)) = self.at_work() {
            let key = if route_id == RouteId::DIRECT {
                "broken.restarting"
            } else {
                "broken.trying"
            };
            return Some(i18n::text(key, cx));
        }
        self.profiles(cx).first().map(|(_, cut)| reason(cut, cx))
    }

    /// What it means, and for whom.
    fn means(&self, cx: &App) -> SharedString {
        let cuts = self.profiles(cx);
        let lists = entries::lists(cx);
        let names = cuts.iter().filter_map(|(id, _)| lists.profile(*id));
        let names: Vec<String> = names
            .take(NAMES)
            .map(|card| card.name.to_string())
            .collect();
        let more = cuts.len().saturating_sub(names.len());
        let names = names.join(", ");
        let shut = if more == 0 {
            i18n::text_with("broken.shut", "names", &names, cx)
        } else {
            let more = i18n::number(more, cx);
            let values = [("names", &*names), ("more", &*more)];
            i18n::locale(cx).fill("broken.shut_more", &values).into()
        };
        // Without a proxy there is nothing to hide it.
        let is_hidden = self.route_id != RouteId::DIRECT
            && cuts.iter().all(|(_, cut)| {
                matches!(cut.why, CutReason::Proxy { .. } | CutReason::Moved { .. })
            });
        if is_hidden {
            format!("{} {shut}", i18n::text("broken.safe", cx)).into()
        } else {
            shut
        }
    }

    /// What goes on although the way is not what it was: `None` where the settings forbid it.
    fn anyway(&self, cx: &App) -> Option<(&'static str, RouteId)> {
        let cuts = self.profiles(cx);
        let why = cuts.first().map(|(_, cut)| &cut.why);
        if matches!(why, Some(CutReason::Moved { .. })) {
            return Some(("broken.as_it_is", self.route_id));
        }
        let policy = SettingsStore::db(cx).launch_direct_policy;
        (policy != DirectPolicy::Deny).then_some(("broken.direct", RouteId::DIRECT))
    }

    fn buttons(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        type Press = fn(&mut Broken, &mut Window, &mut Context<Broken>);
        let entity = cx.entity();
        let works = self.at_work();
        let button = |id, key: &str, look, answer: Option<Answer>, press: Press| {
            let this = entity.clone();
            let label = i18n::text(key, cx);
            let press = move |window: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| press(this, window, cx));
            };
            let is_busy = works.is_some() && works == answer;
            let button = Action::new(id, label, look, press).wide();
            button.busy(is_busy).enabled(is_busy || works.is_none())
        };
        let count = self.profiles(cx).len();
        let key = |one, more| if count == 1 { one } else { more };
        let anyway = self.anyway(cx);
        let other = match works {
            Some(Answer::GoOn(to)) if anyway.is_none_or(|(_, route_id)| route_id != to) => works,
            _ => None,
        };
        let is_moved = anyway.is_some_and(|(key, _)| key == "broken.as_it_is");
        let wait = if is_moved {
            "broken.wait_same"
        } else {
            "broken.wait"
        };
        let wait = button("broken-wait", wait, ActionLook::Main, None, Self::wait);
        let replace = button(
            "broken-replace",
            "broken.replace",
            ActionLook::Quiet,
            other,
            Self::pick,
        );
        let stop = button(
            "broken-stop",
            key("broken.stop", "broken.stop_all"),
            ActionLook::Quiet,
            Some(Answer::Stop),
            Self::stop,
        );
        let anyway = anyway.map(|(key, route_id)| {
            // With another address of the same proxy the real one stays hidden.
            let is_bare = route_id == RouteId::DIRECT;
            let look = if is_bare {
                ActionLook::Warning
            } else {
                ActionLook::Quiet
            };
            let answer = Some(Answer::GoOn(route_id));
            let go_on: Press = if is_bare {
                |this, window, cx| this.go_on(RouteId::DIRECT, window, cx)
            } else {
                |this, window, cx| this.go_on(this.route_id, window, cx)
            };
            let button = button("broken-anyway", key, look, answer, go_on);
            let hint = is_bare.then(|| {
                div()
                    .text_role(TextRole::Small)
                    .text_color(tokens(cx).text.tertiary)
                    .text_center()
                    .child(i18n::text("broken.direct_hint", cx))
            });
            let button = if is_bare {
                button.icon(Icon::Alert)
            } else {
                button
            };
            div()
                .flex()
                .flex_col()
                .gap(metrics::GAP)
                .child(div().flex().child(button))
                .children(hint)
        });
        let this = entity.clone();
        let quiet = CheckRow::new(
            "broken-quiet",
            i18n::text(key("broken.quiet", "broken.quiet_all"), cx),
            self.is_quiet,
            move |is_quiet, _, cx| {
                this.update(cx, |this, cx| {
                    this.is_quiet = is_quiet;
                    cx.notify();
                });
            },
        );
        div()
            .flex()
            .flex_col()
            .gap(metrics::GAP)
            .child(quiet)
            .child(div().flex().child(wait))
            .child(div().flex().gap(metrics::GAP).child(replace).child(stop))
            .children(anyway)
    }

    /// The proxy the window is about, with its flag.
    fn proxy(&self, cx: &App) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_role(TextRole::Small)
            .text_color(tokens(cx).text.tertiary)
            .children(proxies::flag(self.route_id, cx))
            .child(div().truncate().child(words::name(self.route_id, cx)))
            .into_any_element()
    }
}

impl Render for Broken {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.step == Step::Picks && !window.has_active_dialog(cx) {
            // The list is closed again, whatever was chosen in it.
            let this = cx.entity();
            window.defer(cx, move |window, cx| {
                if window.has_active_dialog(cx) {
                    return;
                }
                this.update(cx, |this, cx| {
                    if this.step == Step::Picks {
                        this.step = Step::Asks { problem: None };
                    }
                    this.follow(window, cx);
                });
            });
        }
        let t = tokens(cx);
        let this = cx.entity();
        let close = i18n::text("broken.wait", cx);
        let close = IconButton::new("broken-close", Icon::Close, close, move |window, cx| {
            this.update(cx, |this, cx| this.wait(window, cx));
        });
        let title = i18n::text("broken.title", cx);
        let head = div()
            .flex()
            .items_center()
            .gap(px(14.))
            .child(Tile::new(Icon::Alert, Tone::Peach).full(true))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_role(TextRole::Heading).child(title))
                    .child(self.proxy(cx)),
            )
            .child(close);
        let problem = match &self.step {
            Step::Asks { problem } => problem.clone(),
            _ => None,
        };
        let contents = div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(18.))
            .p(metrics::WINDOW_SPACE)
            .children((self.step != Step::Picks).then(fit_window))
            .child(head)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .children(self.why(cx).map(|why| {
                        let why = card::words(why, cx).text_color(t.text.primary);
                        why.line_clamp(3)
                    }))
                    .child(card::words(self.means(cx), cx).line_clamp(4)),
            )
            .children(problem.map(|text| card::alert(text, cx)))
            .child(self.buttons(cx));
        drags_window(div())
            .size_full()
            .bg(t.bg.island)
            .text_color(t.text.primary)
            .child(contents)
    }
}

/// Makes the window as high as what it stands in.
fn fit_window() -> impl IntoElement {
    let measure = |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
        let height = bounds.size.height.ceil();
        // The system keeps whole pixels of the screen, which are not those of the window.
        if (window.viewport_size().height - height).abs() >= px(1.) {
            window.defer(cx, move |window, _| {
                window.resize(size(px(SIZE.0), height));
            });
        }
    };
    canvas(measure, |_, (), _, _| {}).absolute().inset_0()
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

    use gpui_kit::component::Root;
    use gpui_kit::{Entity, TestAppContext, VisualTestContext};
    use hp_domain::route::NetProblem;
    use hp_domain::session::Session;

    use super::*;
    use crate::ui::testing::Page;

    impl Page {
        /// These profiles are open, and the proxies of theirs have broken off at these moments.
        fn break_off(&mut self, cuts: &[(ProfileId, RouteId, i64)]) {
            self.take(cuts.iter().map(Self::broken_off).collect());
        }

        fn broken_off(&(profile_id, route_id, since): &(ProfileId, RouteId, i64)) -> Session {
            Session {
                profile_id,
                state: SessionState::Running { since: 0 },
                network: None,
                cut: Some(Cut {
                    since,
                    route_id,
                    why: CutReason::Proxy {
                        hop: 0,
                        problem: NetProblem::ServerSilent,
                    },
                }),
                new_address: None,
                route_id: None,
                hold: None,
            }
        }

        fn take(&mut self, sessions: Vec<Session>) {
            self.window.update(|_, cx| {
                let profiles = Ui::global(cx).profiles.clone();
                profiles.update(cx, |profiles, cx| profiles.take_sessions(sessions, cx));
            });
            self.settle();
        }

        fn small(&mut self) -> Option<(VisualTestContext, Entity<Broken>)> {
            let window = *self.window.windows().get(1)?;
            let mut small = VisualTestContext::from_window(window, &self.window);
            let broken = small.update(|window, cx| {
                let view = Root::read(window, cx).view().clone();
                view.downcast::<Broken>().unwrap()
            });
            Some((small, broken))
        }
    }

    #[gpui_kit::test]
    fn closed_by_the_system_it_comes_again_for_the_next_one(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        let (id, route) = (page.create("Shop", 1)[0].id, RouteId::new());
        page.break_off(&[(id, route, 1)]);
        let (mut small, _) = page.small().unwrap();
        assert!(small.simulate_close());
        small.update(|window, _| window.remove_window());
        page.settle();
        assert!(page.small().is_none());
        page.break_off(&[(id, route, 1)]);
        assert!(page.small().is_none(), "this one was put off");
        page.break_off(&[]);
        page.break_off(&[(id, route, 2)]);
        assert!(page.small().is_some());
    }

    #[gpui_kit::test]
    fn told_to_be_quiet_it_waits_until_the_profile_closes(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        let ids: Vec<_> = page.create("Shop", 2).iter().map(|card| card.id).collect();
        let (route, other) = (RouteId::new(), RouteId::new());
        page.break_off(&[(ids[0], route, 1)]);
        let leave = |page: &mut Page, is_quiet: bool| {
            let (mut small, broken) = page.small().unwrap();
            small.update(|window, cx| {
                broken.update(cx, |broken, cx| {
                    broken.is_quiet = is_quiet;
                    broken.wait(window, cx);
                });
            });
            page.settle();
        };
        leave(&mut page, true);
        page.break_off(&[(ids[0], route, 2)]);
        assert!(page.small().is_none(), "it breaks off again and again");
        // The others are not meant.
        page.break_off(&[(ids[0], route, 2), (ids[1], other, 3)]);
        let (mut small, broken) = page.small().unwrap();
        small.update(|_, cx| assert_eq!(broken.read(cx).route_id, other));
        leave(&mut page, false);

        // The person asks for it themselves, and changes their mind.
        page.window.update(|_, cx| show(cx));
        page.settle();
        let (mut small, broken) = page.small().unwrap();
        small.update(|_, cx| {
            assert_eq!(broken.read(cx).route_id, route);
            assert!(broken.read(cx).is_quiet);
        });
        leave(&mut page, true);
        page.take(Vec::new());
        page.break_off(&[(ids[0], route, 4)]);
        assert!(page.small().is_some(), "it was closed since");
    }

    #[gpui_kit::test]
    fn a_pressed_button_shows_its_work_until_the_browser_begins_to_close(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        let (id, route) = (page.create("Shop", 1)[0].id, RouteId::new());
        page.break_off(&[(id, route, 1)]);
        let (mut small, broken) = page.small().unwrap();
        small.update(|_, cx| broken.update(cx, |it, cx| it.pretend_work(Answer::Stop, cx)));
        page.break_off(&[(id, route, 1)]);
        small.update(|_, cx| assert!(broken.read(cx).at_work() == Some(Answer::Stop)));
        let mut session = Page::broken_off(&(id, route, 1));
        session.state = SessionState::Closing { stuck: false };
        page.take(vec![session]);
        assert!(page.small().is_none());
    }

    impl Broken {
        /// Without the core, which has no such profiles open.
        fn pretend_work(&mut self, answer: Answer, cx: &App) {
            let cuts = self.cuts(cx);
            self.step = Step::Works { answer, cuts };
        }
    }

    #[gpui_kit::test]
    fn a_profile_that_is_cut_later_is_asked_about(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        let ids: Vec<_> = page.create("Shop", 2).iter().map(|card| card.id).collect();
        let (route, other) = (RouteId::new(), RouteId::new());
        page.break_off(&[(ids[0], route, 1)]);
        let (mut small, broken) = page.small().unwrap();
        let answer = Answer::GoOn(other);
        small.update(|_, cx| broken.update(cx, |it, cx| it.pretend_work(answer, cx)));
        page.break_off(&[(ids[0], route, 1), (ids[1], route, 2)]);
        small.update(|_, cx| assert!(broken.read(cx).at_work() == Some(answer)));
        // The first one opens again through the other proxy.
        page.break_off(&[(ids[1], route, 2)]);
        small.update(|_, cx| {
            assert!(broken.read(cx).step == Step::Asks { problem: None });
        });
    }

    #[gpui_kit::test]
    fn a_pasted_proxy_is_tried_with_the_main_window_closed(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        let (id, route) = (page.create("Shop", 1)[0].id, RouteId::new());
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

    /// The first proxy is back before the new one is saved, and the window asks about the next way.
    #[gpui_kit::test]
    fn a_pasted_proxy_is_only_for_the_profiles_it_was_meant_for(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        let ids: Vec<_> = page.create("Shop", 2).iter().map(|card| card.id).collect();
        let (route, other) = (RouteId::new(), RouteId::new());
        page.break_off(&[(ids[0], route, 1)]);
        let (mut small, broken) = page.small().unwrap();
        small.update(|window, cx| broken.update(cx, |broken, cx| broken.pick(window, cx)));
        page.settle();
        page.break_off(&[(ids[1], other, 2)]);
        small.simulate_input("socks5://alice:s3cret@198.51.100.4:1080");
        page.settle();
        small.simulate_keystrokes("enter");
        page.settle();
        small.update(|_, cx| {
            let broken = broken.read(cx);
            assert_eq!(broken.route_id, other);
            assert!(broken.step == Step::Asks { problem: None });
        });
    }

    #[gpui_kit::test]
    fn a_refusal_that_comes_too_late_says_nothing_of_the_next_question(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        let ids: Vec<_> = page.create("Shop", 2).iter().map(|card| card.id).collect();
        let (route, unknown) = (RouteId::new(), RouteId::new());
        page.break_off(&[(ids[0], route, 1)]);
        let (mut small, broken) = page.small().unwrap();
        small.update(|window, cx| broken.update(cx, |it, cx| it.go_on(unknown, window, cx)));
        page.break_off(&[(ids[1], route, 2)]);
        small.update(|_, cx| {
            assert!(broken.read(cx).step == Step::Asks { problem: None });
        });
    }

    #[gpui_kit::test]
    fn everything_it_says_fits_into_it(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        let name = "Shop ".repeat(18);
        let cards = page.create(&name, 3);
        let route = RouteId::new();
        let cuts: Vec<_> = cards.iter().map(|card| (card.id, route, 1)).collect();
        page.break_off(&cuts);
        let (mut small, broken) = page.small().unwrap();
        // Below the last button there is only its hint, however much is said above it.
        let below = [None, Some("Этот прокси тоже не работает. ".repeat(4))].map(|problem| {
            small.update(|_, cx| {
                broken.update(cx, |broken, cx| {
                    let problem = problem.map(Into::into);
                    broken.step = Step::Asks { problem };
                    cx.notify();
                });
            });
            small.run_until_parked();
            let height = small.update(|window, _| window.bounds().size.height);
            height - small.debug_bounds("broken-anyway").unwrap().bottom()
        });
        assert!(below[0] >= metrics::GAP + px(20.) + metrics::WINDOW_SPACE);
        assert_eq!(below[0], below[1]);
    }

    #[gpui_kit::test]
    fn what_is_chosen_for_one_proxy_never_goes_to_the_profiles_of_another(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        let ids: Vec<_> = page.create("Shop", 2).iter().map(|card| card.id).collect();
        let (one, other) = (RouteId::new(), RouteId::new());
        page.break_off(&[(ids[0], one, 1), (ids[1], other, 2)]);
        let (mut small, broken) = page.small().unwrap();
        let about = |small: &mut VisualTestContext| small.update(|_, cx| broken.read(cx).route_id);
        assert_eq!(about(&mut small), one);
        small.update(|window, cx| broken.update(cx, |broken, cx| broken.pick(window, cx)));
        page.settle();
        // The first one is back while the person is choosing.
        page.break_off(&[(ids[1], other, 2)]);
        assert_eq!(about(&mut small), one);
        small.update(|window, cx| {
            broken.update(cx, |broken, cx| broken.go_on(RouteId::DIRECT, window, cx));
            assert!(
                broken.read(cx).step == Step::Picks,
                "there is nobody to try it for"
            );
            window.close_dialog(cx);
        });
        page.settle();
        assert_eq!(about(&mut small), other);
    }
}
