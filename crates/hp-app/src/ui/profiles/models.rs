//! The list of devices a profile can pass for: any of them first, then the presets of the person
//! and the ready ones by their makers.

use std::rc::Rc;

use gpui_kit::{App, SharedString, Window};
use hp_domain::PresetId;
use hp_domain::identity::{Model, Preset};
use hp_domain::profile::EngineId;
use hp_ui::Icon;

use super::{device, entries, presets};
use crate::ui::choose::{self, Foot, Offer, Section};
use crate::ui::i18n;

/// What is chosen in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    /// Whichever comes.
    Any,
    /// The code of a ready device.
    Model(String),
    Preset(PresetId),
}

impl Pick {
    const PRESET: &str = "preset-";

    pub fn value(&self) -> String {
        match self {
            Self::Any => String::new(),
            Self::Model(code) => code.clone(),
            Self::Preset(id) => format!("{}{id}", Self::PRESET),
        }
    }

    pub fn read(value: &str) -> Self {
        let preset = value.strip_prefix(Self::PRESET);
        match preset.and_then(|id| id.parse().ok()) {
            Some(id) => Self::Preset(id),
            None if value.is_empty() => Self::Any,
            None => Self::Model(value.to_owned()),
        }
    }
}

/// Whether there is anything in the list for this browser.
pub fn has_some(models: &[Model], engine: &EngineId, cx: &App) -> bool {
    !models.is_empty() || entries::lists(cx).presets_for(engine).next().is_some()
}

/// The presets under a heading of their own.
pub fn presets_section<'a>(presets: impl Iterator<Item = &'a Preset>, cx: &App) -> Section {
    let offer = |preset: &Preset| Offer {
        value: Pick::Preset(preset.id).value(),
        label: preset.name.to_string().into(),
        found_by: None,
        sign: None,
        note: Some(device::name(preset.parts.device.unwrap_or_default(), cx)),
    };
    Section {
        title: Some(presets::text("mine", cx)),
        offers: presets.map(offer).collect(),
    }
}

/// `own`: the device is for a new profile, so it may also be drawn, or put together there.
pub fn open(
    models: &[Model],
    engine: &EngineId,
    current: Option<&Pick>,
    own: Option<Foot>,
    on_pick: impl Fn(Pick, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let mine = presets_section(entries::lists(cx).presets_for(engine), cx);
    let edit = (!mine.offers.is_empty()).then(|| Foot {
        label: presets::text("edit", cx),
        icon: Icon::Pencil,
        run: Rc::new(presets::edit),
    });
    let any = own.is_some().then(|| Section {
        title: None,
        offers: vec![Offer {
            value: Pick::Any.value(),
            label: i18n::text("profiles.any_model", cx),
            found_by: None,
            sign: None,
            note: None,
        }],
    });
    let of_makers = models.chunk_by(|one, other| one.maker == other.maker);
    let of_makers = of_makers.map(|models| Section {
        title: models.first().map(|model| model.maker.clone().into()),
        offers: models.iter().map(offer).collect(),
    });
    let sections = any.into_iter().chain([mine]).chain(of_makers).collect();
    let title = i18n::text("profiles.fingerprint.model", cx);
    let choose = move |value: String, window: &mut Window, cx: &mut App| {
        on_pick(Pick::read(&value), window, cx);
    };
    let current = current.map(Pick::value);
    choose::open_sections(
        title,
        sections,
        own.into_iter().chain(edit).collect(),
        current.as_deref(),
        choose,
        window,
        cx,
    );
}

fn offer(model: &Model) -> Offer {
    Offer {
        value: model.code.clone(),
        label: model.name.clone().into(),
        found_by: Some(model.code.clone().into()),
        sign: None,
        note: None,
    }
}

/// What the present choice is called.
pub fn name(pick: &Pick, models: &[Model], cx: &App) -> Option<SharedString> {
    match pick {
        Pick::Any => Some(i18n::text("profiles.any_model", cx)),
        Pick::Model(code) => {
            let model = models.iter().find(|model| model.code == *code)?;
            Some(model.name.clone().into())
        }
        Pick::Preset(id) => {
            let preset = entries::lists(cx).preset(*id)?;
            Some(preset.name.to_string().into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_is_read_as_it_was_written() {
        let model = Pick::Model("SM-S911B".to_owned());
        for pick in [Pick::Any, model, Pick::Preset(PresetId::new())] {
            assert_eq!(Pick::read(&pick.value()), pick);
        }
    }
}
