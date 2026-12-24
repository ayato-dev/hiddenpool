//! The values of a fingerprint, each in a row of its own.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, SharedString, Styled as _, Window, div, px,
};
use hp_domain::ProfileId;
use hp_domain::command::fingerprints::FingerprintOutput;
use hp_domain::identity::{DeviceKind, Geolocation, IdentityEdit, Machine, OsFamily, WebRtc};
use hp_domain::profile::EngineId;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::form::{FieldButton, FormRow};
use hp_ui::components::menu::{Entries, MenuButton, MenuEntry};
use hp_ui::{TextRole, TextStyled as _, tokens};

use super::typed::{self, Purpose};
use super::words::{self, text};
use crate::ui::choose::{self, Offer};
use crate::ui::profiles::{chosen, engine_name};

/// Saves a change made by hand.
pub type Save = Rc<dyn Fn(IdentityEdit, &mut Window, &mut App)>;

/// A value in a menu: its words, whether it is the present one, and the change to it.
type Offered = (SharedString, bool, IdentityEdit);

fn edit(change: impl FnOnce(&mut IdentityEdit)) -> IdentityEdit {
    let mut edit = IdentityEdit::default();
    change(&mut edit);
    edit
}

/// What the rows are made from.
pub struct Values<'a> {
    pub id: ProfileId,
    pub output: &'a FingerprintOutput,
    /// The browser is open, so it can only be looked at.
    pub is_open: bool,
    /// The next start draws another device: its values are not worth changing.
    pub is_fleeting: bool,
    pub save: Save,
    pub cx: &'a App,
}

impl Values<'_> {
    fn is_fixed(&self) -> bool {
        self.is_open || self.is_fleeting
    }

    /// A row nobody can change.
    fn told(&self, name: &str, value: SharedString) -> AnyElement {
        FormRow::told(text(name, self.cx), value).into_any_element()
    }

    /// A row with a menu, or only told when there is nothing to choose from.
    fn menu(
        &self,
        id: &'static str,
        name: &str,
        value: SharedString,
        is_fixed: bool,
        offers: Vec<Offered>,
    ) -> AnyElement {
        if is_fixed || offers.len() < 2 {
            return self.told(name, value);
        }
        let name = text(name, self.cx);
        let save = Rc::clone(&self.save);
        let entries: Entries = Rc::new(move |_| {
            let entry = |(label, is_chosen, edit): &Offered| {
                let (save, edit) = (Rc::clone(&save), edit.clone());
                MenuEntry::item(label.clone(), move |window, cx| {
                    save(edit.clone(), window, cx);
                })
                .chosen(*is_chosen)
            };
            offers.iter().map(entry).collect()
        });
        FormRow::new(name.clone())
            .child(MenuButton::new(id, name, chosen(value, None), entries))
            .into_any_element()
    }

    /// A row that opens a list with a search.
    fn list(
        &self,
        id: &'static str,
        name: &str,
        shown: SharedString,
        is_fixed: bool,
        current: Option<String>,
        offers: Vec<(Offer, IdentityEdit)>,
    ) -> AnyElement {
        if is_fixed || offers.len() < 2 {
            return self.told(name, shown);
        }
        let name = text(name, self.cx);
        let (save, title) = (Rc::clone(&self.save), name.clone());
        let offers = Rc::new(offers);
        let press = move |window: &mut Window, cx: &mut App| {
            let (save, known) = (Rc::clone(&save), Rc::clone(&offers));
            let choose = move |value: String, window: &mut Window, cx: &mut App| {
                if let Some((_, edit)) = known.iter().find(|(offer, _)| offer.value == value) {
                    save(edit.clone(), window, cx);
                }
            };
            let offers = offers.iter().map(|(offer, _)| offer.clone()).collect();
            choose::open(title.clone(), offers, current.clone(), choose, window, cx);
        };
        FormRow::new(name)
            .child(FieldButton::new(id, shown, press))
            .into_any_element()
    }

    /// A row that opens a window to type in.
    fn typed(
        &self,
        name: &str,
        shown: SharedString,
        is_fixed: bool,
        purpose: Purpose,
    ) -> AnyElement {
        if is_fixed {
            return self.told(name, shown);
        }
        let id = self.id;
        FormRow::new(text(name, self.cx))
            .child(FieldButton::new(purpose.id(), shown, move |window, cx| {
                typed::open(id, purpose.clone(), window, cx);
            }))
            .into_any_element()
    }

    /// The groups of rows with their names.
    pub fn groups(&self) -> Vec<AnyElement> {
        let groups = [
            ("group_device", self.device()),
            ("group_hardware", self.hardware()),
            ("group_place", self.place()),
            ("group_traces", self.traces()),
        ];
        let named = groups.into_iter().map(|(name, rows)| {
            let name = div()
                .pt(px(14.))
                .pb(px(2.))
                .text_role(TextRole::BodyStrong)
                .text_color(tokens(self.cx).text.secondary)
                .child(text(name, self.cx));
            div()
                .flex()
                .flex_none()
                .flex_col()
                .gap(px(8.))
                .child(name)
                .children(rows)
                .into_any_element()
        });
        named.collect()
    }

    fn device(&self) -> Vec<AnyElement> {
        let (identity, choices) = (&self.output.identity, &self.output.choices);
        let mut rows = Vec::new();
        if let Some(device) = &identity.device {
            let named = choices
                .models
                .iter()
                .find(|model| model.code == device.model);
            // Put together by chance or by hand.
            let shown = named.map_or_else(
                || text("own_model", self.cx),
                |model| model.name.clone().into(),
            );
            let offers = choices.models.iter().map(|model| {
                let offer = Offer {
                    value: model.code.clone(),
                    label: model.name.clone().into(),
                    sign: None,
                };
                (offer, edit(|edit| edit.model = Some(model.code.clone())))
            });
            rows.push(self.list(
                "fingerprint-model",
                "model",
                shown,
                self.is_fixed(),
                Some(device.model.clone()),
                offers.collect(),
            ));
        }
        let systems = choices.systems.iter().map(|version| {
            let mut os = identity.os.clone();
            os.version.clone_from(version);
            let is_chosen = *version == identity.os.version;
            let change = edit(|edit| edit.system = Some(version.clone()));
            (words::system(&os), is_chosen, change)
        });
        let shown = words::system(&identity.os);
        let is_fixed = self.is_fixed();
        rows.push(self.menu(
            "fingerprint-system",
            "system",
            shown,
            is_fixed,
            systems.collect(),
        ));
        let agent = self.output.user_agent.clone();
        let purpose = Purpose::Agent {
            present: agent.clone(),
            is_own: identity.user_agent.is_some(),
        };
        rows.push(self.typed("agent", agent.into(), is_fixed, purpose));
        rows
    }

    fn hardware(&self) -> Vec<AnyElement> {
        let (identity, choices) = (&self.output.identity, &self.output.choices);
        let (cx, is_fixed) = (self.cx, self.is_fixed());
        let as_computer = || text("as_computer", cx);
        let mut rows = Vec::new();
        let is_phone = identity.kind().is_phone();
        match &identity.device {
            None => rows.push(self.told("gpu", as_computer())),
            // A model of a phone has only one.
            Some(device) if is_phone => {
                rows.push(self.told("gpu", device.gpu.name().to_owned().into()));
            }
            Some(device) => {
                let offers = choices.gpus.iter().map(|gpu| {
                    let offer = Offer {
                        value: gpu.renderer.clone(),
                        label: gpu.name().to_owned().into(),
                        sign: None,
                    };
                    (offer, edit(|edit| edit.gpu = Some(gpu.clone())))
                });
                rows.push(self.list(
                    "fingerprint-gpu",
                    "gpu",
                    device.gpu.name().to_owned().into(),
                    is_fixed,
                    Some(device.gpu.renderer.clone()),
                    offers.collect(),
                ));
            }
        }
        rows.extend(self.processor());
        let shown = identity.screen.map_or_else(as_computer, words::size);
        let screens = choices.screens.iter().rev().map(|screen| {
            let is_chosen = identity.screen == Some(*screen);
            (
                words::size(*screen),
                is_chosen,
                edit(|edit| edit.screen = Some(*screen)),
            )
        });
        let screens = screens.collect();
        let is_given = is_fixed || is_phone;
        rows.push(self.menu("fingerprint-screen", "screen", shown, is_given, screens));
        let Some(device) = &identity.device else {
            return rows;
        };
        let densities = choices.densities.iter().map(|density| {
            let is_chosen = *density == device.density;
            let change = edit(|edit| edit.density = Some(*density));
            (words::density(*density, cx), is_chosen, change)
        });
        let shown = words::density(device.density, cx);
        rows.push(self.menu(
            "fingerprint-density",
            "density",
            shown,
            is_fixed,
            densities.collect(),
        ));
        // Firefox does not tell of it.
        if matches!(identity.machine, Machine::AliasMode { .. }) {
            let charges = [0, 20, 40, 60, 80, 100].map(|charge: u8| {
                let some = (charge != 0).then_some(charge);
                let change = edit(|edit| edit.battery = Some(charge));
                (words::battery(some, cx), device.battery == some, change)
            });
            let shown = words::battery(device.battery, cx);
            rows.push(self.menu(
                "fingerprint-battery",
                "battery",
                shown,
                is_fixed,
                charges.into(),
            ));
        }
        let counts = |present: u8, change: fn(&mut IdentityEdit, u8)| {
            [0, 1, 2, 3].map(|count: u8| {
                let edit = edit(|edit| change(edit, count));
                (words::count(count, cx), count == present, edit)
            })
        };
        let cameras = counts(device.cameras, |edit, count| edit.cameras = Some(count));
        let shown = words::count(device.cameras, cx);
        rows.push(self.menu(
            "fingerprint-cameras",
            "cameras",
            shown,
            is_fixed,
            cameras.into(),
        ));
        let some = counts(device.microphones, |edit, count| {
            edit.microphones = Some(count);
        });
        let shown = words::count(device.microphones, cx);
        rows.push(self.menu(
            "fingerprint-microphones",
            "microphones",
            shown,
            is_fixed,
            some.into(),
        ));
        rows
    }

    /// The processor, the memory and the fonts.
    fn processor(&self) -> Vec<AnyElement> {
        let (identity, choices) = (&self.output.identity, &self.output.choices);
        let (cx, is_fixed) = (self.cx, self.is_fixed());
        let is_this = identity.device.is_none();
        let (cores, memory, fonts, is_chrome) = match &identity.machine {
            Machine::Camoucat { cores, fonts } => (Some(*cores), None, fonts, false),
            Machine::AliasMode {
                cores,
                memory,
                fonts,
            } => (*cores, *memory, fonts, true),
        };
        // As this computer, the browser draws by itself what nobody has chosen.
        let browser = engine_name(&EngineId::ALIASMODE);
        let drawn =
            crate::ui::i18n::text_with("profiles.fingerprint.drawn", "browser", &browser, cx);
        let by_itself = is_chrome && is_this;
        let offered = |values: &[u16],
                       present: Option<u16>,
                       words: fn(u16, &App) -> SharedString,
                       change: fn(&mut IdentityEdit, u16)| {
            let itself = (
                drawn.clone(),
                present.is_none(),
                edit(|edit| change(edit, 0)),
            );
            let values = values.iter().map(|value| {
                let edit = edit(|edit| change(edit, *value));
                (words(*value, cx), present == Some(*value), edit)
            });
            let itself = by_itself.then_some(itself).into_iter();
            itself.chain(values).collect::<Vec<Offered>>()
        };
        let shown = |own: Option<u16>, words: fn(u16, &App) -> SharedString| {
            own.map_or(drawn.clone(), |count| words(count, cx))
        };
        let counts = offered(&choices.cores, cores, words::cores, |edit, count| {
            edit.cores = Some(count);
        });
        let shown_cores = shown(cores, words::cores);
        let mut rows = vec![self.menu("fingerprint-cores", "cpu", shown_cores, is_fixed, counts)];
        // Safari tells nobody of it.
        if is_chrome && identity.kind() != DeviceKind::Iphone {
            let sizes = offered(&choices.memory, memory, words::gigabytes, |edit, count| {
                edit.memory = Some(count);
            });
            let shown = shown(memory, words::gigabytes);
            rows.push(self.menu("fingerprint-memory", "memory", shown, is_fixed, sizes));
        }
        let shown = if !fonts.is_empty() {
            fonts.len().to_string().into()
        } else if is_chrome {
            drawn.clone()
        } else {
            text("as_computer", cx)
        };
        rows.push(self.told("fonts", shown));
        rows
    }

    /// The language, the time zone and what follows them.
    fn place(&self) -> Vec<AnyElement> {
        let (identity, choices, cx) = (&self.output.identity, &self.output.choices, self.cx);
        let geo = identity.geo.as_ref();
        let tag = geo.and_then(|geo| geo.languages.first()).cloned();
        let languages = choices.languages.iter().map(|tag| {
            let offer = Offer {
                value: tag.clone(),
                label: words::language(tag, cx),
                sign: None,
            };
            (offer, edit(|edit| edit.language = Some(tag.clone())))
        });
        let mut languages: Vec<_> = languages.collect();
        languages.sort_by(|(one, _), (other, _)| one.label.cmp(&other.label));
        let as_computer = || text("as_computer", cx);
        let shown = tag.as_deref().map(|tag| words::language(tag, cx));
        let mut rows = vec![self.list(
            "fingerprint-language",
            "languages",
            shown.unwrap_or_else(as_computer),
            self.is_open,
            tag,
            languages,
        )];
        let zones = choices.time_zones.iter().map(|zone| {
            let offer = Offer {
                value: zone.clone(),
                label: words::time_zone(zone),
                sign: None,
            };
            (offer, edit(|edit| edit.time_zone = Some(zone.clone())))
        });
        let zone = geo.map(|geo| geo.time_zone.clone());
        let shown = zone.as_deref().map(words::time_zone);
        rows.push(self.list(
            "fingerprint-zone",
            "time_zone",
            shown.unwrap_or_else(as_computer),
            self.is_open,
            zone,
            zones.collect(),
        ));
        rows.push(self.geolocation());
        if identity.has_own_place && !self.is_open {
            let save = Rc::clone(&self.save);
            let label = text("follow", cx);
            let back = Action::new(
                "fingerprint-follow",
                label,
                ActionLook::Quiet,
                move |window, cx| {
                    save(edit(|edit| edit.has_own_place = Some(false)), window, cx);
                },
            );
            rows.push(div().flex().child(back.wide()).into_any_element());
        }
        rows
    }

    /// Where the person is, for a site that asks. A place of their own is typed.
    fn geolocation(&self) -> AnyElement {
        let cx = self.cx;
        let own = self.output.identity.geolocation(OsFamily::HERE);
        let shown = words::geolocation(own, cx);
        if self.is_open || !self.output.choices.geolocation {
            return self.told("geolocation", shown);
        }
        let (save, id) = (Rc::clone(&self.save), self.id);
        let entries: Entries = Rc::new(move |cx| {
            let entry = |answer: Geolocation| {
                let save = Rc::clone(&save);
                MenuEntry::item(words::geolocation(answer, cx), move |window, cx| {
                    save(edit(|edit| edit.geolocation = Some(answer)), window, cx);
                })
                .chosen(own == answer)
            };
            let other = MenuEntry::item(text("geolocation_other", cx), move |window, cx| {
                typed::open(id, Purpose::Point(own), window, cx);
            });
            vec![
                entry(Geolocation::Blocked),
                entry(Geolocation::Exit),
                other.chosen(matches!(own, Geolocation::At(_))),
            ]
        });
        let name = text("geolocation", cx);
        FormRow::new(name.clone())
            .child(MenuButton::new(
                "fingerprint-geolocation",
                name,
                chosen(shown, None),
                entries,
            ))
            .into_any_element()
    }

    /// By what sites could find that two profiles are one person.
    fn traces(&self) -> Vec<AnyElement> {
        let (identity, cx) = (&self.output.identity, self.cx);
        let ways = [false, true].map(|own| {
            let change = edit(|edit| edit.noise = Some(own));
            (words::noise(own, cx), identity.noise == own, change)
        });
        let shown = words::noise(identity.noise, cx);
        let is_fixed = self.is_fixed();
        let is_chrome = matches!(identity.machine, Machine::AliasMode { .. });
        let mut rows = vec![if is_chrome {
            self.menu("fingerprint-noise", "noise", shown, is_fixed, ways.into())
        } else {
            self.told("noise", text("noise_firefox", cx))
        }];
        let mut modes = vec![WebRtc::Auto, WebRtc::Connections];
        if matches!(identity.machine, Machine::Camoucat { .. }) {
            modes.push(WebRtc::Off);
        }
        let modes = modes.into_iter().map(|mode| {
            let change = edit(|edit| edit.webrtc = Some(mode));
            (words::webrtc(mode, cx), identity.webrtc == mode, change)
        });
        let shown = words::webrtc(identity.webrtc, cx);
        let modes = modes.collect();
        rows.push(self.menu("fingerprint-webrtc", "webrtc", shown, self.is_open, modes));
        rows
    }
}
