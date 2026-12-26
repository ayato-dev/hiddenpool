//! The small window over everything that tells of a proxy that has broken off (03 §9): nothing
//! goes out of its profiles any more, and the person says how to go on. It comes by itself, as
//! nothing else here does: whoever works in a browser does not look at the list of profiles.

use std::collections::HashSet;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Bounds, Context, Global, IntoElement,
    ParentElement as _, Pixels, Render, SharedString, Styled as _, Subscription, Window,
    WindowBounds, WindowKind, WindowOptions, canvas, div, px, size,
};
use hp_domain::command::sessions::{ProfileReroute, ProfileStop};
use hp_domain::session::{Cut, CutReason};
use hp_domain::{ProfileId, RouteId};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::icon_button::IconButton;
use hp_ui::components::tile::Tile;
use hp_ui::components::window_bar::{self, drags_window};
use hp_ui::{Icon, TextRole, TextStyled as _, Tone, metrics, tokens};

use super::{entries, send};
use crate::ui::proxies::{self, pick, words};
use crate::ui::sounds::{self, Sound};
use crate::ui::{Ui, card, i18n, window};

/// Of the question, which then becomes as high as what it says, and with the list of proxies in it.
pub const SIZE: (f32, f32) = (460., 370.);
pub const SIZE_OF_LIST: (f32, f32) = (680., 720.);
/// Names told before "and more".
const NAMES: usize = 3;

#[derive(Default)]
struct Alarm {
    is_opening: bool,
    window: Option<AnyWindowHandle>,
    /// The person has closed the window on these. The list of profiles still tells of them.
    put_off: HashSet<(ProfileId, i64)>,
}

impl Global for Alarm {}

/// Watches the profiles from the start of the program to its end.
pub fn init(cx: &mut App) {
    cx.set_global(Alarm::default());
    let profiles = Ui::global(cx).profiles.clone();
    cx.observe(&profiles, |_, cx| look(cx)).detach();
}

/// Brings the window back, even if the person has closed it before.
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
    look(cx);
}

/// The first broken way nobody has put off.
fn waiting(cx: &App) -> Option<RouteId> {
    let put_off = &cx.global::<Alarm>().put_off;
    let cuts = entries::lists(cx).cuts.iter();
    let mut cuts: Vec<&Cut> = cuts
        .filter(|(id, cut)| !put_off.contains(&(**id, cut.since)))
        .map(|(_, cut)| cut)
        .collect();
    cuts.sort_by_key(|cut| cut.since);
    cuts.first().map(|cut| cut.route_id)
}

fn look(cx: &mut App) {
    let alarm = cx.global::<Alarm>();
    if alarm.is_opening || alarm.window.is_some() {
        // The window itself sees what has changed.
        return;
    }
    let Some(route_id) = waiting(cx) else { return };
    cx.global_mut::<Alarm>().is_opening = true;
    sounds::play(Sound::Failed, cx);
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

/// What the window tells about one way.
pub struct Broken {
    route_id: RouteId,
    /// The list of proxies is open, and the window is as large as it needs.
    is_picking: bool,
    /// The new way is being looked at.
    is_trying: bool,
    problem: Option<SharedString>,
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
            let has_next = this.update(cx, |this, cx| {
                this.keep_quiet(cx);
                this.turn_to_the_next(cx)
            });
            !has_next.unwrap_or_default()
        });
        Self {
            route_id,
            is_picking: false,
            is_trying: false,
            problem: None,
            _changes: Some(changes),
        }
    }

    /// For pictures.
    #[cfg(feature = "test-support")]
    pub fn pretend(route_id: RouteId) -> Self {
        Self {
            route_id,
            is_picking: false,
            is_trying: false,
            problem: None,
            _changes: None,
        }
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

    fn ids(&self, cx: &App) -> Vec<ProfileId> {
        self.profiles(cx).into_iter().map(|(id, _)| id).collect()
    }

    /// Turns to the next way when nothing is left to say about this one. What the person is choosing
    /// or trying is for this way, so it waits for the end of that.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_at_work = self.is_picking || self.is_trying;
        if !is_at_work && self.profiles(cx).is_empty() && !self.turn_to_the_next(cx) {
            window.remove_window();
        }
        cx.notify();
    }

    /// Answers whether there is one. Without it the window has to go.
    fn turn_to_the_next(&mut self, cx: &mut Context<Self>) -> bool {
        let next = waiting(cx);
        match next {
            Some(route_id) => {
                self.route_id = route_id;
                self.problem = None;
            }
            None => cx.global_mut::<Alarm>().window = None,
        }
        next.is_some()
    }

    /// Nothing more is said about the present cuts of this way.
    fn keep_quiet(&self, cx: &mut Context<Self>) {
        let cuts = self.profiles(cx).into_iter();
        let put_off = cuts.map(|(id, cut)| (id, cut.since));
        cx.global_mut::<Alarm>().put_off.extend(put_off);
    }

    /// Later. The network of the profiles stays shut.
    pub(super) fn put_off(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_quiet(cx);
        if !self.turn_to_the_next(cx) {
            window.remove_window();
        }
    }

    fn pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_picking = true;
        self.problem = None;
        window.resize(size(px(SIZE_OF_LIST.0), px(SIZE_OF_LIST.1)));
        window.activate_window();
        let (this, broken) = (cx.entity(), self.route_id);
        let take = move |routes: Vec<RouteId>, window: &mut Window, cx: &mut App| {
            if let Some(route_id) = routes.first() {
                this.update(cx, |this, cx| this.go_on(*route_id, window, cx));
            }
        };
        window.defer(cx, move |window, cx| {
            pick::open_instead_of(broken, take, window, cx);
        });
        cx.notify();
    }

    /// The browsers open again with their pages. Without a proxy only until they close: the
    /// profiles keep the one they have.
    fn go_on(&mut self, route_id: RouteId, window: &mut Window, cx: &mut Context<Self>) {
        let profile_ids = self.ids(cx);
        // It may have come back while the person was choosing.
        if profile_ids.is_empty() {
            return;
        }
        self.is_trying = true;
        self.problem = None;
        cx.notify();
        let request = ProfileReroute {
            profile_ids,
            route_id,
            only_now: route_id == RouteId::DIRECT,
        };
        let answer = Ui::global(cx).core.call(request);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_trying = false;
                // A way that works closes the profiles, and this window goes with them.
                this.problem = answer.err().map(|error| window::explain(&error, cx));
                this.follow(window, cx);
            });
        })
        .detach();
    }

    fn stop(&self, cx: &mut Context<Self>) {
        let request = ProfileStop {
            profile_ids: self.ids(cx),
            force: false,
        };
        send(request, cx, |_, _, _| {});
    }

    /// What has happened, in one sentence, and to whom.
    fn words(&self, cx: &App) -> (SharedString, SharedString) {
        let cuts = self.profiles(cx);
        let is_straight = self.route_id == RouteId::DIRECT;
        let (title, why) = match cuts.first().map(|(_, cut)| &cut.why) {
            Some(CutReason::Moved { place }) => {
                let title = if is_straight { "own_moved" } else { "moved" };
                let country = place.as_ref();
                let country = country.map(|place| words::country(&place.country, cx));
                let why = match country {
                    Some(country) => {
                        i18n::text_with("broken.seen_from", "country", &country, cx).to_string()
                    }
                    None => i18n::text("broken.seen_elsewhere", cx).to_string(),
                };
                (title, why)
            }
            Some(CutReason::Proxy { problem, .. }) => {
                ("title", words::net_problem(*problem, cx).to_string())
            }
            None => ("title", String::new()),
        };
        let title = i18n::text(&format!("broken.{title}"), cx);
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
        (title, format!("{why} {shut}").into())
    }

    fn buttons(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let button =
            |id, key: &str, look, press: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                let this = this.clone();
                let label = i18n::text(key, cx);
                let press = move |window: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| press(this, window, cx));
                };
                div()
                    .flex()
                    .child(Action::new(id, label, look, press).wide())
            };
        let replace = button(
            "broken-replace",
            "broken.replace",
            ActionLook::Main,
            Self::pick,
        );
        let stop = button(
            "broken-stop",
            "broken.stop",
            ActionLook::Quiet,
            |this, _, cx| this.stop(cx),
        );
        // Without a proxy to begin with there is none to go on without.
        let direct = if self.route_id == RouteId::DIRECT {
            "broken.as_it_is"
        } else {
            "broken.direct"
        };
        let entity = cx.entity();
        let direct = Action::new(
            "broken-direct",
            i18n::text(direct, cx),
            ActionLook::Warning,
            move |window, cx| {
                entity.update(cx, |this, cx| this.go_on(RouteId::DIRECT, window, cx));
            },
        );
        div()
            .flex()
            .flex_col()
            .gap(metrics::GAP)
            .child(replace)
            .child(stop)
            .child(div().flex().child(direct.icon(Icon::Alert).wide()))
            .child(
                div()
                    .text_role(TextRole::Small)
                    .text_color(tokens(cx).text.tertiary)
                    .text_center()
                    .child(i18n::text("broken.direct_hint", cx)),
            )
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
        if self.is_picking && !window.has_active_dialog(cx) {
            // The list is closed again, whatever was chosen in it.
            let this = cx.entity();
            window.defer(cx, move |window, cx| {
                if window.has_active_dialog(cx) {
                    return;
                }
                this.update(cx, |this, cx| {
                    this.is_picking = false;
                    this.follow(window, cx);
                });
            });
        }
        let t = tokens(cx);
        let (title, text) = self.words(cx);
        let this = cx.entity();
        let later = i18n::text("broken.later", cx);
        let later = IconButton::new("broken-later", Icon::Close, later, move |window, cx| {
            this.update(cx, |this, cx| this.put_off(window, cx));
        });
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
            .child(later);
        let below = if self.is_trying {
            card::note(i18n::text("broken.trying", cx), cx).into_any_element()
        } else {
            self.buttons(cx).into_any_element()
        };
        let contents = div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(18.))
            .p(metrics::WINDOW_SPACE)
            .children((!self.is_picking).then(fit_window))
            .child(head)
            .child(card::words(text, cx).line_clamp(4))
            .children(self.problem.clone().map(|text| card::alert(text, cx)))
            .child(below);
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
    use hp_domain::session::{Session, SessionState};

    use super::*;
    use crate::ui::testing::Page;

    impl Page {
        /// These profiles are open, and the proxies of theirs have broken off at these moments.
        fn break_off(&mut self, cuts: &[(ProfileId, RouteId, i64)]) {
            let why = CutReason::Proxy {
                hop: 0,
                problem: NetProblem::ServerSilent,
            };
            let session = |&(profile_id, route_id, since)| Session {
                profile_id,
                state: SessionState::Running { since: 0 },
                network: None,
                cut: Some(Cut {
                    since,
                    route_id,
                    why: why.clone(),
                }),
                other_way: None,
                hold: None,
            };
            let sessions = cuts.iter().map(session).collect();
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
                    broken.problem = problem.map(Into::into);
                    cx.notify();
                });
            });
            small.run_until_parked();
            let height = small.update(|window, _| window.bounds().size.height);
            height - small.debug_bounds("broken-direct").unwrap().bottom()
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
            assert!(!broken.read(cx).is_trying, "there is nobody to try it for");
            window.close_dialog(cx);
        });
        page.settle();
        assert_eq!(about(&mut small), other);
    }
}
