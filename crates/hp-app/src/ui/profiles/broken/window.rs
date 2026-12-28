//! The window itself, whatever it tells of: its layout, its buttons, the list of proxies in it, and
//! how the answers of the person are carried out.

#[cfg(all(test, feature = "test-support"))]
mod tests;

use std::time::{Duration, Instant};

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    App, Bounds, Context, IntoElement, ParentElement as _, Pixels, Render, SharedString, Size,
    Styled as _, Window, canvas, div, px, size,
};
use hp_domain::command::sessions::{ProfileReroute, ProfileStop};
use hp_domain::error::CommandError;
#[cfg(feature = "test-support")]
use hp_domain::error::ErrorCode;
use hp_domain::{ProfileId, RouteId};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::check::CheckRow;
use hp_ui::components::icon_button::IconButton;
use hp_ui::components::tile::Tile;
use hp_ui::components::window_bar::drags_window;
use hp_ui::{Icon, TextRole, TextStyled as _, Tone, metrics, tokens};

use super::changed::{Changed, Scope};
use super::stopped::{self, Stopped};
use super::{Taken, come_to_nothing, dismiss};
use crate::ui::core_link::CoreLink;
use crate::ui::profiles::entries;
use crate::ui::proxies::{self, pick, words};
use crate::ui::sounds::{self, Sound};
use crate::ui::window::explain;
use crate::ui::{Ui, card, i18n};

/// Of the question, which then becomes as high as what it says, and with the list of proxies in it.
pub const SIZE: (f32, f32) = (460., 410.);
const SIZE_OF_LIST: (f32, f32) = (680., 720.);
/// Names told before "and more", and how much of each: so many are never cut off by the window.
const NAMES: usize = 3;
const NAME_CHARS: usize = 24;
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
    /// The same, even if their proxy hides nothing any more.
    Anyway,
    /// They open again and go without a proxy until they close.
    Bare,
    /// They open again and go through this proxy from now on.
    Through(RouteId),
    Stop,
}

impl Answer {
    /// Whether sites see the address of this computer then, or may see it.
    pub fn shows_computer(self) -> bool {
        matches!(self, Self::Bare | Self::Anyway)
    }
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
    /// What has happened, and what helps.
    pub facts: Vec<SharedString>,
    pub whom: SharedString,
    /// In rows. The first of them leads out of the window with everything as it is.
    pub offers: Vec<Vec<Offer>>,
    pub tick: SharedString,
    pub is_ticked: bool,
}

/// An answer that is being carried out, and the profiles it was given for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Work {
    pub answer: Answer,
    pub ids: Vec<ProfileId>,
}

/// What the person is at.
#[derive(Debug, PartialEq)]
enum Step {
    /// The question and its buttons. `problem`: why the last answer came to nothing.
    Asks {
        problem: Option<SharedString>,
    },
    /// The list of proxies is open, and the window is as large as it needs.
    Picks,
    Works(Work),
}

/// What a press answers: for whom, with which words, and below what trouble.
#[derive(Debug, Default, PartialEq)]
struct Face {
    ids: Vec<ProfileId>,
    buttons: Vec<&'static str>,
    problem: Option<SharedString>,
}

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
    let names = names.take(NAMES).map(|card| short(card.name.as_str()));
    let names: Vec<String> = names.collect();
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

/// The beginning of a long name.
fn short(name: &str) -> String {
    if name.chars().count() <= NAME_CHARS {
        return name.to_owned();
    }
    let start: String = name.chars().take(NAME_CHARS - 1).collect();
    format!("{}…", start.trim_end())
}

/// Why nothing has come of the answer. The window is about one proxy, and what does not work may be
/// another.
pub fn refusal(answer: Answer, error: &CommandError, cx: &App) -> SharedString {
    let reason = error.message.args.get("reason");
    let reason = reason.map_or("", String::as_str);
    match (answer, reason) {
        (Answer::Restart | Answer::Anyway, "way_broken") => {
            i18n::text("broken.refused.restart", cx)
        }
        (Answer::Through(route_id), "way_broken" | "way_bare" | "way_unsure") => {
            let name = words::name(route_id, cx);
            i18n::text_with(&format!("broken.refused.{reason}"), "name", &name, cx)
        }
        _ => explain(error, cx),
    }
}

/// What is being done, when so many browsers open again for that.
fn reopening(answer: Answer, browsers: usize, cx: &App) -> Option<SharedString> {
    let is_one = browsers == 1;
    let key = match answer {
        Answer::Restart | Answer::Anyway | Answer::Through(_) if is_one => "broken.trying",
        Answer::Restart | Answer::Anyway | Answer::Through(_) => "broken.trying_all",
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

    /// It is about to come to the screen.
    pub(super) fn appear(&mut self) {
        self.face_since = None;
    }

    /// Whom an answer is for.
    fn ids(&self, cx: &App) -> Vec<ProfileId> {
        match &self.topic {
            Topic::Stopped(stopped) => stopped.ids(cx),
            Topic::Changed(changed) => changed.ids(self.work(), cx),
        }
    }

    fn work(&self) -> Option<&Work> {
        match &self.step {
            Step::Works(work) => Some(work),
            _ => None,
        }
    }

    fn problem(&self) -> Option<&SharedString> {
        match &self.step {
            Step::Asks { problem } => problem.as_ref(),
            _ => None,
        }
    }

    fn says(&self, cx: &App) -> Says {
        let mut says = match &self.topic {
            Topic::Stopped(stopped) => stopped.says(cx),
            Topic::Changed(changed) => changed.says(self.work(), cx),
        };
        let work = self.work();
        if let Some(doing) = work.and_then(|work| reopening(work.answer, says.profiles, cx)) {
            // It stands in the place of what is being repaired, so that the buttons keep theirs.
            says.facts.pop();
            says.facts.push(doing);
        }
        says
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
            if matches!(self.topic, Topic::Changed(_)) {
                sounds::play(Sound::Failed, cx);
            }
            self.turn_to(route_id, cx);
        } else if left.is_empty() {
            let this = cx.entity();
            cx.defer(move |cx| dismiss(&this, cx));
            return;
        } else if let Some(Work { ids, .. }) = self.work()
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

    fn turn_to(&mut self, route_id: RouteId, cx: &App) {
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

    /// Notes when a press would answer something else than a moment ago.
    fn show_face(&mut self, cx: &App) {
        let offers = self.says(cx).offers;
        let face = Face {
            ids: self.ids(cx),
            buttons: offers.iter().flatten().map(|offer| offer.label).collect(),
            problem: self.problem().cloned(),
        };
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
        window.resize(size_of_list(window, cx));
        window.activate_window();
        let this = cx.entity();
        let take = move |routes: Vec<RouteId>, _: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                // While a new proxy is saved, the window may have turned to another one.
                if let Some(route_id) = routes.first()
                    && this.says(cx).route_ids.first() == Some(&present)
                {
                    this.answer(Answer::Through(*route_id), cx);
                }
            });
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
        let Taken {
            by_way,
            wishes,
            said,
        } = match &mut self.topic {
            Topic::Stopped(stopped) => stopped.take_answer(cx),
            Topic::Changed(changed) => changed.take_answer(cx),
        };
        let this = cx.entity();
        if answer == Answer::Leave && wishes.is_empty() {
            cx.defer(move |cx| dismiss(&this, cx));
            return;
        }
        let work = Work { answer, ids };
        self.step = Step::Works(work.clone());
        cx.notify();
        let core = Ui::global(cx).core.clone();
        cx.spawn(async move |_, cx| {
            let done = async {
                for wish in wishes {
                    wish.save(&core).await?;
                }
                carry_out(answer, by_way, &core).await
            };
            let done = done.await;
            cx.update(|cx| match done {
                Ok(()) if answer == Answer::Leave => {
                    if this.read(cx).work() == Some(&work) {
                        dismiss(&this, cx);
                    }
                }
                Ok(()) => {}
                Err(error) => come_to_nothing(&this, &work, &said, &error, cx),
            });
        })
        .detach();
    }

    /// Nothing has come of this answer. `false`: the window asks about something else by now.
    pub(super) fn fail(
        &mut self,
        work: &Work,
        problem: SharedString,
        cx: &mut Context<Self>,
    ) -> bool {
        let is_at_it = self.work() == Some(work);
        if is_at_it {
            self.step = Step::Asks {
                problem: Some(problem),
            };
            cx.notify();
        }
        is_at_it
    }

    /// Whether it says why an answer came to nothing, and there is still somebody to answer for.
    pub(super) fn asks_again(&self, cx: &App) -> bool {
        self.problem().is_some() && !self.ids(cx).is_empty()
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
        if self.work().is_none()
            && let Topic::Changed(changed) = &mut self.topic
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
            allow_bare: answer == Answer::Anyway,
        })
    };
    let all = |by_way: Vec<(RouteId, Vec<ProfileId>)>| {
        let ids = by_way.into_iter().flat_map(|(_, ids)| ids);
        ids.collect::<Vec<_>>()
    };
    let work = match answer {
        Answer::Leave => return Ok(()),
        // The profiles keep the proxies they have, whichever way they go now.
        Answer::Restart | Answer::Anyway => {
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
        let whom = div().flex_1().min_w_0();
        let whom = whom.child(title.child(says.title.clone()));
        let sign = drags_window(div()).flex().flex_1().min_w_0().items_center();
        let sign = sign.gap(px(14.)).child(Tile::new(icon, tone).full(true));
        div()
            .flex()
            .items_center()
            .gap(px(14.))
            .child(sign.child(whom.child(Self::whose(says, cx))))
            .child(close)
    }

    /// A paragraph for each thing, so that every one of them is found at a glance.
    fn texts(says: &Says, cx: &App) -> impl IntoElement + use<> {
        let ink = tokens(cx).text.primary;
        let facts = says.facts.iter();
        let facts = facts.map(|fact| card::words(fact.clone(), cx).text_color(ink));
        let whom = card::words(says.whom.clone(), cx);
        let texts = facts.chain([whom]).map(|text| text.line_clamp(4));
        let texts: Vec<_> = texts.collect();
        let texts = drags_window(div()).children(texts);
        texts.flex().flex_col().gap(metrics::GAP)
    }

    fn button(&self, offer: Offer, cx: &mut Context<Self>) -> Action {
        let work = self.work();
        let is_busy = work.is_some_and(|work| offer.press.has_begun(work.answer));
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

    fn buttons(&self, says: &Says, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut all = div().flex().flex_col().gap(metrics::GAP);
        for row in &says.offers {
            let buttons = row.iter().map(|offer| self.button(*offer, cx));
            let buttons: Vec<_> = buttons.collect();
            all = all.child(div().flex().gap(metrics::GAP).children(buttons));
        }
        let hint = says
            .offers
            .iter()
            .flatten()
            .find_map(|offer| match offer.press {
                Press::Answer(Answer::Bare) => Some("broken.direct_hint"),
                Press::Answer(Answer::Anyway) => Some("broken.unsure_hint"),
                _ => None,
            });
        all.children(hint.map(|hint| {
            div()
                .text_role(TextRole::Small)
                .text_color(tokens(cx).text.tertiary)
                .text_center()
                .child(i18n::text(hint, cx))
        }))
    }

    fn silence(&self, says: &Says, cx: &mut Context<Self>) -> CheckRow {
        let this = cx.entity();
        let choose = move |scope, cx: &mut App| {
            this.update(cx, |this, cx| this.ignore_for(scope, cx));
        };
        let scopes = match &self.topic {
            Topic::Changed(changed) => changed.scopes(says, choose, cx),
            Topic::Stopped(_) => None,
        };
        let this = cx.entity();
        CheckRow::new(
            "broken-tick",
            says.tick.clone(),
            says.is_ticked,
            move |is_on, _, cx| this.update(cx, |this, cx| this.tick(is_on, cx)),
        )
        .enabled(self.work().is_none())
        .below(scopes)
    }

    fn question(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let says = self.says(cx);
        let problem = self.problem().cloned();
        div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(18.))
            .p(metrics::WINDOW_SPACE)
            .child(fit_window())
            .child(Self::head(&says, cx))
            .child(Self::texts(&says, cx))
            .children(problem.map(|text| card::alert(text, cx)))
            .child(self.buttons(&says, cx))
            .child(self.silence(&says, cx))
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
        // The list lies on an empty ground: it is not quite as wide as the window.
        let question = (self.step != Step::Picks).then(|| self.question(cx));
        let t = tokens(cx);
        div()
            .size_full()
            .bg(t.bg.island)
            .text_color(t.text.primary)
            .children(question)
    }
}

/// A moment of the window, for pictures.
#[cfg(feature = "test-support")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    Asks,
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
        is_ticked: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let (topic, answer) = match route_ids[..] {
            [route_id] if is_stopped => {
                let cards = Ui::global(cx).proxies.read(cx).cards();
                let other = cards.iter().map(|card| card.id).find(|id| *id != route_id);
                let answer = Answer::Through(other.unwrap_or(route_id));
                (Topic::Stopped(Stopped::new(route_id, cx)), answer)
            }
            _ => (Topic::Changed(Changed::new(route_ids)), Answer::Restart),
        };
        let mut this = Self::new(topic);
        if is_ticked {
            this.tick(true, cx);
        }
        match moment {
            Moment::Asks | Moment::Picks => {}
            Moment::Works => {
                let ids = this.ids(cx);
                this.step = Step::Works(Work { answer, ids });
            }
            Moment::Fails => {
                let reason = [("reason", "way_broken")];
                let error = CommandError::new(ErrorCode::ValidationError, reason);
                let problem = Some(refusal(answer, &error, cx));
                this.step = Step::Asks { problem };
            }
        }
        this
    }

    pub fn pretend_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick(window, cx);
    }
}

/// What the list of proxies needs, as far as the screen goes: an open window keeps its corner, and
/// the list scrolls.
fn size_of_list(window: &Window, cx: &App) -> Size<Pixels> {
    let (width, height) = (px(SIZE_OF_LIST.0), px(SIZE_OF_LIST.1));
    let screen = window.display(cx).map(|display| display.visible_bounds());
    let room = screen.map_or(height, |screen| {
        screen.bottom() - metrics::GAP - window.bounds().top()
    });
    size(width, room.clamp(px(SIZE.1), height))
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
