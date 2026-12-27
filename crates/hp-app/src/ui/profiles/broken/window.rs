//! The window itself, whatever it tells of: its layout, its buttons, the list of proxies in it, and
//! how the answers of the person are carried out.

#[cfg(all(test, feature = "test-support"))]
mod tests;

use std::time::{Duration, Instant};

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    App, Bounds, Context, IntoElement, ParentElement as _, Pixels, Render, SharedString,
    Styled as _, Window, canvas, div, px, size,
};
use hp_domain::command::sessions::{ProfileReroute, ProfileStop};
use hp_domain::error::CommandError;
use hp_domain::{ProfileId, RouteId};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::check::CheckRow;
use hp_ui::components::icon_button::IconButton;
use hp_ui::components::tile::Tile;
use hp_ui::components::window_bar::drags_window;
use hp_ui::{Icon, TextRole, TextStyled as _, Tone, metrics, motion, tokens};

use super::changed::{Changed, Scope};
use super::stopped::{self, Stopped};
use super::{come_to_nothing, dismiss};
use crate::ui::core_link::CoreLink;
use crate::ui::profiles::entries;
use crate::ui::proxies::{self, pick, words};
use crate::ui::sounds::{self, Sound};
use crate::ui::{Ui, card, i18n};

/// Of the question, which then becomes as high as what it says, and with the list of proxies in it.
pub const SIZE: (f32, f32) = (460., 410.);
const SIZE_OF_LIST: (f32, f32) = (680., 720.);
/// Names told before "and more".
const NAMES: usize = 3;
/// The window comes up under the pointer: a press that was meant for something else answers
/// nothing.
const DEAF_FOR: Duration = Duration::from_millis(500);

/// What the window tells of.
pub enum Topic {
    Stopped(Stopped),
    Changed(Changed),
}

/// How the person goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// With everything as it is.
    Leave,
    /// The browsers open again and go the way they have gone.
    Restart,
    /// They open again and go without a proxy until they close.
    Bare,
    /// They open again and go through this proxy from now on.
    Through(RouteId),
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// The list of proxies opens, and one of them is the answer.
    Pick,
    Answer(Answer),
}

impl Press {
    /// Whether what goes on now has been begun with it.
    fn has_begun(self, work: Answer) -> bool {
        match self {
            Self::Pick => matches!(work, Answer::Through(_)),
            Self::Answer(answer) => answer == work,
        }
    }
}

/// A button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offer {
    pub id: &'static str,
    /// The key of its words.
    pub label: &'static str,
    pub look: ActionLook,
    pub press: Press,
}

impl Offer {
    /// Another proxy, or none of these browsers. One proxy for the profiles of several would tie
    /// their accounts together.
    pub fn elsewhere(profiles: usize, proxies: usize) -> Vec<Self> {
        let replace = Self {
            id: "broken-replace",
            label: "broken.replace",
            look: ActionLook::Quiet,
            press: Press::Pick,
        };
        let stop = Self {
            id: "broken-stop",
            label: if profiles == 1 {
                "broken.stop"
            } else {
                "broken.stop_all"
            },
            look: ActionLook::Quiet,
            press: Press::Answer(Answer::Stop),
        };
        let replace = (proxies == 1).then_some(replace);
        replace.into_iter().chain([stop]).collect()
    }
}

/// What stands in the window now.
pub struct Says {
    pub tile: (Icon, Tone),
    pub title: SharedString,
    /// The proxies the window is about, and how many profiles go through them.
    pub route_ids: Vec<RouteId>,
    pub profiles: usize,
    /// What has happened, and what it means for whom.
    pub main: Option<SharedString>,
    pub rest: Option<SharedString>,
    /// In rows. The first of them leads out of the window with everything as it is.
    pub offers: Vec<Vec<Offer>>,
    pub tick: SharedString,
    pub is_ticked: bool,
}

/// What the person is at.
#[derive(Debug, PartialEq)]
enum Step {
    /// The question and its buttons. `problem`: why the last answer came to nothing.
    Asks { problem: Option<SharedString> },
    /// The list of proxies is open, and the window is as large as it needs.
    Picks,
    /// The answer is being carried out.
    Works { answer: Answer, ids: Vec<ProfileId> },
}

/// The proxies and the buttons a person sees.
type Face = (Vec<RouteId>, Vec<&'static str>);

/// The small window.
pub struct Broken {
    topic: Topic,
    step: Step,
    face: Face,
    /// Since when it has this face. `None`: it is not on the screen yet.
    face_since: Option<Instant>,
}

/// In the order of the names of the profiles.
pub fn in_names_order<T>(mut all: Vec<(ProfileId, T)>, cx: &App) -> Vec<(ProfileId, T)> {
    let lists = entries::lists(cx);
    all.sort_by_cached_key(|(id, _)| lists.profile(*id).map(|card| card.name.to_string()));
    all
}

/// The first of the profiles by name, and how many more there are.
pub fn naming(key: &str, ids: &[ProfileId], cx: &App) -> SharedString {
    let lists = entries::lists(cx);
    let names = ids.iter().filter_map(|id| lists.profile(*id));
    let names: Vec<&str> = names.take(NAMES).map(|card| card.name.as_str()).collect();
    let more = ids.len().saturating_sub(names.len());
    let names = names.join(", ");
    if more == 0 {
        return i18n::text_with(key, "names", &names, cx);
    }
    let more = i18n::number(more, cx);
    let values = [("names", &*names), ("more", &*more)];
    let text = i18n::locale(cx).fill(&format!("{key}_more"), &values);
    text.into()
}

/// What is being done about it, when the browsers open again for that.
pub fn reopening(work: Option<Answer>, browsers: usize, cx: &App) -> Option<SharedString> {
    let is_one = browsers == 1;
    let key = match work? {
        Answer::Restart | Answer::Through(_) if is_one => "broken.trying",
        Answer::Restart | Answer::Through(_) => "broken.trying_all",
        Answer::Bare if is_one => "broken.restarting",
        Answer::Bare => "broken.restarting_all",
        Answer::Leave | Answer::Stop => return None,
    };
    Some(i18n::text(key, cx))
}

impl Broken {
    pub(super) fn new(topic: Topic) -> Self {
        Self {
            topic,
            step: Step::Asks { problem: None },
            face: Face::default(),
            face_since: None,
        }
    }

    /// Whom an answer is for.
    fn ids(&self, cx: &App) -> Vec<ProfileId> {
        match &self.topic {
            Topic::Stopped(stopped) => stopped.ids(cx),
            Topic::Changed(changed) => changed.ids(cx),
        }
    }

    /// The answer that is being carried out.
    fn work(&self) -> Option<Answer> {
        match self.step {
            Step::Works { answer, .. } => Some(answer),
            _ => None,
        }
    }

    fn says(&self, cx: &App) -> Says {
        match &self.topic {
            Topic::Stopped(stopped) => stopped.says(self.work(), cx),
            Topic::Changed(changed) => changed.says(self.work(), cx),
        }
    }

    /// Keeps up with the profiles. When nothing is left to say, the window turns to the next broken
    /// way or goes. What the person is choosing is for this one, so everything else waits for the
    /// end of that.
    pub(super) fn follow(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.step == Step::Picks {
            return;
        }
        let left = self.ids(cx);
        let is_asking = matches!(self.step, Step::Asks { .. });
        // Stopped traffic goes before everything else.
        let may_turn = left.is_empty() || is_asking && matches!(self.topic, Topic::Changed(_));
        if may_turn && let Some(route_id) = stopped::waiting(cx) {
            self.turn_to(route_id, cx);
        } else if left.is_empty() {
            let this = cx.entity();
            cx.defer(move |cx| dismiss(&this, cx));
            return;
        } else if let Step::Works { ids, .. } = &self.step
            && !ids.iter().any(|id| left.contains(id))
        {
            // Those that are left were cut later, and nobody has answered for them.
            self.step = Step::Asks { problem: None };
        }
        self.show_face(cx);
        if let Topic::Changed(changed) = &mut self.topic
            && !changed.has_asked
            && changed.needs_restart(cx)
        {
            changed.has_asked = true;
            sounds::play(Sound::Asks, cx);
        }
    }

    fn turn_to(&mut self, route_id: RouteId, cx: &mut Context<Self>) {
        if matches!(self.topic, Topic::Changed(_)) {
            sounds::play(Sound::Failed, cx);
        }
        self.topic = Topic::Stopped(Stopped::new(route_id, cx));
        self.step = Step::Asks { problem: None };
    }

    /// The person asks for it themselves.
    pub(super) fn tell_of_stopped(&mut self, cx: &mut Context<Self>) {
        let is_asking = matches!(self.step, Step::Asks { .. });
        if is_asking
            && matches!(self.topic, Topic::Changed(_))
            && let Some(route_id) = stopped::first(cx, |_, _| true)
        {
            self.turn_to(route_id, cx);
            self.show_face(cx);
            cx.notify();
        }
    }

    /// Notes when other proxies or other buttons have come under the pointer.
    fn show_face(&mut self, cx: &App) {
        let Says {
            route_ids, offers, ..
        } = self.says(cx);
        let buttons = offers.iter().flatten().map(|offer| offer.id).collect();
        let face = (route_ids, buttons);
        if self.face_since.is_none() || self.face != face {
            self.face = face;
            self.face_since = Some(cx.background_executor().now());
        }
    }

    fn is_deaf(&self, cx: &App) -> bool {
        let now = cx.background_executor().now();
        self.face_since.is_none_or(|since| now - since < DEAF_FOR)
    }

    fn press(&mut self, press: Press, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_deaf(cx) {
            return;
        }
        match press {
            Press::Pick => self.pick(window, cx),
            Press::Answer(answer) => self.answer(answer, cx),
        }
    }

    /// The cross, and whatever else closes the window. An answer that is being carried out goes on
    /// without it, and where nobody is left there is nothing to answer.
    pub(super) fn leave(&mut self, cx: &mut Context<Self>) {
        if self.work().is_some() || self.ids(cx).is_empty() {
            let this = cx.entity();
            cx.defer(move |cx| dismiss(&this, cx));
        } else {
            self.answer(Answer::Leave, cx);
        }
    }

    fn pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(present) = self.says(cx).route_ids.first().copied() else {
            return;
        };
        self.step = Step::Picks;
        window.resize(size(px(SIZE_OF_LIST.0), px(SIZE_OF_LIST.1)));
        window.activate_window();
        let this = cx.entity();
        let take = move |routes: Vec<RouteId>, _: &mut Window, cx: &mut App| {
            if let Some(route_id) = routes.first() {
                this.update(cx, |this, cx| this.answer(Answer::Through(*route_id), cx));
            }
        };
        window.defer(cx, move |window, cx| {
            pick::open_instead_of(present, take, window, cx);
        });
        cx.notify();
    }

    /// First what the tick asks for is saved, and then the answer is carried out. The window goes as
    /// soon as the last of the browsers begins to close, or says what is wrong.
    fn answer(&mut self, answer: Answer, cx: &mut Context<Self>) {
        let ids = self.ids(cx);
        // It may have come back while the person was choosing.
        if ids.is_empty() {
            return;
        }
        let (by_way, wish) = match &mut self.topic {
            Topic::Stopped(stopped) => {
                stopped.take_answer(cx);
                (vec![(stopped.route_id, ids.clone())], None)
            }
            Topic::Changed(changed) => (changed.by_way(cx), changed.take_answer(cx)),
        };
        let this = cx.entity();
        if answer == Answer::Leave && wish.is_none() {
            cx.defer(move |cx| dismiss(&this, cx));
            return;
        }
        self.step = Step::Works { answer, ids };
        cx.notify();
        let core = Ui::global(cx).core.clone();
        cx.spawn(async move |_, cx| {
            let work = async {
                if let Some(wish) = wish {
                    wish.save(&core).await?;
                }
                carry_out(answer, by_way, &core).await
            };
            let done = work.await;
            cx.update(|cx| match done {
                Ok(()) if answer == Answer::Leave => dismiss(&this, cx),
                Ok(()) => {}
                Err(error) => come_to_nothing(this, &error, cx),
            });
        })
        .detach();
    }

    /// The answer has come to nothing.
    pub(super) fn fail(&mut self, problem: SharedString, cx: &mut Context<Self>) {
        self.step = Step::Asks {
            problem: Some(problem),
        };
        cx.notify();
    }

    fn tick(&mut self, is_on: bool, cx: &mut Context<Self>) {
        match &mut self.topic {
            Topic::Stopped(stopped) => stopped.is_quiet = is_on,
            // The smallest promise first.
            Topic::Changed(changed) => changed.ignored_for = is_on.then_some(Scope::Session),
        }
        cx.notify();
    }

    fn ignore_for(&mut self, scope: Scope, cx: &mut Context<Self>) {
        if let Topic::Changed(changed) = &mut self.topic
            && !matches!(self.step, Step::Works { .. })
        {
            changed.ignored_for = Some(scope);
            cx.notify();
        }
    }
}

/// Everything is asked for at once, and what is refused for one proxy stops nothing for the others.
async fn carry_out(
    answer: Answer,
    by_way: Vec<(RouteId, Vec<ProfileId>)>,
    core: &CoreLink,
) -> Result<(), CommandError> {
    let reroute = |profile_ids, route_id, only_now| {
        core.call(ProfileReroute {
            profile_ids,
            route_id,
            only_now,
        })
    };
    let all = |by_way: Vec<(RouteId, Vec<ProfileId>)>| {
        let ids = by_way.into_iter().flat_map(|(_, ids)| ids);
        ids.collect::<Vec<_>>()
    };
    let work = match answer {
        Answer::Leave => return Ok(()),
        // The profiles keep the proxies they have, whichever way they go now.
        Answer::Restart => {
            let ways = by_way.into_iter();
            let ways = ways.map(|(route_id, ids)| reroute(ids, route_id, true));
            ways.collect()
        }
        Answer::Bare => vec![reroute(all(by_way), RouteId::DIRECT, true)],
        Answer::Through(route_id) => vec![reroute(all(by_way), route_id, false)],
        Answer::Stop => {
            let request = ProfileStop {
                profile_ids: all(by_way),
                force: false,
            };
            return core.call(request).await.map(|_| ());
        }
    };
    let mut done = Ok(());
    for answer in work {
        done = done.and(answer.await.map(|_| ()));
    }
    done
}

impl Broken {
    /// The proxy the window is about, with its flag, or how many there are.
    fn whose(says: &Says, cx: &App) -> impl IntoElement + use<> {
        let line = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_role(TextRole::Small)
            .text_color(tokens(cx).text.tertiary);
        if let [route_id] = says.route_ids[..] {
            return line
                .children(proxies::flag(route_id, cx))
                .child(div().truncate().child(words::name(route_id, cx)));
        }
        let proxies = i18n::text_counted("proxies.total", says.route_ids.len(), cx);
        let profiles = i18n::text_counted("profiles.total", says.profiles, cx);
        line.child(format!("{proxies}, {profiles}"))
    }

    fn head(says: &Says, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (icon, tone) = says.tile;
        let title = div().truncate().text_role(TextRole::Heading);
        let leaves = says.offers.first().and_then(|row| row.first());
        let name = leaves.map_or_default(|leaves| i18n::text(leaves.label, cx));
        let this = cx.entity();
        let close = IconButton::new("broken-close", Icon::Close, name, move |_, cx| {
            this.update(cx, |this, cx| {
                if !this.is_deaf(cx) {
                    this.leave(cx);
                }
            });
        });
        div()
            .flex()
            .items_center()
            .gap(px(14.))
            .child(Tile::new(icon, tone).full(true))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(title.child(says.title.clone()))
                    .child(Self::whose(says, cx)),
            )
            .child(close)
    }

    fn texts(says: &Says, cx: &App) -> impl IntoElement + use<> {
        let main = says.main.clone().map(|main| {
            let main = card::words(main, cx).text_color(tokens(cx).text.primary);
            main.line_clamp(4)
        });
        let rest = says.rest.clone();
        let rest = rest.map(|rest| card::words(rest, cx).line_clamp(4));
        let texts = div().flex().flex_col().gap(px(6.));
        texts.children(main).children(rest)
    }

    fn button(&self, offer: Offer, cx: &mut Context<Self>) -> Action {
        let work = self.work();
        let is_busy = work.is_some_and(|work| offer.press.has_begun(work));
        let this = cx.entity();
        let label = i18n::text(offer.label, cx);
        let button = Action::new(offer.id, label, offer.look, move |window, cx| {
            this.update(cx, |this, cx| this.press(offer.press, window, cx));
        });
        let button = if offer.look == ActionLook::Warning {
            button.icon(Icon::Alert)
        } else {
            button
        };
        button
            .wide()
            .busy(is_busy)
            .enabled(is_busy || work.is_none())
    }

    fn controls(
        &self,
        says: &Says,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let is_free = self.work().is_none();
        let mut all = div().flex().flex_col().gap(metrics::GAP);
        for row in &says.offers {
            let buttons = row.iter().map(|offer| self.button(*offer, cx));
            let buttons: Vec<_> = buttons.collect();
            all = all.child(div().flex().gap(metrics::GAP).children(buttons));
        }
        let mut offers = says.offers.iter().flatten();
        let hint = offers.any(|offer| offer.look == ActionLook::Warning);
        let hint = hint.then(|| {
            div()
                .text_role(TextRole::Small)
                .text_color(tokens(cx).text.tertiary)
                .text_center()
                .child(i18n::text("broken.direct_hint", cx))
        });
        let this = cx.entity();
        let tick = CheckRow::new(
            "broken-tick",
            says.tick.clone(),
            says.is_ticked,
            move |is_on, _, cx| this.update(cx, |this, cx| this.tick(is_on, cx)),
        );
        let this = cx.entity();
        let choose = move |scope, cx: &mut App| {
            this.update(cx, |this, cx| this.ignore_for(scope, cx));
        };
        let scopes = match &self.topic {
            Topic::Changed(changed) => changed.scopes(says, choose, cx),
            Topic::Stopped(_) => None,
        };
        let scopes = scopes.map(|scopes| {
            let scopes = motion::arrive(div().child(scopes), "broken-scopes", window, cx);
            if is_free { scopes } else { scopes.opacity(0.5) }
        });
        all.children(hint)
            .child(tick.enabled(is_free))
            .children(scopes)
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
                    this.follow(cx);
                });
            });
        }
        let says = self.says(cx);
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
            .child(Self::head(&says, cx))
            .child(Self::texts(&says, cx))
            .children(problem.map(|text| card::alert(text, cx)))
            .child(self.controls(&says, window, cx));
        let t = tokens(cx);
        drags_window(div())
            .size_full()
            .bg(t.bg.island)
            .text_color(t.text.primary)
            .child(contents)
    }
}

/// A moment of the window, for pictures.
#[cfg(feature = "test-support")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    Asks,
    Ticked,
    /// With the list of proxies in it: see [`Broken::pretend_pick`].
    Picks,
    Works,
    Fails,
}

#[cfg(feature = "test-support")]
impl Broken {
    /// The window about these proxies at one of its moments.
    pub fn pretend(
        is_stopped: bool,
        route_ids: Vec<RouteId>,
        moment: Moment,
        cx: &mut Context<Self>,
    ) -> Self {
        let (topic, answer) = match route_ids[..] {
            [route_id] if is_stopped => {
                let answer = Answer::Through(route_id);
                (Topic::Stopped(Stopped::new(route_id, cx)), answer)
            }
            _ => (Topic::Changed(Changed::new(route_ids)), Answer::Restart),
        };
        let mut this = Self::new(topic);
        match moment {
            Moment::Asks | Moment::Picks => {}
            Moment::Ticked => this.tick(true, cx),
            Moment::Works => {
                let ids = this.ids(cx);
                this.step = Step::Works { answer, ids };
            }
            Moment::Fails => this.fail(i18n::text("refusals.way_broken", cx), cx),
        }
        this
    }

    pub fn pretend_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick(window, cx);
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
