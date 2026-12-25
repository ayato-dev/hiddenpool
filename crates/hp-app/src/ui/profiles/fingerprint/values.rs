//! The values of a fingerprint, each in a row of its own.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, SharedString, Styled as _, Window, div, px,
};
use hp_domain::ProfileId;
use hp_domain::identity::{Geolocation, Machine, OsFamily, WebRtc};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::form::{FieldButton, FormRow};
use hp_ui::components::menu::{Entries, MenuButton, MenuEntry};
use hp_ui::{TextRole, TextStyled as _, tokens};

use super::parts::{List, Parts, edit, part};
use super::typed::{self, Purpose};
use super::words::{self, text};
use crate::ui::choose::{Offer, Section};
use crate::ui::profiles::chosen;

/// What the rows are made from.
pub struct Values<'a> {
    pub id: ProfileId,
    /// How the browser introduces itself.
    pub user_agent: &'a str,
    /// The browser is open, so it can only be looked at.
    pub is_open: bool,
    pub parts: Parts<'a>,
}

impl Values<'_> {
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
                .text_color(tokens(self.parts.cx).text.secondary)
                .child(text(name, self.parts.cx));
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
        let mut rows: Vec<_> = self.parts.model().into_iter().collect();
        rows.push(self.parts.system());
        rows.push(self.agent());
        rows
    }

    /// How the browser introduces itself. A press opens a window to write it in.
    fn agent(&self) -> AnyElement {
        let shown = self.user_agent.to_owned();
        if self.parts.is_fixed {
            return self.parts.told("agent", shown.into());
        }
        let (id, name) = (self.id, text("agent", self.parts.cx));
        let purpose = Purpose::Agent {
            present: shown.clone(),
            is_own: self.parts.identity.user_agent.is_some(),
        };
        let press = move |window: &mut Window, cx: &mut App| {
            typed::open(id, purpose.clone(), window, cx);
        };
        FormRow::new(name)
            .child(FieldButton::new("fingerprint-agent", shown, press))
            .into_any_element()
    }

    fn hardware(&self) -> Vec<AnyElement> {
        let mut rows = self.parts.hardware();
        rows.push(self.fonts());
        rows
    }

    fn fonts(&self) -> AnyElement {
        let is_chrome = matches!(self.parts.identity.machine, Machine::AliasMode { .. });
        let (Machine::Camoucat { fonts, .. } | Machine::AliasMode { fonts, .. }) =
            &self.parts.identity.machine;
        let shown = if !fonts.is_empty() {
            fonts.len().to_string().into()
        } else if is_chrome {
            self.parts.drawn()
        } else {
            text("as_computer", self.parts.cx)
        };
        self.parts.told("fonts", shown)
    }

    /// The language, the time zone and what follows them.
    fn place(&self) -> Vec<AnyElement> {
        let (identity, choices) = (self.parts.identity, self.parts.choices);
        let cx = self.parts.cx;
        let geo = identity.geo.as_ref();
        let as_computer = || text("as_computer", cx);
        let tag = geo.and_then(|geo| geo.languages.first()).cloned();
        let shown = tag.as_deref().map(|tag| words::language(tag, cx));
        let languages = List {
            has_choice: choices.languages.len() > 1,
            current: tag,
            sections: {
                let choices = Rc::clone(choices);
                Rc::new(move |cx| {
                    let mut one = section(&choices.languages, |tag| words::language(tag, cx));
                    one.offers.sort_by(|one, other| one.label.cmp(&other.label));
                    vec![one]
                })
            },
            change: Rc::new(|tag| Some(edit(|edit| edit.language = Some(tag.to_owned())))),
        };
        let mut rows = vec![self.parts.list(
            "fingerprint-language",
            "languages",
            shown.unwrap_or_else(as_computer),
            self.is_open,
            languages,
        )];
        let zone = geo.map(|geo| geo.time_zone.clone());
        let shown = zone.as_deref().map(words::time_zone);
        let zones = List {
            has_choice: choices.time_zones.len() > 1,
            current: zone,
            sections: {
                let choices = Rc::clone(choices);
                Rc::new(move |_| vec![section(&choices.time_zones, words::time_zone)])
            },
            change: Rc::new(|zone| Some(edit(|edit| edit.time_zone = Some(zone.to_owned())))),
        };
        rows.push(self.parts.list(
            "fingerprint-zone",
            "time_zone",
            shown.unwrap_or_else(as_computer),
            self.is_open,
            zones,
        ));
        rows.push(self.geolocation());
        if identity.has_own_place && !self.is_open {
            let save = Rc::clone(&self.parts.save);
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
        let cx = self.parts.cx;
        let own = self.parts.identity.geolocation(OsFamily::HERE);
        let shown = words::geolocation(own, cx);
        if self.is_open || !self.parts.choices.geolocation {
            return self.parts.told("geolocation", shown);
        }
        let (save, id) = (Rc::clone(&self.parts.save), self.id);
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
        let (parts, identity, cx) = (&self.parts, self.parts.identity, self.parts.cx);
        let ways = [false, true].map(|own| {
            let change = part(|parts| parts.noise = Some(own));
            (words::noise(own, cx), identity.noise == own, change)
        });
        let shown = words::noise(identity.noise, cx);
        let is_chrome = matches!(identity.machine, Machine::AliasMode { .. });
        let mut rows = vec![if is_chrome {
            let ways = ways.into();
            parts.menu("fingerprint-noise", "noise", shown, parts.is_fixed, ways)
        } else {
            parts.told("noise", text("noise_firefox", cx))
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
        rows.push(parts.menu("fingerprint-webrtc", "webrtc", shown, self.is_open, modes));
        rows
    }
}

/// A list of one kind of values.
fn section(values: &[String], words: impl Fn(&str) -> SharedString) -> Section {
    let offer = |value: &String| Offer {
        value: value.clone(),
        label: words(value),
        sign: None,
        note: None,
    };
    Section {
        title: None,
        offers: values.iter().map(offer).collect(),
    }
}
