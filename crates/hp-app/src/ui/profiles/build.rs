//! The page where a device is put together out of its parts (07 §3.10). What goes with what is known
//! to the core alone: it answers every change with the whole device and with what each part may be
//! changed to.

use std::rc::Rc;

use gpui_kit::{
    App, Context, EventEmitter, IntoElement, ParentElement as _, Render, Styled as _, Window, div,
};
use hp_domain::command::fingerprints::{DeviceBuild, DeviceBuildOutput};
use hp_domain::identity::{Choices, DeviceParts, Identity, IdentityEdit};
use hp_domain::profile::EngineId;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::{Icon, TextRole, TextStyled as _, metrics};

use super::fingerprint::parts::{Parts, Save, Take, part};
use super::fingerprint::words::text;
use super::models::Pick;
use super::presets::{self, Source};
use super::{device, entries, send};
use crate::ui::card;

/// The person is done with this device.
pub struct Built(pub DeviceParts);

/// The device as the core has put it together.
struct Shown {
    parts: DeviceParts,
    identity: Identity,
    choices: Rc<Choices>,
}

impl From<DeviceBuildOutput> for Shown {
    fn from(output: DeviceBuildOutput) -> Self {
        Self {
            parts: output.parts,
            identity: output.identity,
            choices: Rc::new(output.choices),
        }
    }
}

pub struct Build {
    engine: EngineId,
    shown: Option<Shown>,
}

impl EventEmitter<Built> for Build {}

impl Build {
    /// Starts from this device.
    pub fn new(engine: EngineId, so_far: DeviceParts, cx: &mut Context<Self>) -> Self {
        let this = Self {
            engine,
            shown: None,
        };
        this.step(DeviceParts::default(), so_far, cx);
        this
    }

    fn step(&self, so_far: DeviceParts, change: DeviceParts, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let request = DeviceBuild {
            engine: self.engine.clone(),
            so_far,
            change,
        };
        send(request, cx, move |built, _, cx| {
            // The page may be closed by now.
            let _ = this.update(cx, |this, cx| {
                this.shown = Some(built.into());
                cx.notify();
            });
        });
    }

    fn change(&self, change: DeviceParts, cx: &mut Context<Self>) {
        if let Some(shown) = &self.shown {
            self.step(shown.parts.clone(), change, cx);
        }
    }

    fn save(cx: &mut Context<Self>) -> Save {
        let this = cx.weak_entity();
        Rc::new(move |edit: IdentityEdit, _, cx| {
            let _ = this.update(cx, |this, cx| this.change(edit.parts, cx));
        })
    }

    /// Goes on from a ready device or from a preset.
    fn take(cx: &mut Context<Self>) -> Take {
        let this = cx.weak_entity();
        Rc::new(move |pick, _, cx| {
            let parts = match pick {
                Pick::Any => return,
                Pick::Model(code) => part(|parts| parts.model = Some(code)).parts,
                Pick::Preset(id) => {
                    let Some(preset) = entries::lists(cx).preset(id) else {
                        return;
                    };
                    preset.parts.clone()
                }
            };
            let _ = this.update(cx, |this, cx| this.change(parts, cx));
        })
    }
}

impl Render for Build {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(shown) = &self.shown else {
            return div().into_any_element();
        };
        let kind = shown.identity.kind();
        let save = Self::save(cx);
        let choose = {
            let save = Rc::clone(&save);
            move |kind, window: &mut Window, cx: &mut App| {
                save(part(|parts| parts.device = Some(kind)), window, cx);
            }
        };
        let tiles = device::tiles("build-device", &self.engine, kind, choose, cx);
        let rows = Parts {
            engine: &self.engine,
            identity: &shown.identity,
            choices: &shown.choices,
            is_fixed: false,
            save,
            take: Self::take(cx),
            cx,
        };
        let source = Source::Built {
            engine: self.engine.clone(),
            parts: Box::new(shown.parts.clone()),
        };
        let keep = Action::new(
            "build-preset",
            presets::text("save", cx),
            ActionLook::Quiet,
            move |window, cx| presets::save(source.clone(), window, cx),
        );
        let (this, parts) = (cx.entity(), shown.parts.clone());
        let done = Action::new(
            "build-done",
            text("apply", cx),
            ActionLook::Main,
            move |_, cx| {
                let parts = parts.clone();
                this.update(cx, |_, cx| cx.emit(Built(parts)));
            },
        );
        let about = card::words(device::about(kind, cx), cx);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                card::body("build")
                    .child(div().flex().flex_none().child(tiles))
                    .child(
                        about
                            .flex_none()
                            .pb(metrics::LINE_SPACE)
                            .text_role(TextRole::Small),
                    )
                    .children(rows.model())
                    .child(rows.system())
                    .children(rows.hardware()),
            )
            .child(
                card::foot()
                    .child(keep.icon(Icon::Bookmark).wide())
                    .child(done.wide()),
            )
            .into_any_element()
    }
}
