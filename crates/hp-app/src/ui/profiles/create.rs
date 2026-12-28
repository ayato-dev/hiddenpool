//! The window that creates profiles (07 §3.10): the browser, the name and the proxy in sight,
//! the rest behind one button, and a page of its own to put a device together. It lives as long as
//! the page of the profiles, so what was typed is still there when the window opens again.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
    div, px,
};
use hp_domain::command::fingerprints::{DeviceModels, ModelsOfDevice};
use hp_domain::command::profiles::{MAX_CREATED, ProfileCreate, ProfilesOutput};
use hp_domain::command::seals::ProfileCreateSealed;
use hp_domain::error::{CommandError, ErrorCode};
use hp_domain::extension::Chosen;
use hp_domain::identity::{DeviceKind, DeviceParts, Model, Preset};
use hp_domain::memory::InMemory;
use hp_domain::profile::{
    EngineId, LaunchMode, LaunchOptions, Note, Picture as ChosenPicture, ProfileCard, ProfileKind,
    ProfileName, Tag,
};
use hp_domain::route::Password;
use hp_domain::{GroupId, RouteId, StageId};
use hp_ui::components::Callback;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::fold::Fold;
use hp_ui::components::form::{FieldButton, FormGroup, FormRow, TextField};
use hp_ui::components::icon_button::IconButton;
use hp_ui::components::menu::{Entries, MenuButton, MenuEntry};
use hp_ui::components::switch::Switch;
use hp_ui::{Icon, LogoPicture, Picture, Portrait, metrics, motion};

use super::build::{Build, Built};
use super::details::{chosen, parse_tags};
use super::models::{self, Pick};
use super::store::ProfilesStore;
use super::{
    ENGINES, device, engine_logo, engine_name, entries, explain_text, figure, label_color,
    password, picture, presets,
};
use crate::ui::card::Refused;
use crate::ui::choose::Foot;
use crate::ui::extensions;
use crate::ui::proxies::{self, pick};
use crate::ui::{Ui, card, engines, exchange, i18n, in_memory, window};

/// The key of the name of the page where a device is put together.
const BUILD: &str = "profiles.fingerprint.build";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Name,
    Proxy,
    Count,
    Tags,
    Password,
}

/// What is wrong, and with what.
type Problem = (Field, SharedString);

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

/// A name the window has put into the field by itself.
struct Suggested {
    /// What the numbers come after.
    base: ProfileName,
    first: ProfileName,
}

/// The page where a device is put together, over the usual one.
struct BuildPage {
    build: Entity<Build>,
    _done: Subscription,
}

pub struct Created(pub Vec<ProfileCard>);

#[allow(
    clippy::struct_excessive_bools,
    reason = "independent parts of one draft"
)]
pub struct Create {
    close: Callback,
    store: Entity<ProfilesStore>,
    name: Entity<InputState>,
    /// The person's own name is never replaced.
    suggested: Option<Suggested>,
    count: Entity<InputState>,
    tags: Entity<InputState>,
    group: Option<GroupId>,
    /// The person has chosen the group here. Otherwise it is that of the open tab.
    is_own_group: bool,
    stage: Wanted,
    engine: EngineId,
    /// The browser the window has suggested; the person's own choice is never replaced.
    suggested_engine: EngineId,
    /// The kind of the `device`.
    kind_of_device: DeviceKind,
    device: Device,
    /// What is being put together goes on from here until another device is chosen.
    build: Option<BuildPage>,
    /// Its page is shown.
    is_building: bool,
    /// The ready devices for each browser.
    models: HashMap<EngineId, Vec<ModelsOfDevice>>,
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
    scroll: ScrollHandle,
    problem: Option<Problem>,
    /// The core is creating the profiles; a second press must not create more.
    busy: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Created> for Create {}
impl EventEmitter<Refused> for Create {}

impl Create {
    pub fn new(close: Callback, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx));
        let count = cx.new(|cx| InputState::new(window, cx).default_value("1"));
        let tags = cx.new(|cx| {
            InputState::new(window, cx).placeholder(i18n::text("profiles.tags_hint", cx))
        });
        let memory = Ui::global(cx).memory.clone();
        let memory = cx.observe(&memory, |_, _, cx| cx.notify());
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
            .chain([memory])
            .collect();
        for engine in ENGINES {
            Self::read_models(engine, cx);
        }
        Self {
            close,
            store: Ui::global(cx).profiles.clone(),
            name,
            suggested: None,
            count,
            tags,
            group: None,
            is_own_group: false,
            stage: Wanted::First,
            engine: EngineId::ALIASMODE,
            suggested_engine: EngineId::ALIASMODE,
            kind_of_device: DeviceKind::This,
            device: Device::Listed(Pick::Any),
            build: None,
            is_building: false,
            models: HashMap::new(),
            is_fresh: false,
            picture: None,
            kind: ProfileKind::Persistent,
            proxies: Vec::new(),
            extensions: Chosen::default(),
            password: Password::default(),
            more: false,
            scroll: ScrollHandle::new(),
            problem: None,
            busy: false,
            _subscriptions: subscriptions,
        }
    }

    fn read_models(engine: EngineId, cx: &mut Context<Self>) {
        let request = DeviceModels {
            engine: engine.clone(),
        };
        let answer = Ui::global(cx).core.call(request);
        cx.spawn(async move |this, cx| {
            // Without the list one is drawn.
            let Ok(models) = answer.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.models.insert(engine, models.devices);
                cx.notify();
            });
        })
        .detach();
    }

    /// Call when the window is shown. `tab` is the group of the open one.
    pub fn open(&mut self, tab: Option<GroupId>, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_own_group {
            self.group = tab;
        }
        self.is_building = false;
        self.problem = None;
        self.scroll = ScrollHandle::new();
        self.suggest_engine(cx);
        in_memory::look_again(cx, |_| {});
        if self.name.read(cx).value().trim().is_empty() || self.suggestion(cx).is_some() {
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
            && self.build.is_none()
        {
            self.suggested_engine = only.clone();
            self.choose_engine(only, cx);
        }
    }

    fn choose_engine(&mut self, engine: EngineId, cx: &mut Context<Self>) {
        self.kind_of_device = self.kind_of_device.nearest(&engine);
        self.engine = engine;
        self.set_device(Device::Listed(Pick::Any), cx);
    }

    fn set_device(&mut self, device: Device, cx: &mut Context<Self>) {
        self.device = device;
        self.build = None;
        self.is_building = false;
        cx.notify();
    }

    /// The next free number after the name of the group or after "Profile".
    fn suggest_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lists = self.store.read(cx).lists();
        let base = match self.group.and_then(|id| lists.group(id)) {
            Some(group) => group.name.to_string(),
            None => i18n::text("profiles.default_name", cx).to_string(),
        };
        let taken = lists.profiles.iter().map(|card| card.name.key()).collect();
        self.suggested = ProfileName::new(&base).ok().and_then(|base| {
            let first = base.each_numbered(taken).next()?;
            Some(Suggested { base, first })
        });
        let name = self.suggested.as_ref();
        let name = name.map_or_else(String::new, |name| name.first.to_string());
        self.name
            .update(cx, |input, cx| input.set_value(name, window, cx));
    }

    /// The suggested name while the person has left it as it is.
    fn suggestion(&self, cx: &App) -> Option<&Suggested> {
        let shown = self.name.read(cx).value();
        let suggested = self.suggested.as_ref();
        suggested.filter(|name| name.first.as_str() == &*shown)
    }

    fn wanted_count(&self, cx: &gpui_kit::App) -> Option<u32> {
        let count: u32 = self.count.read(cx).value().trim().parse().ok()?;
        (1..=MAX_CREATED).contains(&count).then_some(count)
    }

    fn request(&self, cx: &gpui_kit::App) -> Result<ProfileCreate, Problem> {
        let name = match self.suggestion(cx) {
            // The core numbers several by itself.
            Some(suggested) if self.wanted_count(cx) > Some(1) => suggested.base.clone(),
            _ => ProfileName::new(&self.name.read(cx).value()).map_err(|problem| {
                (
                    Field::Name,
                    explain_text(problem, "profiles.name_empty", cx),
                )
            })?,
        };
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
            // One may have been deleted since it was chosen. Then the core refuses: the profile
            // must not go online without it.
            route_ids: self.proxies.clone(),
        })
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let create = match self.request(cx) {
            Ok(create) => create,
            Err(problem) => return self.blame(problem, cx),
        };
        self.busy = true;
        cx.notify();
        let (core, password) = (&Ui::global(cx).core, self.password.clone());
        // A disposable profile keeps nothing there would be to protect.
        if create.kind == ProfileKind::Persistent && !password.is_empty() {
            let request = ProfileCreateSealed { create, password };
            Self::hear(core.call_to_the_end(request), window, cx);
        } else {
            Self::hear(core.call(create), window, cx);
        }
    }

    fn hear(
        answer: impl Future<Output = Result<ProfilesOutput, CommandError>> + 'static,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        exchange::hear(answer, window, cx, |this, answer, window, cx| {
            this.busy = false;
            match answer {
                Ok(ProfilesOutput { profiles }) => {
                    this.forget(window, cx);
                    this.store.update(cx, |store, cx| {
                        store.keep_nothing();
                        store.learn(profiles.clone(), cx);
                    });
                    cx.emit(Created(profiles));
                }
                Err(error) => this.refuse(&error, cx),
            }
        });
    }

    /// Says what is wrong, and brings the field it is about into sight.
    fn blame(&mut self, problem: Problem, cx: &mut Context<Self>) {
        if matches!(problem.0, Field::Name | Field::Proxy) {
            self.scroll.scroll_to_item(0);
        } else {
            self.more = true;
            self.scroll.scroll_to_bottom();
        }
        self.problem = Some(problem);
        cx.notify();
    }

    /// The same with what the core did not like.
    fn refuse(&mut self, error: &CommandError, cx: &mut Context<Self>) {
        let reason = error.message.args.get("reason");
        let is_password = reason.is_some_and(|reason| reason.starts_with("password_"));
        let field = match error.code {
            _ if is_password => Field::Password,
            ErrorCode::RouteNotFound => Field::Proxy,
            _ => Field::Name,
        };
        let problem = window::explain(error, cx);
        self.blame((field, problem.clone()), cx);
        cx.emit(Refused(problem));
    }

    /// Empties the draft. The browser and the device stay, though not one nobody has finished: the
    /// next profile is likely to want the same.
    fn forget(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.build = None;
        self.more = false;
        self.is_fresh = false;
        self.picture = None;
        self.group = None;
        self.is_own_group = false;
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

    fn group_field(&self, cx: &mut Context<Self>) -> MenuButton {
        let this = cx.entity();
        entries::group_field("new-group", self.group, cx, move |id, _, cx| {
            this.update(cx, |this, cx| {
                this.group = id;
                this.is_own_group = true;
                cx.notify();
            });
        })
    }

    fn stage_field(&self, cx: &mut Context<Self>) -> MenuButton {
        let this = cx.entity();
        let current = match self.stage {
            Wanted::First => self.store.read(cx).lists().stages.first(),
            Wanted::Chosen(stage) => stage.and_then(|id| self.store.read(cx).lists().stage(id)),
        };
        let current = current.map(|stage| stage.id);
        entries::stage_field("new-stage", current, cx, move |id, _, cx| {
            this.update(cx, |this, cx| {
                this.stage = Wanted::Chosen(id);
                cx.notify();
            });
        })
    }

    /// Several pasted proxies are for as many profiles.
    fn proxy_field(&self, cx: &mut Context<Self>) -> FieldButton {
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
        // A number of the person's own stays with one proxy, and that of the proxies goes with them.
        let was_suggested = self.count.read(cx).value() == count_for(&self.proxies);
        self.problem = None;
        self.proxies = ids;
        self.proxies.retain(|id| *id != RouteId::DIRECT);
        if was_suggested || self.proxies.len() > 1 {
            let count = count_for(&self.proxies);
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
            .beside()
            .note(note)
        });
        Choices::new("new-engine", i18n::text("profiles.browser", cx), answers).wide()
    }

    fn devices(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let choose = move |kind, _: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.kind_of_device = kind;
                this.set_device(Device::Listed(Pick::Any), cx);
            });
        };
        let kind = self.kind_of_device;
        div()
            .flex()
            .flex_none()
            .child(device::tiles("new-device", &self.engine, kind, choose, cx))
    }

    /// Which laptop, desktop, Mac or phone it is, or whichever comes.
    fn model_row(&self, cx: &mut Context<Self>) -> Option<FormRow> {
        let known = self.known_models();
        // Of another device there is always something to choose: with no ready one that this
        // computer can pass for, the list still leads to one put together by hand.
        let is_real = self.kind_of_device == DeviceKind::This;
        let is_own = matches!(self.device, Device::Own(_));
        if is_real && !is_own && !models::has_some(known, &self.engine, cx) {
            return None;
        }
        let shown = match &self.device {
            Device::Listed(pick) => models::name(pick, known, cx),
            Device::Own(parts) => Some(presets::summary(parts, cx)),
        };
        let shown = shown.unwrap_or_else(|| i18n::text("profiles.any_model", cx));
        let this = cx.entity();
        let press = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.choose_model(window, cx));
        };
        let name = i18n::text("profiles.fingerprint.model", cx);
        Some(FormRow::new(
            name,
            FieldButton::new("new-model", shown, press),
        ))
    }

    fn known_models(&self) -> &[Model] {
        let of_engine = self.models.get(&self.engine);
        let mut kinds = of_engine.into_iter().flatten();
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
        let build = cx.entity();
        let own = Foot {
            label: match self.device {
                Device::Own(_) => i18n::text("profiles.fingerprint.build_edit", cx),
                Device::Listed(_) => i18n::text(BUILD, cx),
            },
            icon: Icon::Chip,
            run: Rc::new(move |_, cx| build.update(cx, Self::open_build)),
        };
        let known = self.known_models();
        models::open(known, &self.engine, current, Some(own), pick, window, cx);
    }

    /// As if its tile had been pressed, for pictures.
    #[cfg(feature = "test-support")]
    pub fn pretend_device(&mut self, kind: DeviceKind, cx: &mut Context<Self>) {
        self.kind_of_device = kind;
        cx.notify();
    }

    /// Chooses the kind, with everything that is seldom chosen in sight.
    #[cfg(feature = "test-support")]
    pub fn pretend_kind(&mut self, kind: ProfileKind, cx: &mut Context<Self>) {
        self.more = true;
        self.kind = kind;
        cx.notify();
    }

    fn pick(&mut self, pick: Pick, cx: &mut Context<Self>) {
        self.set_device(Device::Listed(pick), cx);
        let of_preset = self.preset(cx).and_then(|preset| preset.parts.device);
        self.kind_of_device = of_preset.unwrap_or(self.kind_of_device);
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

    /// Goes on with what was put together so far, or begins with the device that is chosen now.
    pub fn open_build(&mut self, cx: &mut Context<Self>) {
        if self.build.is_none() {
            self.build = Some(self.begin_build(cx));
        }
        self.is_building = true;
        cx.notify();
    }

    fn begin_build(&self, cx: &mut Context<Self>) -> BuildPage {
        let of_preset = self.preset(cx).map(|preset| preset.parts.clone());
        let so_far = of_preset.unwrap_or_else(|| self.parts());
        let engine = self.engine.clone();
        let build = cx.new(|cx| Build::new(engine, so_far, cx));
        let done = cx.subscribe(&build, |this, _, built: &Built, cx| {
            this.kind_of_device = built.0.device.unwrap_or_default();
            this.set_device(Device::Own(Box::new(built.0.clone())), cx);
        });
        BuildPage { build, _done: done }
    }

    /// From the page where a device is put together to the usual one. Answers whether it was open.
    pub fn leave_build(&mut self, cx: &mut Context<Self>) -> bool {
        cx.notify();
        std::mem::take(&mut self.is_building)
    }

    /// The heading of the page where a device is put together, with the way back.
    fn head_of_build(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let back = i18n::text("card.back", cx);
        let back = IconButton::new("build-return", Icon::Back, back, move |_, cx| {
            this.update(cx, Self::leave_build);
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

    /// Whether every start shows another device.
    fn freshness(&self, cx: &mut Context<Self>) -> FormRow {
        let (this, name) = (cx.entity(), i18n::text("profiles.fingerprint.fresh", cx));
        let switch = Switch::new(
            "new-fresh",
            name.clone(),
            self.is_fresh,
            move |is_on, _, cx| {
                this.update(cx, |this, cx| {
                    this.is_fresh = is_on;
                    cx.notify();
                });
            },
        );
        FormRow::new(name, switch)
    }

    fn extensions_field(&self, cx: &mut Context<Self>) -> FieldButton {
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

    /// A password, once given, can be given anew or taken back.
    fn password_row(&self, cx: &mut Context<Self>) -> FormRow {
        let this = cx.entity();
        let set = move |password: Password, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.password = password;
                this.problem = None;
                cx.notify();
            });
        };
        let ask = {
            let set = set.clone();
            move |window: &mut Window, cx: &mut App| password::for_new(set.clone(), window, cx)
        };
        let name = i18n::text("password.password", cx);
        if self.password.is_empty() {
            let none = i18n::text("password.none", cx);
            return FormRow::new(name, FieldButton::new("new-password", none, ask));
        }
        let entries: Entries = Rc::new(move |cx| {
            let change = i18n::text("password.change.title", cx);
            let take = i18n::text("password.take.title", cx);
            let set = set.clone();
            let drop = move |_: &mut Window, cx: &mut App| set(Password::default(), cx);
            vec![
                MenuEntry::item(change, ask.clone()).icon(Icon::Key),
                MenuEntry::separator(),
                MenuEntry::item(take, drop).icon(Icon::LockOpen).danger(),
            ]
        });
        let has = i18n::text("password.has", cx);
        let field = MenuButton::new("new-password", has.clone(), chosen(has, None), entries);
        FormRow::new(name, field).problem(self.problem_of(Field::Password))
    }

    /// The picture, which opens the choice of others.
    fn portrait(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        // The beast is drawn from the id, which is not known yet: the name stands in for it.
        let seed = self.name.read(cx).value();
        let shown = match self.picture {
            Some(chosen) => {
                let color = label_color(chosen.color);
                Picture::chosen(figure(chosen.shape), color, &seed)
            }
            None => Picture::from_id(&seed),
        };
        let present = self.picture;
        picture::button(
            Portrait::new(shown, metrics::PICTURE_SMALL),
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

    fn kinds(&self, cx: &mut Context<Self>) -> Choices {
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
        Choices::new("new-kind", i18n::text("profiles.kind.title", cx), answers)
    }
}

/// Where the data of a disposable profile are, for whoever can keep them off the disk.
fn place_row(cx: &App) -> Option<FormRow> {
    let could_be = matches!(
        in_memory::status(cx),
        Some(InMemory::NeedsDriver | InMemory::OldDriver | InMemory::NeedsRestart)
    );
    could_be.then(|| {
        let on_disk = i18n::text("in_memory.on_disk", cx);
        let field = FieldButton::new("new-place", on_disk, |window, cx| {
            in_memory::offer(|_, _| {}, window, cx);
        });
        FormRow::new(i18n::text("in_memory.data", cx), field)
    })
}

/// Several proxies are for as many profiles, and without them one is enough.
fn count_for(proxies: &[RouteId]) -> String {
    proxies.len().max(1).to_string()
}

impl Create {
    /// What is seldom chosen: how the profile is kept in order, and how it works.
    fn rest(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let text = |key: &str, cx: &App| i18n::text(key, cx);
        let is_disposable = self.kind == ProfileKind::Disposable;
        let about_disposable = if in_memory::status(cx) == Some(InMemory::Yes) {
            "profiles.kind.about_in_memory"
        } else {
            "profiles.kind.about_disposable"
        };
        let about_kind = is_disposable.then(|| card::hint(text(about_disposable, cx), cx));
        let place = is_disposable.then(|| place_row(cx)).flatten();
        let password = (!is_disposable).then(|| self.password_row(cx));
        // A disposable profile has a new one each time anyway.
        let fresh = (!is_disposable).then(|| self.freshness(cx));
        let (tags, count) = (text("profiles.tags", cx), text("profiles.count", cx));
        let kept = [
            FormRow::new(count.clone(), TextField::new(&self.count, count))
                .problem(self.problem_of(Field::Count)),
            FormRow::new(text("profiles.group", cx), self.group_field(cx)),
            FormRow::new(text("profiles.stage", cx), self.stage_field(cx)),
            FormRow::new(tags.clone(), TextField::new(&self.tags, tags))
                .problem(self.problem_of(Field::Tags)),
        ];
        let works = [
            Some(FormRow::new(
                text("section.extensions", cx),
                self.extensions_field(cx),
            )),
            password,
            Some(FormRow::new(
                text("profiles.kind.title", cx),
                self.kinds(cx),
            )),
            place,
            fresh,
        ];
        div()
            .flex()
            .flex_col()
            .gap(metrics::PART_SPACE)
            .child(FormGroup::new(kept))
            .child(FormGroup::new(works.into_iter().flatten()))
            .children(about_kind)
    }
}

impl Render for Create {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(page) = self.build.as_ref().filter(|_| self.is_building) {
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
        let risk = device::risk(self.kind_of_device, &self.engine, cx);
        let rows = [
            self.model_row(cx),
            Some(
                FormRow::new(name.clone(), TextField::new(&self.name, name))
                    .problem(self.problem_of(Field::Name))
                    .end(self.portrait(cx)),
            ),
            Some(
                FormRow::new(i18n::text("proxies.one", cx), self.proxy_field(cx))
                    .problem(self.problem_of(Field::Proxy)),
            ),
        ];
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
                    .track_scroll(&self.scroll)
                    .child(div().flex_none().flex().child(self.engines(cx)))
                    .child(self.devices(cx))
                    .children(risk.map(|risk| card::hint(risk, cx)))
                    .child(FormGroup::new(rows.into_iter().flatten()))
                    .child(more)
                    .children(rest),
            )
            .child(
                card::foot(cx).child(
                    Action::new("create", press, ActionLook::Main, move |window, cx| {
                        this.update(cx, |this, cx| this.create(window, cx));
                    })
                    .wide()
                    .busy(self.busy),
                ),
            )
            .into_any_element()
    }
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

    use gpui_kit::{TestAppContext, size};
    use hp_domain::command::routes::RouteDelete;

    use super::*;
    use crate::ui::testing::Page;

    impl Page {
        fn new_profile(&mut self) -> Entity<Create> {
            self.window.simulate_resize(size(px(1280.), px(1600.)));
            let screen = self.screen();
            let create = self.window.update(|window, cx| {
                screen.update(cx, |screen, cx| screen.pretend_create(window, cx))
            });
            self.settle();
            create
        }
    }

    #[gpui_kit::test]
    fn an_old_complaint_is_gone_when_the_window_opens_again(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        let create = page.new_profile();
        page.press("backspace");
        page.press("enter");
        let has_problem = |page: &mut Page| {
            page.window
                .update(|_, cx| create.read(cx).problem.is_some())
        };
        assert!(has_problem(&mut page));
        page.press("escape");
        page.press("secondary-n");
        assert!(!has_problem(&mut page));
    }

    #[gpui_kit::test]
    fn a_password_can_be_taken_back(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        let create = page.new_profile();
        page.window.update(|_, cx| {
            create.update(cx, |create, cx| {
                create.more = true;
                cx.notify();
            });
        });
        page.click("new-password");
        page.write("seven quiet lamps under water");
        page.press("enter");
        page.write("seven quiet lamps under water");
        page.click("password-understand");
        page.click("password-yes");
        assert!(!page.has_dialog());
        let has_password = |page: &mut Page| {
            let create = create.clone();
            page.window
                .update(|_, cx| !create.read(cx).password.is_empty())
        };
        assert!(has_password(&mut page));
        page.choose("new-password", "menu-2");
        assert!(!has_password(&mut page));
    }

    impl Page {
        /// Gives the new profile a password as if its window had been filled in.
        fn seal_new(&mut self, create: &Entity<Create>, password: &str) {
            let password = Password::new(password.to_owned());
            self.window
                .update(|_, cx| create.update(cx, |create, _| create.password = password));
        }
    }

    #[gpui_kit::test]
    fn a_profile_is_not_created_without_the_password_it_was_to_have(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        let create = page.new_profile();
        page.window.simulate_resize(size(px(1200.), px(760.)));
        page.write("Main wallet of Alice");
        // Good enough for any other profile.
        page.seal_new(&create, "Main wallet of Alice 2026");
        page.press("enter");
        assert_eq!(page.names(), [""; 0]);
        let refused = page.bounds("new-password");
        assert!(refused.bottom() < page.bounds("create").top(), "it is seen");
        page.window.update(|_, cx| {
            let create = create.read(cx);
            assert_eq!(create.problem.as_ref().unwrap().0, Field::Password);
            assert!(
                create.more && !create.password.is_empty(),
                "nothing is lost"
            );
        });
        page.seal_new(&create, "seven quiet lamps under water");
        page.press("enter");
        page.settle();
        assert_eq!(page.names(), ["Main wallet of Alice"]);
        assert!(page.lists().profiles[0].seal.is_some());
    }

    #[gpui_kit::test]
    fn a_new_profile_has_its_password_when_the_window_or_the_program_goes(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        let create = page.new_profile();
        page.write("Shop");
        page.seal_new(&create, "seven quiet lamps under water");
        page.key("enter");
        page.reopen();
        assert!(page.lists().profiles[0].seal.is_some());

        let create = page.new_profile();
        page.write("Ads");
        page.seal_new(&create, "seven quiet lamps under water");
        page.key("enter");
        let left = page.quit().profiles;
        assert!(left.len() == 2 && left.iter().all(|card| card.seal.is_some()));
    }

    #[gpui_kit::test]
    fn a_refusal_is_told_when_the_window_is_closed(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        let create = page.new_profile();
        page.write("Shop");
        page.seal_new(&create, "short");
        page.key("enter");
        page.press("escape");
        assert_eq!(page.names(), [""; 0]);
        assert_eq!(page.toasts(), 1);
    }

    #[gpui_kit::test]
    fn several_with_the_suggested_name_go_on_with_its_number(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        page.create("Профиль 1", 1);
        for (name, count) in [("", "2"), ("Shop 1", "2")] {
            let create = page.new_profile();
            page.window.update(|window, cx| {
                let input = create.read(cx).count.clone();
                input.update(cx, |input, cx| input.set_value(count, window, cx));
            });
            if !name.is_empty() {
                page.write(name);
            }
            page.press("enter");
        }
        let expected = [
            "Shop 1 1",
            "Shop 1 2",
            "Профиль 1",
            "Профиль 2",
            "Профиль 3",
        ];
        assert_eq!(page.names(), expected);
    }

    #[gpui_kit::test]
    fn the_count_goes_with_the_proxies_it_came_with(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        let create = page.new_profile();
        let routes: Vec<RouteId> = (0..5).map(|_| RouteId::new()).collect();
        let take = |page: &mut Page, count: usize| {
            let ids = routes[..count].to_vec();
            page.window.update(|window, cx| {
                create.update(cx, |create, cx| create.take_proxies(ids, window, cx));
                create.read(cx).count.read(cx).value().to_string()
            })
        };
        assert_eq!([5, 1].map(|count| take(&mut page, count)), ["5", "1"]);
        // A number of the person's own stays.
        page.window.update(|window, cx| {
            let count = create.read(cx).count.clone();
            count.update(cx, |count, cx| count.set_value("7", window, cx));
        });
        assert_eq!([1, 0].map(|count| take(&mut page, count)), ["7", "7"]);
    }

    /// Without it the profile would go online from this computer.
    #[gpui_kit::test]
    fn a_profile_is_not_created_without_the_proxy_it_was_to_have(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        let route = page.proxy(1080);
        let create = page.new_profile();
        page.window.update(|window, cx| {
            create.update(cx, |create, cx| {
                create.take_proxies(vec![route], window, cx);
            });
        });
        page.press("escape");
        page.ask(RouteDelete {
            route_ids: vec![route],
            reassign_to: None,
        });
        page.press("secondary-n");
        page.press("enter");
        assert_eq!(page.names(), [""; 0]);
        page.window.update(|_, cx| {
            assert!(create.read(cx).problem_of(Field::Proxy).is_some());
        });
    }

    #[gpui_kit::test]
    fn the_models_are_those_of_the_browser_at_once(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        let create = page.new_profile();
        page.window.update(|_, cx| {
            create.update(cx, |create, cx| {
                create.kind_of_device = DeviceKind::Android;
                assert_ne!(create.known_models(), []);
                create.choose_engine(EngineId::CAMOUCAT, cx);
                // Firefox has no phones.
                create.kind_of_device = DeviceKind::Android;
                assert_eq!(create.known_models(), []);
            });
        });
    }

    #[gpui_kit::test]
    fn a_late_answer_leaves_the_window_that_is_open_now(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        let card = page.create("Shop", 1).remove(0);
        let create = page.new_profile();
        page.press("escape");
        page.press("home");
        page.press("enter");
        page.window
            .update(|_, cx| create.update(cx, |_, cx| cx.emit(Created(vec![card]))));
        page.settle();
        assert!(page.window.debug_bounds("profile-press").is_some());
    }
}
