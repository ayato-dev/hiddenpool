//! The window about one profile (07 §3.9). Every field is saved when the person leaves it.

use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div, px,
};
use hp_domain::ProfileId;
use hp_domain::command::profiles::{ProfilePatch, ProfileUpdate};
use hp_domain::error::CommandError;
use hp_domain::profile::{LaunchMode, MAX_TAGS, Note, ProfileCard, ProfileKind, ProfileName, Tag};
use hp_domain::session::{Hold, SessionState};
use hp_domain::text::TextProblem;
use hp_ui::components::Callback;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::dot;
use hp_ui::components::fold::Fold;
use hp_ui::components::form::{FieldButton, FormRow, Problem, TextArea, TextField};
use hp_ui::components::icon_button::IconButton;
use hp_ui::components::menu::{Entries, MenuButton, MenuEntry};
use hp_ui::{Glyph, Icon, Portrait, TextRole, TextStyled as _, metrics, motion, tokens};

use super::entries::is;
use super::fingerprint::Fingerprint;
use super::opening::{self, Press};
use super::store::{Changed, ProfilesStore};
use super::{browser, device, entries, explain_text, gate, label_color, password, picture};
use crate::ui::agents::asks;
use crate::ui::extensions;
use crate::ui::proxies::{self, pick};
use crate::ui::section::Section;
use crate::ui::{Ui, card, format, i18n, window};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Name,
    Tags,
    Note,
}

/// The pages of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Main,
    Fingerprint,
}

pub struct Details {
    id: ProfileId,
    page: Page,
    store: Entity<ProfilesStore>,
    name: Entity<InputState>,
    tags: Entity<InputState>,
    note: Entity<TextareaState>,
    fingerprint: Entity<Fingerprint>,
    /// What is seldom looked at is in sight too.
    more: bool,
    /// The same as under the right button in the list.
    menu: Entries,
    close: Callback,
    /// Why a field was not saved.
    problem: Option<(Field, SharedString)>,
    _subscriptions: Vec<Subscription>,
}

impl Details {
    pub fn new(
        id: ProfileId,
        menu: Entries,
        close: Callback,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let store = Ui::global(cx).profiles.clone();
        let name = cx.new(|cx| InputState::new(window, cx));
        let tags = cx.new(|cx| {
            InputState::new(window, cx).placeholder(i18n::text("profiles.tags_hint", cx))
        });
        let note = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 12)
                .placeholder(i18n::text("profiles.note_hint", cx))
        });
        let subscriptions = vec![
            cx.subscribe_in(&store, window, |this, _, _: &Changed, window, cx| {
                this.fill(window, cx);
            }),
            cx.on_release(Self::save_the_rest),
            cx.subscribe_in(&name, window, |this, _, event, window, cx| {
                this.on_input(Field::Name, event, window, cx);
            }),
            cx.subscribe_in(&tags, window, |this, _, event, window, cx| {
                this.on_input(Field::Tags, event, window, cx);
            }),
            cx.subscribe_in(&note, window, |this, _, event, window, cx| {
                // `Enter` begins a new line of the note.
                if matches!(event, InputEvent::Blur) {
                    this.on_input(Field::Note, event, window, cx);
                }
            }),
        ];
        let mut details = Self {
            id,
            page: Page::Main,
            store,
            name,
            tags,
            note,
            fingerprint: cx.new(|cx| Fingerprint::new(id, cx)),
            more: false,
            menu,
            close,
            problem: None,
            _subscriptions: subscriptions,
        };
        details.fill(window, cx);
        details
    }

    pub fn id(&self) -> ProfileId {
        self.id
    }

    /// What the window is called.
    pub fn name(&self, cx: &App) -> SharedString {
        self.card(cx)
            .map_or_else(SharedString::default, |card| card.name.to_string().into())
    }

    pub fn turn_to(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        cx.notify();
    }

    pub fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |name, cx| {
            name.focus(window, cx);
            name.select_all(window, cx);
        });
    }

    fn card<'a>(&self, cx: &'a App) -> Option<&'a ProfileCard> {
        self.store.read(cx).lists().profile(self.id)
    }

    /// Shows what the core has, except in a field the person is typing in.
    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.card(cx) else {
            return;
        };
        let name = card.name.to_string();
        let tags = tags_text(&card.tags);
        let note = card.note.as_str().to_owned();
        for (input, text) in [(&self.name, name), (&self.tags, tags)] {
            input.update(cx, |input, cx| {
                if !input.focus_handle(cx).is_focused(window) && *input.value() != *text {
                    input.set_value(text, window, cx);
                }
            });
        }
        self.note.update(cx, |input, cx| {
            if !input.focus_handle(cx).is_focused(window) && *input.value() != *note {
                input.set_value(note, window, cx);
            }
        });
        cx.notify();
    }

    fn on_input(
        &mut self,
        field: Field,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Blur | InputEvent::PressEnter { .. } => self.save(field, window, cx),
            InputEvent::Change => {
                // What is being corrected needs no blame.
                if self.problem.as_ref().is_some_and(|(at, _)| *at == field) {
                    self.problem = None;
                    cx.notify();
                }
            }
            InputEvent::Focus => {}
        }
    }

    /// What saving the field would change; nothing when it says what the core has.
    fn patch(
        &self,
        field: Field,
        card: &ProfileCard,
        cx: &App,
    ) -> Result<Option<ProfilePatch>, SharedString> {
        let mut patch = ProfilePatch::default();
        match field {
            Field::Name => {
                let name = ProfileName::new(&self.name.read(cx).value())
                    .map_err(|problem| explain_text(problem, "profiles.name_empty", cx))?;
                patch.name = (name != card.name).then_some(name);
            }
            Field::Tags => {
                let tags = parse_tags(&self.tags.read(cx).value(), cx)?;
                patch.tags = (tags != card.tags).then_some(tags);
            }
            Field::Note => {
                let note = Note::new(&self.note.read(cx).value())
                    .map_err(|problem| explain_text(problem, "", cx))?;
                patch.note = (note != card.note).then_some(note);
            }
        }
        Ok((patch != ProfilePatch::default()).then_some(patch))
    }

    fn save(&mut self, field: Field, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.card(cx) else {
            return;
        };
        match self.patch(field, card, cx) {
            Ok(Some(patch)) => self.send(field, patch, window, cx),
            Ok(None) => {}
            Err(problem) => {
                self.problem = Some((field, problem));
                cx.notify();
            }
        }
    }

    /// The window goes away together with the field the person was typing in, before the field
    /// learns that it has been left. What is not valid has nobody to correct it any more.
    fn save_the_rest(&mut self, cx: &mut App) {
        let Some(card) = self.card(cx) else {
            return;
        };
        let patches: Vec<ProfilePatch> = [Field::Name, Field::Tags, Field::Note]
            .into_iter()
            .filter_map(|field| self.patch(field, card, cx).ok().flatten())
            .collect();
        for patch in patches {
            let profile_id = self.id;
            super::send(ProfileUpdate { profile_id, patch }, cx, |_, _, _| {});
        }
    }

    fn send(
        &mut self,
        field: Field,
        patch: ProfilePatch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answer = Ui::global(cx).core.call(ProfileUpdate {
            profile_id: self.id,
            patch,
        });
        cx.spawn_in(window, async move |this, cx| {
            let refused: Option<CommandError> = answer.await.err();
            // The window may be closed by now; what was refused is then simply not saved.
            let _ = this.update(cx, |this, cx| {
                this.problem = refused.map(|error| (field, window::explain(&error, cx)));
                cx.notify();
            });
        })
        .detach();
    }

    fn change(&mut self, patch: ProfilePatch, cx: &mut Context<Self>) {
        super::send(
            ProfileUpdate {
                profile_id: self.id,
                patch,
            },
            cx,
            |_, _, _| {},
        );
    }

    /// What is seldom done with the profile, and the one big thing.
    fn foot(&self, session: Option<&SessionState>, cx: &App) -> impl IntoElement + use<> {
        let id = self.id;
        let is_cut = self.store.read(cx).lists().cuts.contains_key(&id);
        let button = opening::button(session, is_cut);
        let look = match button.press {
            Press::Open | Press::Decide | Press::GetBrowser | Press::Seal | Press::GoOn => {
                ActionLook::Main
            }
            Press::Close | Press::End | Press::Wait => ActionLook::Quiet,
        };
        let press = Action::new(
            "profile-press",
            i18n::text(button.label, cx),
            look,
            move |_, cx| opening::press(button.press, vec![id], cx),
        );
        card::foot()
            .child(MenuButton::icon(
                "profile-more",
                i18n::text("card.more", cx),
                Icon::More,
                Rc::clone(&self.menu),
            ))
            .child(press.icon(button.icon).wide())
    }

    fn problem_of(&self, field: Field) -> Option<SharedString> {
        self.problem
            .as_ref()
            .filter(|(at, _)| *at == field)
            .map(|(_, text)| text.clone())
    }

    /// The picture and the name, both of which can be changed right here.
    fn head(&self, card: &ProfileCard, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = tokens(cx);
        let session = self.store.read(cx).lists().session(self.id);
        let works = matches!(session, Some(SessionState::Running { .. }));
        let last_launch = match card.last_launch_at {
            _ if card.is_locked() => i18n::text("password.locked", cx),
            Some(at) => i18n::text_with("profiles.launched", "at", &format::moment(at, cx), cx),
            None => i18n::text("profiles.never_launched", cx),
        };
        let portrait = Portrait::new(super::picture(card, cx), metrics::PICTURE_LARGE).works(works);
        let portrait = if card.is_locked() {
            portrait.into_any_element()
        } else {
            let (this, present) = (cx.entity(), card.picture);
            let seed = SharedString::from(self.id.to_string());
            picture::button(portrait, cx, move |window, cx| {
                let this = this.clone();
                let choose = move |chosen, _: &mut Window, cx: &mut App| {
                    let patch = ProfilePatch {
                        picture: Some(chosen),
                        ..ProfilePatch::default()
                    };
                    this.update(cx, |this, cx| this.change(patch, cx));
                };
                picture::open(seed.clone(), present, choose, window, cx);
            })
            .into_any_element()
        };
        div()
            .flex()
            .items_center()
            .gap(px(16.))
            .child(portrait)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().flex().child(
                        TextField::new(&self.name, i18n::text("profiles.name", cx)).heading(),
                    ))
                    .child(
                        div()
                            .px(px(14.))
                            .pt(px(6.))
                            .truncate()
                            .text_role(TextRole::Small)
                            .text_color(t.text.tertiary)
                            .child(last_launch),
                    ),
            )
    }

    fn group_field(&self, card: &ProfileCard, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let group = card
            .group_id
            .and_then(|id| self.store.read(cx).lists().group(id));
        let name = match group {
            Some(group) => group.name.to_string().into(),
            None => i18n::text("groups.none", cx),
        };
        let color = group.map(|group| label_color(group.color, cx));
        MenuButton::new(
            "profile-group",
            i18n::text_with("profiles.group_is", "name", &name, cx),
            chosen(name, color),
            entries::groups(is(card.group_id), move |id, _, cx| {
                let patch = ProfilePatch {
                    group_id: Some(id),
                    ..ProfilePatch::default()
                };
                this.update(cx, |this, cx| this.change(patch, cx));
            }),
        )
    }

    /// The proxy of the profile. A press opens the list of all.
    fn proxy_field(card: &ProfileCard, cx: &App) -> impl IntoElement + use<> {
        let (id, current) = (card.id, card.route_id);
        proxies::field("profile-proxy", current, cx, move |window, cx| {
            pick::open(Some(current), gate::give(vec![id]), window, cx);
        })
    }

    /// The device sites see. A press opens everything about it.
    fn fingerprint_field(
        &self,
        card: &ProfileCard,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let this = cx.entity();
        let shown = self.fingerprint.read(cx).summary(card, cx);
        let sign = device::sign(card.device, metrics::ICON);
        FieldButton::new("profile-fingerprint", shown, move |_, cx| {
            this.update(cx, |this, cx| this.turn_to(Page::Fingerprint, cx));
        })
        .picture(Some(sign))
    }

    /// The heading of the page about the fingerprint, with the way back.
    fn head_of_fingerprint(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let back = i18n::text("card.back", cx);
        let back = IconButton::new("fingerprint-return", Icon::Back, back, move |_, cx| {
            this.update(cx, |this, cx| this.turn_to(Page::Main, cx));
        });
        let name = self.name(cx);
        let title = i18n::text("profiles.fingerprint.title", cx);
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(back.small())
            .child(
                div().flex_1().min_w_0().child(card::title(title)).child(
                    div()
                        .truncate()
                        .text_role(TextRole::Small)
                        .text_color(tokens(cx).text.tertiary)
                        .child(name),
                ),
            )
    }

    /// The extensions of the profile. A press opens the list to tick them.
    fn extensions_field(card: &ProfileCard, cx: &App) -> impl IntoElement + use<> {
        let id = card.id;
        let chosen = extensions::summary(&card.engine, &card.extensions, cx);
        FieldButton::new("profile-extensions", chosen, move |window, cx| {
            extensions::for_profiles(vec![id], window, cx);
        })
    }

    /// Whether the profile has a password, and what can be done about it.
    fn password_field(card: &ProfileCard, cx: &App) -> AnyElement {
        let id = card.id;
        let run = move |work: password::Work| {
            move |window: &mut Window, cx: &mut App| password::run(work, vec![id], window, cx)
        };
        if card.seal.is_none() {
            let none = i18n::text("password.none", cx);
            let give = run(password::Work::Give);
            return FieldButton::new("profile-password", none, give).into_any_element();
        }
        if card.is_locked() {
            let ask = i18n::text("password.enter", cx);
            let unlock = run(password::Work::Unlock);
            return FieldButton::new("profile-password", ask, unlock).into_any_element();
        }
        let has = i18n::text("password.has", cx);
        let entries = move |cx: &App| {
            let entry = |label: &str, icon, work| {
                MenuEntry::item(i18n::text(label, cx), run(work)).icon(icon)
            };
            vec![
                entry("password.lock", Icon::Lock, password::Work::Lock),
                entry("password.change.title", Icon::Key, password::Work::Change),
                MenuEntry::separator(),
                entry("password.take.title", Icon::LockOpen, password::Work::Take).danger(),
            ]
        };
        let name = i18n::text("password.password", cx);
        MenuButton::new(
            "profile-password",
            name,
            chosen(has, None),
            Rc::new(entries),
        )
        .into_any_element()
    }

    /// An agent works with the profile, or waits until the person gives it back.
    fn hold(&self, cx: &App) -> Option<impl IntoElement> {
        let t = tokens(cx);
        let hold = self.store.read(cx).lists().holds.get(&self.id)?;
        let text = opening::held_by(Some(hold), cx)?;
        let is_taken = matches!(hold, Hold::Person { .. });
        let label = if is_taken {
            "agents.give_back"
        } else {
            "agents.take"
        };
        let id = self.id;
        let button = Action::new(
            "profile-take",
            i18n::text(label, cx),
            ActionLook::Quiet,
            move |_, cx| asks::take(id, !is_taken, cx),
        );
        let (ground, icon) = Section::Agents.sign().1.quiet(t);
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(12.))
                .py(px(8.))
                .pl(px(16.))
                .pr(px(8.))
                .rounded(metrics::RADIUS_ROW)
                .bg(ground)
                .child(
                    div()
                        .text_color(icon)
                        .child(Glyph::new(Icon::Robot, metrics::ICON)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_role(TextRole::Body)
                        .child(text),
                )
                .child(button.small()),
        )
    }

    /// Whether agents can reach the pages of a profile the person opens. Those who have no
    /// agents are not asked.
    fn lets_in(card: &ProfileCard, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let has_agents = !Ui::global(cx).agents.read(cx).list().agents.is_empty();
        if !has_agents && card.launch_mode == LaunchMode::Normal {
            return None;
        }
        let answers = [
            (LaunchMode::Normal, "agents.keep_out"),
            (LaunchMode::Managed, "agents.let_in"),
        ];
        let answers = answers.map(|(mode, key)| {
            let this = cx.entity();
            let label = i18n::text(key, cx);
            Choice::new(label, card.launch_mode == mode, move |_, cx| {
                let patch = ProfilePatch {
                    launch_mode: Some(mode),
                    ..ProfilePatch::default()
                };
                this.update(cx, |this, cx| this.change(patch, cx));
            })
        });
        let name = i18n::text("section.agents", cx);
        let choices = Choices::new("profile-agents", name.clone(), answers).wide();
        Some(FormRow::new(name).child(choices))
    }

    /// What has gone through the proxy since the profile was opened.
    fn traffic(&self, cx: &App) -> Option<impl IntoElement> {
        let network = self.store.read(cx).lists().network(self.id)?;
        let (down, up) = (
            i18n::file_size(network.down, cx),
            i18n::file_size(network.up, cx),
        );
        let text = i18n::locale(cx).fill("proxies.traffic_of", &[("down", &*down), ("up", &*up)]);
        Some(FormRow::told(i18n::text("proxies.traffic", cx), text))
    }

    fn stage_field(&self, card: &ProfileCard, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let stage = card
            .stage_id
            .and_then(|id| self.store.read(cx).lists().stage(id));
        let name = match stage {
            Some(stage) => stage.name.to_string().into(),
            None => i18n::text("stages.none", cx),
        };
        let color = stage.map(|stage| label_color(stage.color, cx));
        MenuButton::new(
            "profile-stage",
            i18n::text_with("profiles.stage_is", "name", &name, cx),
            chosen(name, color),
            entries::stages(is(card.stage_id), move |id, _, cx| {
                let patch = ProfilePatch {
                    stage_id: Some(id),
                    ..ProfilePatch::default()
                };
                this.update(cx, |this, cx| this.change(patch, cx));
            }),
        )
    }
}

/// The value a [`MenuButton`] shows.
pub fn chosen(name: SharedString, color: Option<gpui_kit::Hsla>) -> impl IntoElement {
    div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(10.))
        .text_role(TextRole::Body)
        .children(color.map(dot))
        .child(div().truncate().child(name))
}

fn tags_text(tags: &[Tag]) -> String {
    let tags: Vec<&str> = tags.iter().map(Tag::as_str).collect();
    tags.join(", ")
}

/// Reads tags typed with commas, in the order of the alphabet and each once, as the core
/// keeps them.
pub(super) fn parse_tags(text: &str, cx: &App) -> Result<Vec<Tag>, SharedString> {
    let mut tags = Vec::new();
    for part in text.split(',') {
        match Tag::new(part) {
            Ok(tag) => tags.push(tag),
            Err(TextProblem::Empty) => {}
            Err(problem) => return Err(explain_text(problem, "", cx)),
        }
    }
    tags.sort_by_cached_key(Tag::key);
    tags.dedup_by_key(|tag| tag.key());
    if tags.len() > MAX_TAGS {
        return Err(i18n::text("refusals.too_many_tags", cx));
    }
    Ok(tags)
}

impl Details {
    /// What people look at and change every day.
    fn usual(&self, card: &ProfileCard, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let text = |key: &str, cx: &App| i18n::text(key, cx);
        let row = |key: &str, field: AnyElement, cx: &App| {
            FormRow::new(text(key, cx)).child(field).into_any_element()
        };
        let stage = self.stage_field(card, cx).into_any_element();
        let group = self.group_field(card, cx).into_any_element();
        let fingerprint = self.fingerprint_field(card, cx).into_any_element();
        let tags = text("profiles.tags", cx);
        let browser = div().px(px(14.)).child(browser(&card.engine));
        vec![
            row("profiles.browser", browser.into_any_element(), cx),
            row(
                "proxies.one",
                Self::proxy_field(card, cx).into_any_element(),
                cx,
            ),
            row("profiles.fingerprint.title", fingerprint, cx),
            row("profiles.group", group, cx),
            row("profiles.stage", stage, cx),
            FormRow::new(tags.clone())
                .problem(self.problem_of(Field::Tags))
                .child(TextField::new(&self.tags, tags))
                .into_any_element(),
            FormRow::new(text("profiles.note", cx))
                .problem(self.problem_of(Field::Note))
                .child(TextArea::new(&self.note, text("profiles.note", cx)))
                .into_any_element(),
        ]
    }

    /// What is seldom looked at.
    fn rest(&self, card: &ProfileCard, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let extensions = FormRow::new(i18n::text("section.extensions", cx))
            .child(Self::extensions_field(card, cx));
        let created = i18n::text("profiles.created", cx);
        let created = FormRow::told(created, format::moment(card.created_at, cx));
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(extensions)
            .children(Self::password_row(card, cx))
            .children(Self::lets_in(card, cx))
            .children(self.traffic(cx))
            .child(created)
    }

    fn password_row(card: &ProfileCard, cx: &App) -> Option<FormRow> {
        (card.kind == ProfileKind::Persistent).then(|| {
            FormRow::new(i18n::text("password.password", cx)).child(Self::password_field(card, cx))
        })
    }
}

impl Render for Details {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The profile may have gone to the bin while its window was open.
        let Some(card) = self.card(cx).cloned() else {
            return div().into_any_element();
        };
        if self.page == Page::Fingerprint && !card.is_locked() {
            let head = card::head(self.head_of_fingerprint(cx), self.close.clone(), cx);
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(head)
                .child(self.fingerprint.clone())
                .into_any_element();
        }
        let session = self.store.read(cx).lists().session(self.id).cloned();
        let network = self.store.read(cx).lists().network(self.id).cloned();
        let is_cut = self.store.read(cx).lists().cuts.contains_key(&self.id);
        let trouble = opening::trouble(session.as_ref(), network.as_ref(), is_cut, cx);
        let trouble = trouble.map(|trouble| card::alert(trouble, cx));
        let refused = self.problem_of(Field::Name).map(Problem::new);
        let head = card::head(self.head(&card, cx), self.close.clone(), cx);
        let body = card::body("profile-details")
            .children(trouble)
            .children(refused)
            .children(self.hold(cx));
        let body = if card.is_locked() {
            // Of a locked profile there is nothing else to show.
            body.child(
                FormRow::new(i18n::text("profiles.group", cx)).child(self.group_field(&card, cx)),
            )
            .children(Self::password_row(&card, cx))
        } else {
            let this = cx.entity();
            let more = i18n::text("card.more_settings", cx);
            let fold = Fold::new("profile-rest", more, "", self.more, move |_, cx| {
                this.update(cx, |this, cx| {
                    this.more = !this.more;
                    cx.notify();
                });
            });
            let rest = self.more.then(|| {
                let rest = div().flex_none().child(self.rest(&card, cx));
                motion::arrive(rest, "profile-rest-fields", window, cx)
            });
            body.children(self.usual(&card, cx))
                .child(fold)
                .children(rest)
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(head)
            .child(body)
            .child(self.foot(session.as_ref(), cx))
            .into_any_element()
    }
}
