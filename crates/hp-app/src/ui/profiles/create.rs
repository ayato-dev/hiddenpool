//! The window that creates profiles (07 §3.10): the browser, the name and the proxy in sight,
//! the rest behind one button, and a page of its own to put a device together. It lives as long as
//! the page of the profiles, so what was typed is still there when the window opens again.

use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, div, px,
};
use hp_domain::command::fingerprints::{DeviceModels, ModelsOfDevice};
use hp_domain::command::profiles::{MAX_CREATED, ProfileCreate};
use hp_domain::command::seals::ProfileSeal;
use hp_domain::extension::Chosen;
use hp_domain::identity::{DeviceKind, DeviceParts, Model, Preset};
use hp_domain::profile::{
    EngineId, LaunchMode, LaunchOptions, Note, Picture as ChosenPicture, ProfileCard, ProfileKind,
    ProfileName, Tag, numbered_names,
};
use hp_domain::route::Password;
use hp_domain::{GroupId, RouteId, StageId};
use hp_ui::components::Callback;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::fold::Fold;
use hp_ui::components::form::{FieldButton, FormRow, TextField};
use hp_ui::components::icon_button::IconButton;
use hp_ui::components::menu::MenuButton;
use hp_ui::{
    Icon, LogoPicture, Picture, Portrait, TextRole, TextStyled as _, metrics, motion, tokens,
};

use super::build::{Build, Built};
use super::details::{chosen, parse_tags};
use super::entries::is;
use super::models::{self, Pick};
use super::store::ProfilesStore;
use super::{
    device, engine_logo, engine_name, entries, explain_text, figure, label_color, password,
    picture, presets,
};
use crate::ui::extensions;
use crate::ui::proxies::{self, pick};
use crate::ui::{Ui, card, engines, i18n, window};

/// The key of the name of the page where a device is put together.
const BUILD: &str = "profiles.fingerprint.build";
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

/// What the new profile passes for.
#[derive(Debug, Clone)]
enum Device {
    Listed(Pick),
    /// Put together by the person.
    Own(Box<DeviceParts>),
}

/// The page where a device is put together, over the usual one.
struct BuildPage {
    build: Entity<Build>,
    _done: Subscription,
}

/// The first of the profiles that were created.
pub struct Created(pub ProfileCard);

pub struct Create {
    close: Callback,
    store: Entity<ProfilesStore>,
    name: Entity<InputState>,
    /// The name the window has suggested; the person's own is never replaced.
    suggested: String,
    count: Entity<InputState>,
    tags: Entity<InputState>,
    group: Option<GroupId>,
    stage: Wanted,
    engine: EngineId,
    /// The browser the window has suggested; the person's own choice is never replaced.
    suggested_engine: EngineId,
    /// The kind of the `device`.
    kind_of_device: DeviceKind,
    device: Device,
    build: Option<BuildPage>,
    /// The ready devices for the browser.
    models: Vec<ModelsOfDevice>,
    /// Every start shows another device.
    is_fresh: bool,
    picture: Option<ChosenPicture>,
    kind: ProfileKind,
    /// One for each profile in turn; empty is without a proxy.
    proxies: Vec<RouteId>,
    extensions: Chosen,
    password: Password,
    /// What is seldom chosen is in sight too.
    more: bool,
    problem: Option<(Field, SharedString)>,
    /// The core is creating the profiles; a second press must not create more.
    busy: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Created> for Create {}

impl Create {
    pub fn new(close: Callback, window: &mut Window, cx: &mut Context<Self>) -> Self {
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
        let mut this = Self {
            close,
            store: Ui::global(cx).profiles.clone(),
            name,
            suggested: String::new(),
            count,
            tags,
            group: None,
            stage: Wanted::First,
            engine: EngineId::ALIASMODE,
            suggested_engine: EngineId::ALIASMODE,
            kind_of_device: DeviceKind::This,
            device: Device::Listed(Pick::Any),
            build: None,
            models: Vec::new(),
            is_fresh: false,
            picture: None,
            kind: ProfileKind::Persistent,
            proxies: Vec::new(),
            extensions: Chosen::default(),
            password: Password::default(),
            more: false,
            problem: None,
            busy: false,
            _subscriptions: subscriptions,
        };
        this.read_models(cx);
        this
    }

    fn read_models(&mut self, cx: &mut Context<Self>) {
        let engine = self.engine.clone();
        let answer = Ui::global(cx).core.call(DeviceModels {
            engine: engine.clone(),
        });
        cx.spawn(async move |this, cx| {
            // Without the list one is drawn.
            let Ok(models) = answer.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                // The person may have changed their mind about the browser meanwhile.
                if this.engine == engine {
                    this.models = models.devices;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Call when the window is shown. `group` is the open tab.
    pub fn open(&mut self, group: Option<GroupId>, window: &mut Window, cx: &mut Context<Self>) {
        if group.is_some() {
            self.group = group;
        }
        self.build = None;
        self.suggest_engine(cx);
        let typed = self.name.read(cx).value();
        if typed.trim().is_empty() || *typed == *self.suggested {
            self.suggest_name(window, cx);
        }
        self.name.update(cx, |name, cx| {
            name.focus(window, cx);
            name.select_all(window, cx);
        });
    }

    /// The only browser that is here already.
    fn suggest_engine(&mut self, cx: &mut Context<Self>) {
        let mut here = ENGINES
            .into_iter()
            .filter(|engine| engines::is_installed(engine, cx));
        if let (Some(only), None) = (here.next(), here.next())
            && self.engine == self.suggested_engine
            && self.engine != only
        {
            self.suggested_engine = only.clone();
            self.choose_engine(only, cx);
        }
    }

    fn choose_engine(&mut self, engine: EngineId, cx: &mut Context<Self>) {
        self.kind_of_device = self.kind_of_device.nearest(&engine);
        self.engine = engine;
        self.device = Device::Listed(Pick::Any);
        self.read_models(cx);
        cx.notify();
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
            preset_id: self.preset(cx).map(|preset| preset.id),
            parts: self.parts(),
            group_id: self.group.filter(|id| lists.group(*id).is_some()),
            stage_id: match self.stage {
                Wanted::Chosen(Some(id)) if lists.stage(id).is_some() => Some(Some(id)),
                Wanted::Chosen(None) => Some(None),
                Wanted::Chosen(Some(_)) | Wanted::First => None,
            },
            pinned: false,
            tags,
            note: Note::default(),
            picture: self.picture,
            kind: self.kind,
            launch_mode: LaunchMode::Normal,
            launch: LaunchOptions {
                new_fingerprint: self.is_fresh && self.kind == ProfileKind::Persistent,
                ..LaunchOptions::default()
            },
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
                // The field it is about has to be in sight.
                self.more |= problem.0 != Field::Name;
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
                        if let Some(card) = created.profiles.into_iter().next() {
                            cx.emit(Created(card));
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

    /// Empties the draft. The browser and the device stay: the next profile is likely to want
    /// the same.
    fn forget(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.more = false;
        self.is_fresh = false;
        self.picture = None;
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

    fn group_field(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let group = self
            .group
            .and_then(|id| self.store.read(cx).lists().group(id));
        let name = match group {
            Some(group) => group.name.to_string().into(),
            None => i18n::text("groups.none", cx),
        };
        let color = group.map(|group| label_color(group.color, cx));
        MenuButton::new(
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

    fn stage_field(&self, cx: &mut Context<Self>) -> impl IntoElement {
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
        MenuButton::new(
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
    fn proxy_field(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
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
            return FieldButton::new("new-proxy", name, press);
        }
        proxies::field("new-proxy", current, cx, press)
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
            let logo = engine_logo(&engine);
            let note = engines::waits_for(&engine, cx).unwrap_or_else(|| {
                let key = if engine == EngineId::ALIASMODE {
                    "profiles.about_chrome"
                } else {
                    "profiles.about_firefox"
                };
                i18n::text(key, cx)
            });
            Choice::new(engine_name(&engine), chosen, move |_, cx| {
                this.update(cx, |this, cx| this.choose_engine(engine.clone(), cx));
            })
            .picture(div().children(logo.map(|logo| LogoPicture::new(logo, metrics::LOGO_LARGE))))
            .note(note)
        });
        Choices::new("new-engine", i18n::text("profiles.browser", cx), answers).wide()
    }

    fn devices(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let choose = move |kind, _: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.kind_of_device = kind;
                this.device = Device::Listed(Pick::Any);
                cx.notify();
            });
        };
        let kind = self.kind_of_device;
        let tiles = device::tiles("new-device", &self.engine, kind, choose, cx);
        let about = card::words(device::about(kind, cx), cx);
        div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(metrics::LINE_SPACE)
            .pb(metrics::LINE_SPACE)
            .child(div().flex().child(tiles))
            .child(about.text_role(TextRole::Small))
            .children(self.model_field(cx))
            .child(self.build_field(cx))
    }

    /// Which laptop, desktop, Mac or phone it is, or whichever comes.
    fn model_field(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let known = self.known_models();
        if !models::has_some(known, &self.engine, cx) {
            return None;
        }
        let shown = match &self.device {
            Device::Listed(pick) => models::name(pick, known, cx),
            Device::Own(_) => Some(i18n::text(BUILD, cx)),
        };
        let shown = shown.unwrap_or_else(|| i18n::text("profiles.any_model", cx));
        let this = cx.entity();
        let press = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.choose_model(window, cx));
        };
        let name = i18n::text("profiles.fingerprint.model", cx);
        Some(FormRow::new(name).child(FieldButton::new("new-model", shown, press)))
    }

    fn known_models(&self) -> &[Model] {
        let mut kinds = self.models.iter();
        let known = kinds.find(|of| of.device == self.kind_of_device);
        known.map_or(&[], |of| &of.models)
    }

    pub fn choose_model(&self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        let pick = move |pick, _: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.pick(pick, cx));
        };
        let current = match &self.device {
            Device::Listed(pick) => Some(pick),
            Device::Own(_) => None,
        };
        let known = self.known_models();
        models::open(known, &self.engine, current, true, pick, window, cx);
    }

    /// As if its tile had been pressed, for pictures.
    #[cfg(feature = "test-support")]
    pub fn pretend_device(&mut self, kind: DeviceKind, cx: &mut Context<Self>) {
        self.kind_of_device = kind;
        cx.notify();
    }

    fn pick(&mut self, pick: Pick, cx: &mut Context<Self>) {
        self.device = Device::Listed(pick);
        let of_preset = self.preset(cx).and_then(|preset| preset.parts.device);
        self.kind_of_device = of_preset.unwrap_or(self.kind_of_device);
        cx.notify();
    }

    /// The chosen preset, if nobody has deleted it since.
    fn preset<'a>(&self, cx: &'a App) -> Option<&'a Preset> {
        match self.device {
            Device::Listed(Pick::Preset(id)) => entries::lists(cx).preset(id),
            _ => None,
        }
    }

    /// What is known of the device without a preset.
    fn parts(&self) -> DeviceParts {
        let of_kind = DeviceParts {
            device: Some(self.kind_of_device),
            ..DeviceParts::default()
        };
        match &self.device {
            Device::Own(parts) => (**parts).clone(),
            Device::Listed(Pick::Model(code)) => DeviceParts {
                model: Some(code.clone()),
                ..of_kind
            },
            Device::Listed(Pick::Any | Pick::Preset(_)) => of_kind,
        }
    }

    /// The way to a device of one's own, and what is in it.
    fn build_field(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let label = match self.device {
            Device::Own(_) => i18n::text("profiles.fingerprint.build_edit", cx),
            Device::Listed(_) => i18n::text(BUILD, cx),
        };
        let press = move |_: &mut Window, cx: &mut App| {
            this.update(cx, Self::open_build);
        };
        let button = Action::new("new-build", label, ActionLook::Quiet, press);
        let inside = match &self.device {
            Device::Own(parts) => Some(&**parts),
            Device::Listed(_) => self.preset(cx).map(|preset| &preset.parts),
        };
        let inside = inside.map(|parts| presets::summary(parts, cx));
        div()
            .flex()
            .flex_col()
            .gap(metrics::LINE_SPACE)
            .children(inside.map(|words| {
                // Below the words in the field with the model.
                let words = card::words(words, cx).text_role(TextRole::Small);
                words.pl(metrics::FORM_NAME + metrics::FIELD_SPACE)
            }))
            .child(div().flex().child(button.icon(Icon::Chip).wide()))
    }

    /// Goes on from the device that is chosen now.
    pub fn open_build(&mut self, cx: &mut Context<Self>) {
        let of_preset = self.preset(cx).map(|preset| preset.parts.clone());
        let so_far = of_preset.unwrap_or_else(|| self.parts());
        let engine = self.engine.clone();
        let build = cx.new(|cx| Build::new(engine, so_far, cx));
        let done = cx.subscribe(&build, |this, _, built: &Built, cx| {
            this.kind_of_device = built.0.device.unwrap_or_default();
            this.device = Device::Own(Box::new(built.0.clone()));
            this.build = None;
            cx.notify();
        });
        self.build = Some(BuildPage { build, _done: done });
        cx.notify();
    }

    /// The heading of the page where a device is put together, with the way back.
    fn head_of_build(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let back = i18n::text("card.back", cx);
        let back = IconButton::new("build-return", Icon::Back, back, move |_, cx| {
            this.update(cx, |this, cx| {
                this.build = None;
                cx.notify();
            });
        });
        let title = card::title(i18n::text(BUILD, cx));
        let title = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(back.small())
            .child(title);
        card::head(title, Rc::clone(&self.close), cx)
    }

    /// Whether the fingerprint stays or is another one at every start.
    fn freshness(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let answers = [(false, "stays"), (true, "changes")].map(|(is_fresh, label)| {
            let this = this.clone();
            let label = i18n::text(&format!("profiles.fingerprint.{label}"), cx);
            Choice::new(label, is_fresh == self.is_fresh, move |_, cx| {
                this.update(cx, |this, cx| {
                    this.is_fresh = is_fresh;
                    cx.notify();
                });
            })
        });
        let name = i18n::text("profiles.fingerprint.title", cx);
        Choices::new("new-fresh", name, answers).wide()
    }

    fn extensions_field(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (this, engine) = (cx.entity(), self.engine.clone());
        let chosen = self.extensions.clone();
        let shown = extensions::summary(&engine, &chosen, cx);
        FieldButton::new("new-extensions", shown, move |window, cx| {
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

    fn password_field(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let key = if self.password.is_empty() {
            "password.none"
        } else {
            "password.has"
        };
        let shown = i18n::text(key, cx);
        FieldButton::new("new-password", shown, move |window, cx| {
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

    /// The picture, which opens the choice of others.
    fn portrait(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        // The beast is drawn from the id, which is not known yet: the name stands in for it.
        let seed = self.name.read(cx).value();
        let shown = match self.picture {
            Some(chosen) => {
                let color = label_color(chosen.color, cx);
                Picture::chosen(figure(chosen.shape), color, &seed)
            }
            None => Picture::from_id(&seed),
        };
        let present = self.picture;
        picture::button(
            Portrait::new(shown, metrics::CONTROL),
            cx,
            move |window, cx| {
                let this = this.clone();
                let choose = move |chosen, _: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| {
                        this.picture = chosen;
                        cx.notify();
                    });
                };
                picture::open(seed.clone(), present, choose, window, cx);
            },
        )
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

impl Create {
    /// What is seldom chosen.
    fn rest(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let text = |key: &str, cx: &App| i18n::text(key, cx);
        // Disposable is a word that needs one sentence.
        let about_kind = (self.kind == ProfileKind::Disposable).then(|| {
            div()
                .pl(metrics::FORM_NAME)
                .text_role(TextRole::Small)
                .text_color(tokens(cx).text.tertiary)
                .child(text("profiles.kind.about_disposable", cx))
        });
        let password = (self.kind == ProfileKind::Persistent)
            .then(|| FormRow::new(text("password.password", cx)).child(self.password_field(cx)));
        // A disposable profile has a new one each time anyway.
        let fresh = (self.kind == ProfileKind::Persistent).then(|| {
            FormRow::new(text("profiles.fingerprint.title", cx)).child(self.freshness(cx))
        });
        let (tags, count) = (text("profiles.tags", cx), text("profiles.count", cx));
        div()
            .flex()
            .flex_col()
            .gap(metrics::LINE_SPACE)
            .child(
                FormRow::new(count.clone())
                    .problem(self.problem_of(Field::Count))
                    .child(TextField::new(&self.count, count)),
            )
            .child(FormRow::new(text("profiles.group", cx)).child(self.group_field(cx)))
            .child(FormRow::new(text("profiles.stage", cx)).child(self.stage_field(cx)))
            .child(
                FormRow::new(tags.clone())
                    .problem(self.problem_of(Field::Tags))
                    .child(TextField::new(&self.tags, tags)),
            )
            .child(FormRow::new(text("section.extensions", cx)).child(self.extensions_field(cx)))
            .child(FormRow::new(text("profiles.kind.title", cx)).child(self.kinds(cx)))
            .children(about_kind)
            .children(fresh)
            .children(password)
    }
}

impl Render for Create {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(page) = &self.build {
            let build = page.build.clone();
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(self.head_of_build(cx))
                .child(build)
                .into_any_element();
        }
        let (this, toggled) = (cx.entity(), cx.entity());
        let count = self.wanted_count(cx).unwrap_or(1);
        let press = if count == 1 {
            i18n::text("profiles.create", cx)
        } else {
            let count = usize::try_from(count).unwrap_or(usize::MAX);
            i18n::text_counted("profiles.create_many", count, cx)
        };
        let title = card::title(i18n::text("profiles.new", cx));
        let name = i18n::text("profiles.name", cx);
        let more = Fold::new(
            "new-more",
            i18n::text("card.more_settings", cx),
            "",
            self.more,
            move |_, cx| {
                toggled.update(cx, |this, cx| {
                    this.more = !this.more;
                    cx.notify();
                });
            },
        );
        let rest = self.more.then(|| {
            let rest = div().child(self.rest(cx));
            motion::arrive(rest, "new-rest", window, cx)
        });
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(card::head(title, Rc::clone(&self.close), cx))
            .child(
                card::body("new-profile-fields")
                    .child(div().flex_none().flex().pb(px(2.)).child(self.engines(cx)))
                    .child(self.devices(cx))
                    .child(
                        FormRow::new(name.clone())
                            .problem(self.problem_of(Field::Name))
                            .child(TextField::new(&self.name, name))
                            .child(div().ml(px(10.)).child(self.portrait(cx))),
                    )
                    .child(FormRow::new(i18n::text("proxies.one", cx)).child(self.proxy_field(cx)))
                    .child(more)
                    .children(rest),
            )
            .child(
                card::foot().child(
                    Action::new("create", press, ActionLook::Main, move |window, cx| {
                        this.update(cx, |this, cx| this.create(window, cx));
                    })
                    .wide(),
                ),
            )
            .into_any_element()
    }
}
