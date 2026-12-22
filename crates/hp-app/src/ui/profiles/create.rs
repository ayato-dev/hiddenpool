//! The panel that creates profiles (07 §3.10). It lives as long as the page, so what was
//! typed is still there when the panel opens again.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div,
};
use hp_domain::command::profiles::{MAX_CREATED, ProfileCreate};
use hp_domain::command::seals::ProfileSeal;
use hp_domain::extension::Chosen;
use hp_domain::profile::{
    EngineId, LaunchMode, LaunchOptions, Note, ProfileKind, ProfileName, Tag, numbered_names,
};
use hp_domain::route::Password;
use hp_domain::{GroupId, ProfileId, RouteId, StageId};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::form::{FormRow, TextField};
use hp_ui::components::menu::MenuCell;
use hp_ui::{TextRole, TextStyled as _, metrics, tokens};

use super::details::{chosen, parse_tags};
use super::entries::is;
use super::store::ProfilesStore;
use super::{engine_name, entries, explain_text, label_color, password};
use crate::ui::extensions;
use crate::ui::proxies::{self, pick};
use crate::ui::{Ui, i18n, window};

const ENGINES: [EngineId; 2] = [EngineId::ALIASMODE, EngineId::CAMOUCAT];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Name,
    Count,
    Tags,
}

/// The stage of a new profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wanted {
    /// The first of the list, whatever it is when the profile is created.
    First,
    Chosen(Option<StageId>),
}

/// The first of the profiles that were created.
pub struct Created(pub ProfileId);

pub struct Create {
    store: Entity<ProfilesStore>,
    name: Entity<InputState>,
    /// The name the panel has suggested; the person's own is never replaced.
    suggested: String,
    count: Entity<InputState>,
    tags: Entity<InputState>,
    group: Option<GroupId>,
    stage: Wanted,
    engine: EngineId,
    kind: ProfileKind,
    /// One for each profile in turn; empty is without a proxy.
    proxies: Vec<RouteId>,
    extensions: Chosen,
    password: Password,
    problem: Option<(Field, SharedString)>,
    /// The core is creating the profiles; a second press must not create more.
    busy: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Created> for Create {}

impl Create {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx));
        let count = cx.new(|cx| InputState::new(window, cx).default_value("1"));
        let tags = cx.new(|cx| {
            InputState::new(window, cx).placeholder(i18n::text("profiles.tags_hint", cx))
        });
        let subscriptions = [&name, &count, &tags]
            .into_iter()
            .map(|input| {
                cx.subscribe_in(input, window, |this, _, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.create(window, cx),
                    InputEvent::Change => {
                        this.problem = None;
                        cx.notify();
                    }
                    InputEvent::Focus | InputEvent::Blur => {}
                })
            })
            .collect();
        Self {
            store: Ui::global(cx).profiles.clone(),
            name,
            suggested: String::new(),
            count,
            tags,
            group: None,
            stage: Wanted::First,
            engine: EngineId::ALIASMODE,
            kind: ProfileKind::Persistent,
            proxies: Vec::new(),
            extensions: Chosen::default(),
            password: Password::default(),
            problem: None,
            busy: false,
            _subscriptions: subscriptions,
        }
    }

    /// Call when the panel is shown. `group` is the open tab.
    pub fn open(&mut self, group: Option<GroupId>, window: &mut Window, cx: &mut Context<Self>) {
        if group.is_some() {
            self.group = group;
        }
        let typed = self.name.read(cx).value();
        if typed.trim().is_empty() || *typed == *self.suggested {
            self.suggest_name(window, cx);
        }
        self.name.update(cx, |name, cx| {
            name.focus(window, cx);
            name.select_all(window, cx);
        });
    }

    /// The next free number after the name of the group or after "Profile".
    fn suggest_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lists = self.store.read(cx).lists();
        let base = match self.group.and_then(|id| lists.group(id)) {
            Some(group) => group.name.to_string(),
            None => i18n::text("profiles.default_name", cx).to_string(),
        };
        let taken = lists.profiles.iter().map(|card| card.name.as_str());
        let name = ProfileName::new(&base)
            .ok()
            .and_then(|base| numbered_names(&base, taken).next());
        self.suggested = name.map_or_else(String::new, String::from);
        let name = self.suggested.clone();
        self.name
            .update(cx, |input, cx| input.set_value(name, window, cx));
    }

    fn wanted_count(&self, cx: &gpui_kit::App) -> Option<u32> {
        let count: u32 = self.count.read(cx).value().trim().parse().ok()?;
        (1..=MAX_CREATED).contains(&count).then_some(count)
    }

    fn request(&self, cx: &gpui_kit::App) -> Result<ProfileCreate, (Field, SharedString)> {
        let name = ProfileName::new(&self.name.read(cx).value()).map_err(|problem| {
            (
                Field::Name,
                explain_text(problem, "profiles.name_empty", cx),
            )
        })?;
        let tags: Vec<Tag> = parse_tags(&self.tags.read(cx).value(), cx)
            .map_err(|problem| (Field::Tags, problem))?;
        let count = self.wanted_count(cx).ok_or_else(|| {
            let text = i18n::text("refusals.count_out_of_range", cx);
            (Field::Count, text)
        })?;
        // The group or the stage may have been deleted since it was chosen.
        let lists = self.store.read(cx).lists();
        Ok(ProfileCreate {
            name,
            count,
            engine: self.engine.clone(),
            engine_version: None,
            group_id: self.group.filter(|id| lists.group(*id).is_some()),
            stage_id: match self.stage {
                Wanted::Chosen(Some(id)) if lists.stage(id).is_some() => Some(Some(id)),
                Wanted::Chosen(None) => Some(None),
                Wanted::Chosen(Some(_)) | Wanted::First => None,
            },
            pinned: false,
            tags,
            note: Note::default(),
            kind: self.kind,
            launch_mode: LaunchMode::Normal,
            launch: LaunchOptions::default(),
            extensions: self.extensions.clone(),
            route_ids: {
                // A proxy may have been deleted since it was chosen.
                let known = Ui::global(cx).proxies.read(cx);
                let kept = self.proxies.iter().filter(|id| known.card(**id).is_some());
                kept.copied().collect()
            },
        })
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let request = match self.request(cx) {
            Ok(request) => request,
            Err(problem) => {
                self.problem = Some(problem);
                cx.notify();
                return;
            }
        };
        self.busy = true;
        let is_kept = request.kind == ProfileKind::Persistent;
        let password = self.password.clone();
        let answer = Ui::global(cx).core.call(request);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match answer {
                    Ok(created) => {
                        this.forget(window, cx);
                        if is_kept && !password.is_empty() {
                            let profile_ids = created.profiles.iter().map(|card| card.id);
                            let profile_ids = profile_ids.collect();
                            let request = ProfileSeal {
                                profile_ids,
                                password,
                            };
                            super::send(request, cx, |_, _, _| {});
                        }
                        if let Some(card) = created.profiles.first() {
                            cx.emit(Created(card.id));
                        }
                    }
                    Err(error) => {
                        this.problem = Some((Field::Name, window::explain(&error, cx)));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Empties the draft. The browser stays: the next profile is likely to want the same.
    fn forget(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.group = None;
        self.stage = Wanted::First;
        self.kind = ProfileKind::Persistent;
        self.proxies = Vec::new();
        self.extensions = Chosen::default();
        self.password = Password::default();
        for (input, text) in [(&self.name, ""), (&self.count, "1"), (&self.tags, "")] {
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
    }

    fn problem_of(&self, field: Field) -> Option<SharedString> {
        self.problem
            .as_ref()
            .filter(|(at, _)| *at == field)
            .map(|(_, text)| text.clone())
    }

    fn group_cell(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let group = self
            .group
            .and_then(|id| self.store.read(cx).lists().group(id));
        let name = match group {
            Some(group) => group.name.to_string().into(),
            None => i18n::text("groups.none", cx),
        };
        let color = group.map(|group| label_color(group.color, cx));
        MenuCell::new(
            "new-group",
            i18n::text_with("profiles.group_is", "name", &name, cx),
            chosen(name, color),
            entries::groups(is(self.group), move |id, _, cx| {
                this.update(cx, |this, cx| {
                    this.group = id;
                    cx.notify();
                });
            }),
        )
    }

    fn stage_cell(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let lists = self.store.read(cx).lists();
        let current = match self.stage {
            Wanted::First => lists.stages.first().map(|stage| stage.id),
            Wanted::Chosen(stage) => stage,
        };
        let stage = current.and_then(|id| lists.stage(id));
        let name = match stage {
            Some(stage) => stage.name.to_string().into(),
            None => i18n::text("stages.none", cx),
        };
        let color = stage.map(|stage| label_color(stage.color, cx));
        MenuCell::new(
            "new-stage",
            i18n::text_with("profiles.stage_is", "name", &name, cx),
            chosen(name, color),
            entries::stages(is(current), move |id, _, cx| {
                this.update(cx, |this, cx| {
                    this.stage = Wanted::Chosen(id);
                    cx.notify();
                });
            }),
        )
    }

    /// Several pasted proxies are for as many profiles.
    fn proxy_cell(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let current = self.proxies.first().copied().unwrap_or(RouteId::DIRECT);
        let press = move |window: &mut Window, cx: &mut gpui_kit::App| {
            let this = this.clone();
            let take = move |ids: Vec<RouteId>, window: &mut Window, cx: &mut gpui_kit::App| {
                this.update(cx, |this, cx| this.take_proxies(ids, window, cx));
            };
            pick::open(Some(current), take, window, cx);
        };
        if self.proxies.len() > 1 {
            let name = i18n::text_counted("proxies.each", self.proxies.len(), cx);
            return proxies::cell_with("new-proxy", name, None, cx, press);
        }
        proxies::cell("new-proxy", current, cx, press)
    }

    fn take_proxies(&mut self, ids: Vec<RouteId>, window: &mut Window, cx: &mut Context<Self>) {
        self.proxies = ids;
        self.proxies.retain(|id| *id != RouteId::DIRECT);
        let count = self.proxies.len();
        if count > 1 {
            let count = count.to_string();
            self.count
                .update(cx, |input, cx| input.set_value(count, window, cx));
        }
        cx.notify();
    }

    fn engines(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let answers = ENGINES.map(|engine| {
            let this = this.clone();
            let chosen = engine == self.engine;
            Choice::new(engine_name(&engine), chosen, move |_, cx| {
                this.update(cx, |this, cx| {
                    this.engine = engine.clone();
                    cx.notify();
                });
            })
        });
        Choices::new("new-engine", i18n::text("profiles.browser", cx), answers).wide()
    }

    fn extensions_cell(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (this, engine) = (cx.entity(), self.engine.clone());
        let chosen = self.extensions.clone();
        let shown = extensions::summary(&engine, &chosen, cx);
        proxies::cell_with("new-extensions", shown, None, cx, move |window, cx| {
            let this = this.clone();
            let change = move |chosen, cx: &mut App| {
                this.update(cx, |this, cx| {
                    this.extensions = chosen;
                    cx.notify();
                });
            };
            extensions::for_new(&engine, chosen.clone(), change, window, cx);
        })
    }

    fn password_cell(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let key = if self.password.is_empty() {
            "password.none"
        } else {
            "password.has"
        };
        let shown = i18n::text(key, cx);
        proxies::cell_with("new-password", shown, None, cx, move |window, cx| {
            let this = this.clone();
            let ready = move |password, cx: &mut App| {
                this.update(cx, |this, cx| {
                    this.password = password;
                    cx.notify();
                });
            };
            password::for_new(ready, window, cx);
        })
    }

    fn kinds(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let answers = [
            (ProfileKind::Persistent, "profiles.kind.persistent"),
            (ProfileKind::Disposable, "profiles.kind.disposable"),
        ]
        .map(|(kind, label)| {
            let this = this.clone();
            Choice::new(i18n::text(label, cx), kind == self.kind, move |_, cx| {
                this.update(cx, |this, cx| {
                    this.kind = kind;
                    cx.notify();
                });
            })
        });
        Choices::new("new-kind", i18n::text("profiles.kind.title", cx), answers).wide()
    }
}

impl Render for Create {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let this = cx.entity();
        let count = self.wanted_count(cx).unwrap_or(1);
        let press = if count == 1 {
            i18n::text("profiles.create", cx)
        } else {
            let count = usize::try_from(count).unwrap_or(usize::MAX);
            i18n::text_counted("profiles.create_many", count, cx)
        };
        // Disposable is a word that needs one sentence.
        let about_kind = (self.kind == ProfileKind::Disposable)
            .then(|| i18n::text("profiles.kind.about_disposable", cx));
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .id("new-profile-fields")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .px(metrics::CELL)
                            .py(gpui_kit::px(20.))
                            .border_b_1()
                            .border_color(t.line.cell)
                            .text_role(TextRole::Panel)
                            .child(i18n::text("profiles.new", cx)),
                    )
                    .child(
                        FormRow::new(i18n::text("profiles.name", cx))
                            .problem(self.problem_of(Field::Name))
                            .child(TextField::new(&self.name, i18n::text("profiles.name", cx))),
                    )
                    .child(
                        FormRow::new(i18n::text("profiles.group", cx)).child(self.group_cell(cx)),
                    )
                    .child(
                        FormRow::new(i18n::text("profiles.stage", cx)).child(self.stage_cell(cx)),
                    )
                    .child(
                        FormRow::new(i18n::text("profiles.tags", cx))
                            .problem(self.problem_of(Field::Tags))
                            .child(TextField::new(&self.tags, i18n::text("profiles.tags", cx))),
                    )
                    .child(FormRow::new(i18n::text("proxies.one", cx)).child(self.proxy_cell(cx)))
                    .child(FormRow::new(i18n::text("profiles.browser", cx)).child(self.engines(cx)))
                    .child(
                        FormRow::new(i18n::text("section.extensions", cx))
                            .child(self.extensions_cell(cx)),
                    )
                    .child(
                        FormRow::new(i18n::text("profiles.kind.title", cx)).child(self.kinds(cx)),
                    )
                    .children(about_kind.map(|text| {
                        div()
                            .px(metrics::CELL)
                            .py(gpui_kit::px(12.))
                            .text_role(TextRole::Small)
                            .text_color(t.text.secondary)
                            .child(text)
                    }))
                    .children((self.kind == ProfileKind::Persistent).then(|| {
                        FormRow::new(i18n::text("password.password", cx))
                            .child(self.password_cell(cx))
                    }))
                    .child(
                        FormRow::new(i18n::text("profiles.count", cx))
                            .problem(self.problem_of(Field::Count))
                            .child(TextField::new(
                                &self.count,
                                i18n::text("profiles.count", cx),
                            )),
                    ),
            )
            .child(div().flex_none().h(metrics::PAGE_BAR).child(Action::new(
                "create",
                press,
                ActionLook::Main,
                move |window, cx| {
                    this.update(cx, |this, cx| this.create(window, cx));
                },
            )))
    }
}
