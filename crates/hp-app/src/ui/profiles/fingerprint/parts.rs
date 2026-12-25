//! The parts of a device, each in a row of its own. The page of a fingerprint and the page where a
//! device is put together have the same ones.

use std::rc::Rc;

use gpui_kit::{AnyElement, App, IntoElement as _, ParentElement as _, SharedString, Window};
use hp_domain::identity::{Choices, DeviceKind, DeviceParts, Gpu, Identity, IdentityEdit, Machine};
use hp_domain::profile::EngineId;
use hp_ui::components::form::{FieldButton, FormRow};
use hp_ui::components::menu::{Entries, MenuButton, MenuEntry};

use super::words::{self, text};
use crate::ui::choose::{self, Offer, Section};
use crate::ui::i18n;
use crate::ui::profiles::models::{self, Pick};
use crate::ui::profiles::{chosen, engine_name};

/// Saves a change made by hand.
pub type Save = Rc<dyn Fn(IdentityEdit, &mut Window, &mut App)>;
/// Takes another device from the list of the ready ones and the presets.
pub type Take = Rc<dyn Fn(Pick, &mut Window, &mut App)>;

/// Makes the offers of a list.
type Sections = Rc<dyn Fn(&App) -> Vec<Section>>;
/// The change a value of a list stands for.
type Change = Rc<dyn Fn(&str) -> Option<IdentityEdit>>;
/// A value in a menu: its words, whether it is the present one, and the change to it.
type Offered = (SharedString, bool, IdentityEdit);

pub fn edit(change: impl FnOnce(&mut IdentityEdit)) -> IdentityEdit {
    let mut edit = IdentityEdit::default();
    change(&mut edit);
    edit
}

pub fn part(change: impl FnOnce(&mut DeviceParts)) -> IdentityEdit {
    edit(|edit| change(&mut edit.parts))
}

/// Offers of a list with a search. Made when it opens, and not with every picture of the page.
pub struct List {
    /// Whether there is anything to choose from.
    pub has_choice: bool,
    pub current: Option<String>,
    pub sections: Sections,
    /// What the chosen value changes.
    pub change: Change,
}

/// What the rows are made from.
pub struct Parts<'a> {
    pub engine: &'a EngineId,
    pub identity: &'a Identity,
    /// Lists take it along until they open.
    pub choices: &'a Rc<Choices>,
    /// The values can only be looked at.
    pub is_fixed: bool,
    pub save: Save,
    pub take: Take,
    pub cx: &'a App,
}

impl Parts<'_> {
    /// A row nobody can change.
    pub fn told(&self, name: &str, value: SharedString) -> AnyElement {
        FormRow::told(text(name, self.cx), value).into_any_element()
    }

    /// A row with a menu, or only told when there is nothing to choose from.
    pub fn menu(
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
    pub fn list(
        &self,
        id: &'static str,
        name: &str,
        shown: SharedString,
        is_fixed: bool,
        list: List,
    ) -> AnyElement {
        if is_fixed || !list.has_choice {
            return self.told(name, shown);
        }
        let name = text(name, self.cx);
        let (save, title) = (Rc::clone(&self.save), name.clone());
        let press = move |window: &mut Window, cx: &mut App| {
            let (save, change) = (Rc::clone(&save), Rc::clone(&list.change));
            let choose = move |value: String, window: &mut Window, cx: &mut App| {
                if let Some(edit) = change(&value) {
                    save(edit, window, cx);
                }
            };
            let (sections, current) = ((list.sections)(cx), list.current.as_deref());
            choose::open_sections(title.clone(), sections, None, current, choose, window, cx);
        };
        FormRow::new(name)
            .child(FieldButton::new(id, shown, press))
            .into_any_element()
    }

    /// Which ready device it is.
    pub fn model(&self) -> Option<AnyElement> {
        let device = self.identity.device.as_ref();
        let models = &self.choices.models;
        if device.is_none() && !models::has_some(models, self.engine, self.cx) {
            return None;
        }
        let named = device.and_then(|device| {
            let pick = Pick::Model(device.model.clone());
            let name = models::name(&pick, models, self.cx)?;
            Some((pick, name))
        });
        let (current, shown) = match (named, device) {
            (Some((pick, name)), _) => (Some(pick), name),
            // Put together by chance or by hand.
            (None, Some(_)) => (None, text("own_model", self.cx)),
            (None, None) => (None, text("as_computer", self.cx)),
        };
        if self.is_fixed || !models::has_some(models, self.engine, self.cx) {
            return Some(self.told("model", shown));
        }
        let (choices, engine) = (Rc::clone(self.choices), self.engine.clone());
        let take = Rc::clone(&self.take);
        let press = move |window: &mut Window, cx: &mut App| {
            let take = Rc::clone(&take);
            let pick = move |pick: Pick, window: &mut Window, cx: &mut App| take(pick, window, cx);
            let models = &choices.models;
            models::open(models, &engine, current.as_ref(), false, pick, window, cx);
        };
        let field = FieldButton::new("fingerprint-model", shown, press);
        let row = FormRow::new(text("model", self.cx)).child(field);
        Some(row.into_any_element())
    }

    pub fn system(&self) -> AnyElement {
        let os = &self.identity.os;
        let systems = self.choices.systems.iter().map(|version| {
            let mut other = os.clone();
            other.version.clone_from(version);
            let change = part(|parts| parts.system = Some(version.clone()));
            (words::system(&other), *version == os.version, change)
        });
        let systems = systems.collect();
        let shown = words::system(os);
        self.menu(
            "fingerprint-system",
            "system",
            shown,
            self.is_fixed,
            systems,
        )
    }

    /// The processor, the card, the memory and the screen, and what is plugged in.
    pub fn hardware(&self) -> Vec<AnyElement> {
        let mut rows = vec![self.processor(), self.card()];
        rows.extend(self.memory());
        rows.push(self.screen());
        rows.extend(self.outside());
        rows
    }

    /// What is shown for a part nobody has chosen: as this computer, the browser draws it.
    pub fn drawn(&self) -> SharedString {
        let browser = engine_name(self.engine);
        i18n::text_with("profiles.fingerprint.drawn", "browser", &browser, self.cx)
    }

    /// A row of numbers. 0 stands for what the browser decides.
    fn numbers(
        &self,
        id: &'static str,
        name: &str,
        present: Option<u16>,
        values: &[u16],
        words: fn(u16, &App) -> SharedString,
        change: fn(&mut DeviceParts, u16),
    ) -> AnyElement {
        let cx = self.cx;
        let may_draw = self.identity.device.is_none() && *self.engine == EngineId::ALIASMODE;
        let itself = may_draw.then(|| {
            let edit = part(|parts| change(parts, 0));
            (self.drawn(), present.is_none(), edit)
        });
        let values = values.iter().map(|value| {
            let edit = part(|parts| change(parts, *value));
            (words(*value, cx), present == Some(*value), edit)
        });
        let offers = itself.into_iter().chain(values).collect();
        let shown = present.map_or_else(|| self.drawn(), |value| words(value, cx));
        self.menu(id, name, shown, self.is_fixed, offers)
    }

    fn processor(&self) -> AnyElement {
        let cores = match self.identity.machine {
            Machine::Camoucat { cores, .. } => Some(cores),
            Machine::AliasMode { cores, .. } => cores,
        };
        self.numbers(
            "fingerprint-cores",
            "cpu",
            cores,
            &self.choices.cores,
            words::cores,
            |parts, count| parts.cores = Some(count),
        )
    }

    /// `None`: this browser tells nobody of it.
    fn memory(&self) -> Option<AnyElement> {
        let Machine::AliasMode { memory, .. } = self.identity.machine else {
            return None;
        };
        let is_told = self.identity.kind() != DeviceKind::Iphone;
        is_told.then(|| {
            self.numbers(
                "fingerprint-memory",
                "memory",
                memory,
                &self.choices.memory,
                words::gigabytes,
                |parts, size| parts.memory = Some(size),
            )
        })
    }

    fn card(&self) -> AnyElement {
        let Some(device) = &self.identity.device else {
            return self.told("gpu", text("as_computer", self.cx));
        };
        let choices = Rc::clone(self.choices);
        let count = choices.gpus.len() + choices.other_gpus.len();
        let list = List {
            has_choice: count > 1,
            current: Some(device.gpu.renderer.clone()),
            sections: {
                let choices = Rc::clone(&choices);
                Rc::new(move |cx| cards(&choices, cx))
            },
            change: Rc::new(move |renderer| {
                let mut all = choices.gpus.iter().chain(&choices.other_gpus);
                let gpu = all.find(|gpu| gpu.renderer == renderer)?.clone();
                Some(part(|parts| parts.gpu = Some(gpu)))
            }),
        };
        let shown = device.gpu.name().to_owned().into();
        self.list("fingerprint-gpu", "gpu", shown, self.is_fixed, list)
    }

    fn screen(&self) -> AnyElement {
        let present = self.identity.screen;
        let shown = present.map_or_else(|| text("as_computer", self.cx), words::size);
        // The largest first.
        let screens = self.choices.screens.iter().rev().map(|screen| {
            let change = part(|parts| parts.screen = Some(*screen));
            (words::size(*screen), present == Some(*screen), change)
        });
        let screens = screens.collect();
        self.menu(
            "fingerprint-screen",
            "screen",
            shown,
            self.is_fixed,
            screens,
        )
    }

    /// What only a device that is not this computer tells of.
    fn outside(&self) -> Vec<AnyElement> {
        let (cx, is_fixed) = (self.cx, self.is_fixed);
        let Some(device) = &self.identity.device else {
            return Vec::new();
        };
        let densities = self.choices.densities.iter().map(|density| {
            let change = part(|parts| parts.density = Some(*density));
            let is_chosen = *density == device.density;
            (words::density(*density, cx), is_chosen, change)
        });
        let densities = densities.collect();
        let shown = words::density(device.density, cx);
        let mut rows =
            vec![self.menu("fingerprint-density", "density", shown, is_fixed, densities)];
        // Firefox does not tell of it.
        if *self.engine == EngineId::ALIASMODE {
            let charges = [0, 20, 40, 60, 80, 100].map(|charge: u8| {
                let some = (charge != 0).then_some(charge);
                let change = part(|parts| parts.battery = Some(charge));
                (words::battery(some, cx), device.battery == some, change)
            });
            let shown = words::battery(device.battery, cx);
            let charges = charges.into();
            rows.push(self.menu("fingerprint-battery", "battery", shown, is_fixed, charges));
        }
        let counts = |id, name, present: u8, change: fn(&mut DeviceParts, u8)| {
            let offers = [0, 1, 2, 3].map(|count: u8| {
                let edit = part(|parts| change(parts, count));
                (words::count(count, cx), count == present, edit)
            });
            self.menu(id, name, words::count(present, cx), is_fixed, offers.into())
        };
        rows.push(counts(
            "fingerprint-cameras",
            "cameras",
            device.cameras,
            |parts, count| parts.cameras = Some(count),
        ));
        rows.push(counts(
            "fingerprint-microphones",
            "microphones",
            device.microphones,
            |parts, count| parts.microphones = Some(count),
        ));
        rows
    }
}

/// Those sold with the present processor, and under a heading those that bring another one.
fn cards(choices: &Choices, cx: &App) -> Vec<Section> {
    let offer = |gpu: &Gpu| Offer {
        value: gpu.renderer.clone(),
        label: gpu.name().to_owned().into(),
        sign: None,
        note: None,
    };
    let section = |title, gpus: &[Gpu]| Section {
        title,
        offers: gpus.iter().map(offer).collect(),
    };
    let others = text("other_gpus", cx);
    vec![
        section(None, &choices.gpus),
        section(Some(others), &choices.other_gpus),
    ]
}
