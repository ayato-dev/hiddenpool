//! One proxy, one VPN or Tor, field by field. A link, a line of a list or the file of a VPN
//! may be pasted as well: it falls into the same fields.

use std::path::Path;
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _, Subscription, Window,
    div, px,
};
use hp_domain::RouteId;
use hp_domain::command::routes::RouteCreate;
use hp_domain::profile::RouteName;
use hp_domain::route::tor::Bridges;
use hp_domain::route::{LineProblem, is_conf};
use hp_domain::subscription::address_of;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::form::{FormRow, TextArea, TextField};
use hp_ui::components::menu::{Entries, MenuButton, MenuEntry};
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::draft::{Draft, Group, Kind, Reason, Shield, Slot, Transport};
use super::read_text;
use crate::ui::profiles::{chosen, explain_text};
use crate::ui::proxies::{entries, words};
use crate::ui::{Ui, card, i18n, window};

/// What has come of the fields.
pub enum Filled {
    Added(RouteId),
    /// Pasted text there is no place for in the fields: many proxies, a subscription.
    Other(String),
}

pub struct Fields {
    draft: Draft,
    lines: Vec<(Slot, Entity<InputState>)>,
    texts: Vec<(Slot, Entity<TextareaState>)>,
    /// The kinds chosen last, to come back to.
    proxy: Kind,
    vpn: Kind,
    problem: Option<(Slot, SharedString)>,
    busy: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Filled> for Fields {}

impl Fields {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (tall, low): (Vec<_>, Vec<_>) = Slot::ALL.into_iter().partition(|slot| slot.is_tall());
        let lines: Vec<_> = low
            .into_iter()
            .map(|slot| {
                let state = cx.new(|cx| InputState::new(window, cx).masked(slot.is_secret()));
                (slot, state)
            })
            .collect();
        let texts: Vec<_> = tall
            .into_iter()
            .map(|slot| {
                let state = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 8));
                (slot, state)
            })
            .collect();
        let of_lines = lines.iter().map(|(slot, state)| {
            let slot = *slot;
            cx.subscribe_in(state, window, move |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.add(window, cx);
                } else {
                    this.on_input(slot, event, cx);
                }
            })
        });
        let mut subscriptions: Vec<_> = of_lines.collect();
        subscriptions.extend(texts.iter().map(|(slot, state)| {
            let slot = *slot;
            cx.subscribe(state, move |this, _, event, cx| {
                this.on_input(slot, event, cx);
            })
        }));
        Self {
            draft: Draft::new(Kind::Any),
            lines,
            texts,
            proxy: Kind::Any,
            vpn: Kind::WireGuard,
            problem: None,
            busy: false,
            _subscriptions: subscriptions,
        }
    }

    pub fn group(&self) -> Group {
        self.draft.kind.group()
    }

    /// Call when the window is shown.
    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tell_hints(window, cx);
        if let Some(first) = self.draft.slots().first() {
            self.focus(*first, window, cx);
        }
    }

    pub fn show(&mut self, group: Group, window: &mut Window, cx: &mut Context<Self>) {
        let kind = match group {
            Group::Proxy => self.proxy,
            Group::Vpn => self.vpn,
            Group::Tor => Kind::Tor,
        };
        self.turn_into(kind, window, cx);
    }

    fn turn_into(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        if self.draft.kind == kind {
            return;
        }
        self.draft.turn_into(kind);
        self.remember_kind();
        self.problem = None;
        self.tell_hints(window, cx);
        cx.notify();
    }

    fn remember_kind(&mut self) {
        match self.group() {
            Group::Proxy => self.proxy = self.draft.kind,
            Group::Vpn => self.vpn = self.draft.kind,
            Group::Tor => {}
        }
    }

    #[cfg(feature = "test-support")]
    pub fn pretend_kind(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let groups = [Group::Proxy, Group::Vpn, Group::Tor];
        let mut kinds = groups.into_iter().flat_map(Group::kinds);
        if let Some(kind) = kinds.find(|kind| kind.name() == name) {
            self.turn_into(*kind, window, cx);
        }
    }

    fn change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Draft)) {
        change(&mut self.draft);
        self.problem = None;
        cx.notify();
    }

    fn on_input(&mut self, slot: Slot, event: &InputEvent, cx: &mut Context<Self>) {
        // What is being corrected needs no blame.
        let is_blamed = self.problem.as_ref().is_some_and(|(at, _)| *at == slot);
        if matches!(event, InputEvent::Change) && is_blamed {
            self.problem = None;
            cx.notify();
        }
    }

    fn focus(&self, slot: Slot, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, state)) = self.lines.iter().find(|(at, _)| *at == slot) {
            state.update(cx, |state, cx| state.focus(window, cx));
        }
        if let Some((_, state)) = self.texts.iter().find(|(at, _)| *at == slot) {
            state.update(cx, |state, cx| state.focus(window, cx));
        }
    }

    /// The word of a field in the texts of the program.
    fn key(&self, slot: Slot) -> &'static str {
        match slot {
            Slot::Name => "name",
            Slot::Host => "host",
            Slot::Port => "port",
            Slot::Login => "login",
            Slot::Password => "password",
            Slot::OwnKey => "own_key",
            Slot::OwnAddress => "own_address",
            Slot::ServerKey => "server_key",
            Slot::SharedKey => "shared_key",
            Slot::Dns => "dns",
            Slot::Mask => "mask",
            Slot::Id => "id",
            Slot::Site => "site",
            Slot::RealityKey => "reality_key",
            Slot::ShortId => "short_id",
            Slot::Path if self.draft.transport == Transport::Grpc => "service",
            Slot::Path => "path",
            Slot::WebHost => "web_host",
            Slot::MaskPassword => "mask_password",
            Slot::Ports => "ports",
            Slot::Bridges => "bridges",
        }
    }

    /// What an empty field shows.
    fn hint(&self, slot: Slot, cx: &App) -> SharedString {
        let key = match slot {
            Slot::Password if !self.draft.is_optional(slot) => return SharedString::default(),
            // The one such servers usually have.
            Slot::Port => {
                let port = match self.draft.kind {
                    Kind::WireGuard | Kind::AmneziaWg => "51820",
                    kind if kind.group() == Group::Vpn => "443",
                    _ => "1080",
                };
                return port.into();
            }
            slot => self.key(slot),
        };
        i18n::text(&format!("proxies.hint.{key}"), cx)
    }

    fn tell_hints(&self, window: &mut Window, cx: &mut Context<Self>) {
        for (slot, state) in &self.lines {
            let hint = self.hint(*slot, cx);
            state.update(cx, |state, cx| state.set_placeholder(hint, window, cx));
        }
        for (slot, state) in &self.texts {
            let hint = self.hint(*slot, cx);
            state.update(cx, |state, cx| state.set_placeholder(hint, window, cx));
        }
    }

    /// The draft with what is written in the fields now.
    fn written(&self, cx: &App) -> Draft {
        let lines = self.lines.iter();
        let lines = lines.map(|(slot, state)| (*slot, state.read(cx).value().to_string()));
        let texts = self.texts.iter();
        let texts = texts.map(|(slot, state)| (*slot, state.read(cx).value().to_string()));
        self.draft.with(lines.chain(texts).collect())
    }

    fn fill(&mut self, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        let text = |slot: &Slot| draft.texts.get(slot).cloned().unwrap_or_default();
        for (slot, state) in &self.lines {
            state.update(cx, |state, cx| state.set_value(text(slot), window, cx));
        }
        for (slot, state) in &self.texts {
            state.update(cx, |state, cx| state.set_value(text(slot), window, cx));
        }
        self.draft = draft;
        self.remember_kind();
        self.problem = None;
        self.tell_hints(window, cx);
        cx.notify();
    }

    /// Takes a pasted text. `false`: it is nothing but the value of one field.
    fn take_paste(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(draft) = Draft::read(text) {
            self.fill(draft, window, cx);
            return true;
        }
        let lines = text.lines().filter(|line| !line.trim().is_empty());
        let is_other = lines.count() > 1 || address_of(text).is_some();
        if is_other {
            cx.emit(Filled::Other(text.to_owned()));
        }
        is_other
    }

    /// Takes a text that is meant to be everything at once.
    pub fn take_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.take_paste(text, window, cx) {
            let problem = words::line_problem(&LineProblem::Form, cx);
            self.problem = Some((Slot::Host, problem));
            cx.notify();
        }
    }

    fn choose_file(window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            // No answer: the person has closed the window of Windows.
            let Ok(Ok(Some(files))) = chosen.await else {
                return;
            };
            let Some(file) = files.into_iter().next() else {
                return;
            };
            let path = file.clone();
            let text = cx.background_spawn(async move { read_text(&path) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.take_file(&file, text, window, cx);
            });
        })
        .detach();
    }

    fn take_file(
        &mut self,
        file: &Path,
        text: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        match text {
            Some(text) if is_conf(&text) => match Draft::read(&text) {
                Some(mut draft) => {
                    draft.texts.insert(Slot::Name, name.into_owned());
                    self.fill(draft, window, cx);
                }
                // It leads to several servers, or something is wrong with it. Either is told
                // of beside the list.
                None => cx.emit(Filled::Other(text)),
            },
            Some(text) => self.take_text(&text, window, cx),
            None => {
                let problem = i18n::text("proxies.file.unreadable", cx);
                self.problem = Some((Slot::Host, problem));
                cx.notify();
            }
        }
    }

    fn explain(reason: &Reason, text: &str, cx: &App) -> SharedString {
        let key = match reason {
            Reason::Empty => "empty",
            Reason::Host => "host",
            Reason::Port => {
                let text = text.trim().to_owned();
                return words::line_problem(&LineProblem::Port { text }, cx);
            }
            Reason::Key => "key",
            Reason::Address => "address",
            Reason::RealityKey => "reality_key",
            Reason::ShortId => "short_id",
            Reason::Ports => "ports",
            Reason::Bridge => return i18n::text("refusals.tor_bridge", cx),
            Reason::Proxy(problem) => return words::proxy_problem(*problem, cx),
            Reason::File(problem) => return words::file_problem(problem, cx),
            Reason::Settings => "settings",
        };
        i18n::text(&format!("proxies.refused.{key}"), cx)
    }

    fn request(&self, cx: &App) -> Result<RouteCreate, (Slot, SharedString)> {
        let draft = self.written(cx);
        let text = |slot| draft.texts.get(&slot).map_or("", String::as_str);
        let (way, password) = draft
            .build()
            .map_err(|(slot, reason)| (slot, Self::explain(&reason, text(slot), cx)))?;
        let name = text(Slot::Name).trim();
        let name = (!name.is_empty())
            .then(|| RouteName::new(name))
            .transpose()
            .map_err(|problem| {
                let problem = explain_text(problem, "profiles.name_empty", cx);
                (Slot::Name, problem)
            })?;
        Ok(RouteCreate {
            name,
            way,
            password,
        })
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        cx.notify();
        let request = match self.request(cx) {
            Ok(request) => request,
            Err(problem) => {
                self.focus(problem.0, window, cx);
                self.problem = Some(problem);
                return;
            }
        };
        self.busy = true;
        self.problem = None;
        let answer = Ui::global(cx).core.call(request);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match answer {
                    Ok(card) => {
                        // The next one is likely to be of the same kind.
                        let kind = this.draft.kind;
                        this.fill(Draft::new(kind), window, cx);
                        cx.emit(Filled::Added(card.id));
                    }
                    // Nothing but the name may be refused after all that was looked at here.
                    Err(error) => {
                        this.problem = Some((Slot::Name, window::explain(&error, cx)));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The kinds of the group, all in sight.
    fn kinds(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let kinds = self.group().kinds();
        if kinds.len() < 2 {
            return None;
        }
        let answers = kinds.iter().map(|&kind| {
            let this = cx.entity();
            let label = if kind == Kind::Any {
                i18n::text("proxies.any_kind", cx)
            } else {
                kind.name().into()
            };
            Choice::new(label, kind == self.draft.kind, move |window, cx| {
                this.update(cx, |this, cx| this.turn_into(kind, window, cx));
            })
        });
        let answers: Vec<_> = answers.collect();
        let id = match self.group() {
            Group::Vpn => "new-vpn-kind",
            _ => "new-proxy-kind",
        };
        let choices = Choices::new(id, i18n::text("proxies.kind", cx), answers);
        let row = div().flex().flex_none().child(choices.wide().tight());
        Some(row.into_any_element())
    }

    /// How to fill all the fields at once, or what Tor is.
    fn about(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let (key, button) = match self.draft.kind {
            Kind::Tor => {
                return card::note(i18n::text("proxies.about.tor", cx), cx).into_any_element();
            }
            kind if kind.is_tunnel() => {
                let label = i18n::text("proxies.file.choose", cx);
                let press = move |window: &mut Window, cx: &mut App| {
                    this.update(cx, |_, cx| Self::choose_file(window, cx));
                };
                let button = Action::new("new-from-file", label, ActionLook::Nested, press);
                ("file", button.icon(Icon::Folder))
            }
            kind => {
                let label = i18n::text("proxies.paste_all", cx);
                let press = move |window: &mut Window, cx: &mut App| {
                    let text = cx.read_from_clipboard().and_then(|item| item.text());
                    let text = text.unwrap_or_default();
                    this.update(cx, |this, cx| this.take_text(&text, window, cx));
                };
                let button = Action::new("new-from-line", label, ActionLook::Nested, press);
                let key = match kind.group() {
                    Group::Proxy => "line",
                    _ => "link",
                };
                (key, button.icon(Icon::Paste))
            }
        };
        let text = i18n::text(&format!("proxies.about.{key}"), cx);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(14.))
            .pl(metrics::FIELD_SPACE)
            .pr(px(10.))
            .py(px(10.))
            .rounded(metrics::RADIUS)
            .bg(tokens(cx).bg.field)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_role(TextRole::Small)
                    .text_color(tokens(cx).text.secondary)
                    .child(text),
            )
            .child(button.small())
            .into_any_element()
    }

    fn small(text: SharedString, cx: &App) -> AnyElement {
        div()
            .flex_none()
            .text_role(TextRole::Small)
            .text_color(tokens(cx).text.tertiary)
            .child(text)
            .into_any_element()
    }

    /// A field to write in.
    fn field(&self, slot: Slot, cx: &mut Context<Self>) -> Option<AnyElement> {
        let name = i18n::text(&format!("proxies.slot.{}", self.key(slot)), cx);
        let problem = self.problem.as_ref().filter(|(at, _)| *at == slot);
        let row = FormRow::new(name.clone()).problem(problem.map(|(_, text)| text.clone()));
        if let Some((_, state)) = self.texts.iter().find(|(at, _)| *at == slot) {
            let row = row.stacked().child(TextArea::new(state, name));
            return Some(row.into_any_element());
        }
        let (_, state) = self.lines.iter().find(|(at, _)| *at == slot)?;
        let mut field = TextField::new(state, name);
        if slot.is_secret() {
            let names = ["password.show", "password.hide"];
            field = field.secret(names.map(|name| i18n::text(name, cx)));
        }
        if slot == Slot::Host {
            // People paste the whole line here, and it is clear what they mean by that.
            let this = cx.entity();
            field = field.on_paste(move |text, window, cx| {
                this.update(cx, |this, cx| this.take_paste(text, window, cx))
            });
        }
        Some(row.child(field).into_any_element())
    }

    fn menu(
        id: &'static str,
        name: &str,
        value: SharedString,
        entries: Entries,
        cx: &App,
    ) -> AnyElement {
        let name = i18n::text(name, cx);
        let button = MenuButton::new(id, name.clone(), chosen(value, None), entries);
        FormRow::new(name).child(button).into_any_element()
    }

    fn cipher(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let present = self.draft.cipher;
        let entries = entries::ciphers(present, move |cipher, _, cx| {
            this.update(cx, |this, cx| {
                this.change(cx, |draft| draft.cipher = cipher);
            });
        });
        let value = present.name().into();
        Self::menu("new-cipher", "proxies.cipher", value, entries, cx)
    }

    fn transport(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let (present, offered) = (self.draft.transport, self.draft.transports());
        let entries: Entries = Rc::new(move |_| {
            let entry = |&transport: &Transport| {
                let this = this.clone();
                MenuEntry::item(transport.name(), move |window, cx| {
                    this.update(cx, |this, cx| {
                        this.change(cx, |draft| draft.transport = transport);
                        this.tell_hints(window, cx);
                    });
                })
                .chosen(transport == present)
            };
            offered.iter().map(entry).collect()
        });
        let value = present.name().into();
        Self::menu("new-transport", "proxies.transport", value, entries, cx)
    }

    fn shield(&self, cx: &mut Context<Self>) -> AnyElement {
        let answers = self.draft.shields().iter().map(|&shield| {
            let this = cx.entity();
            let label = match shield {
                Shield::Reality => "Reality".into(),
                Shield::Tls => "TLS".into(),
                Shield::Open => i18n::text("proxies.shield.open", cx),
            };
            Choice::new(label, shield == self.draft.shield, move |_, cx| {
                this.update(cx, |this, cx| {
                    this.change(cx, |draft| draft.hide_behind(shield));
                });
            })
        });
        let answers: Vec<_> = answers.collect();
        let name = i18n::text("proxies.shield.title", cx);
        let choices = Choices::new("new-shield", name.clone(), answers).wide();
        FormRow::new(name).child(choices).into_any_element()
    }

    /// Two answers to one question.
    fn either(
        id: &'static str,
        title: &str,
        [first, second]: [&str; 2],
        is_second: bool,
        choose: fn(&mut Draft, bool),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let answers = [(false, first), (true, second)].map(|(answer, label)| {
            let this = cx.entity();
            Choice::new(i18n::text(label, cx), answer == is_second, move |_, cx| {
                this.update(cx, |this, cx| {
                    this.change(cx, |draft| choose(draft, answer));
                });
            })
        });
        let name = i18n::text(title, cx);
        let choices = Choices::new(id, name.clone(), answers).wide();
        FormRow::new(name).child(choices).into_any_element()
    }

    /// Where to come out of Tor, and how to come in.
    fn tor(&self, cx: &mut Context<Self>) -> [AnyElement; 3] {
        let tor = &self.draft.tor;
        let this = cx.entity();
        let countries = entries::countries(tor.country.clone(), move |country, _, cx| {
            this.update(cx, |this, cx| {
                this.change(cx, |draft| draft.tor.country = country);
            });
        });
        let this = cx.entity();
        let bridges = entries::bridges(tor.bridges, move |bridges, window, cx| {
            this.update(cx, |this, cx| {
                this.change(cx, |draft| draft.tor.bridges = bridges);
                if bridges == Bridges::Own {
                    this.focus(Slot::Bridges, window, cx);
                }
            });
        });
        let country = words::tor_country(tor, cx);
        let way_in = words::bridges(tor.bridges, cx);
        [
            Self::menu(
                "new-tor-country",
                "proxies.tor.country",
                country,
                countries,
                cx,
            ),
            Self::menu(
                "new-tor-bridges",
                "proxies.tor.bridges",
                way_in,
                bridges,
                cx,
            ),
            div()
                .pl(metrics::FORM_NAME)
                .child(Self::small(i18n::text("proxies.about.bridges", cx), cx))
                .into_any_element(),
        ]
    }

    /// Everything to fill in and to choose, in the order a provider tells it.
    fn rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        if self.draft.kind == Kind::Tor {
            rows.extend(self.tor(cx));
        }
        let has_servers = !self.draft.transports().is_empty();
        for slot in self.draft.slots() {
            // What decides about the fields after it stands before them.
            if slot == Slot::Password && self.draft.kind == Kind::Shadowsocks {
                rows.push(self.cipher(cx));
            }
            if slot == Slot::Name && self.draft.kind == Kind::Https {
                rows.push(Self::either(
                    "new-certificate",
                    "proxies.certificate.title",
                    ["proxies.certificate.check", "proxies.certificate.any"],
                    self.draft.insecure,
                    |draft, any| draft.insecure = any,
                    cx,
                ));
            }
            if slot == Slot::Name && self.draft.can_have_vision() {
                rows.push(Self::either(
                    "new-vision",
                    "proxies.vision.title",
                    ["proxies.vision.off", "proxies.vision.on"],
                    self.draft.vision,
                    |draft, vision| draft.vision = vision,
                    cx,
                ));
            }
            rows.extend(self.field(slot, cx));
            let is_secret = matches!(slot, Slot::Id | Slot::Password);
            if is_secret && has_servers {
                rows.push(self.shield(cx));
                rows.push(self.transport(cx));
            }
        }
        rows
    }
}

impl Render for Fields {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let press = if self.busy { "adding" } else { "add_and_check" };
        let press = i18n::text(&format!("proxies.{press}"), cx);
        let add = Action::new("add-proxy", press, ActionLook::Main, move |window, cx| {
            this.update(cx, |this, cx| this.add(window, cx));
        });
        let any = (self.draft.kind == Kind::Any)
            .then(|| Self::small(i18n::text("proxies.about.any", cx), cx));
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                card::body("new-proxy-fields")
                    .children(self.kinds(cx))
                    .children(any)
                    .child(self.about(cx))
                    .children(self.rows(cx)),
            )
            .child(card::foot().child(add.wide()))
    }
}
