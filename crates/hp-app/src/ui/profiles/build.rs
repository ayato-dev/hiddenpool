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
use hp_ui::Icon;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::form::FormGroup;

use super::fingerprint::parts::{Parts, Save, Take, part};
use super::fingerprint::words::text;
use super::models::Pick;
use super::presets::{self, Source};
use super::{device, entries};
use crate::ui::card;
use crate::ui::exchange::{self, Edits};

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
    edits: Edits,
}

impl EventEmitter<Built> for Build {}

impl Build {
    /// Starts from this device.
    pub fn new(engine: EngineId, so_far: DeviceParts, cx: &mut Context<Self>) -> Self {
        let this = Self {
            engine,
            shown: None,
            edits: Edits::default(),
        };
        this.change(so_far, cx);
        this
    }

    fn change(&self, change: DeviceParts, cx: &mut Context<Self>) {
        let request = move |this: &Self| {
            let so_far = this.shown.as_ref().map(|shown| shown.parts.clone());
            Some(DeviceBuild {
                engine: this.engine.clone(),
                so_far: so_far.unwrap_or_default(),
                change,
            })
        };
        let show = |this: &mut Self, built: DeviceBuildOutput, cx: &mut Context<Self>| {
            this.shown = Some(built.into());
            cx.notify();
        };
        exchange::tell(self.edits.make(self, request, show, cx), cx);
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
        let risk = device::risk(kind, &self.engine, cx);
        let device = rows.model().into_iter().chain([rows.system()]);
        let hardware = FormGroup::new(rows.hardware()).titled(text("group_hardware", cx));
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                card::body("build")
                    .child(div().flex().flex_none().child(tiles))
                    .children(risk.map(|risk| card::hint(risk, cx)))
                    .child(FormGroup::new(device))
                    .child(hardware),
            )
            .child(
                card::foot(cx)
                    .child(keep.icon(Icon::Bookmark).wide())
                    .child(done.wide()),
            )
            .into_any_element()
    }
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

    use gpui_kit::{AppContext as _, TestAppContext};
    use hp_domain::identity::DeviceKind;

    use super::*;
    use crate::ui::testing::Page;

    /// The core has not answered to the first change yet when the second one is made.
    #[gpui_kit::test]
    fn quick_changes_of_a_device_do_not_undo_each_other(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        let build = page.window.update(|_, cx| {
            let phone = part(|parts| parts.device = Some(DeviceKind::Android)).parts;
            cx.new(|cx| Build::new(EngineId::ALIASMODE, phone, cx))
        });
        page.settle();
        let choices = page.window.update(|_, cx| {
            let shown = build.read(cx).shown.as_ref().unwrap();
            Rc::clone(&shown.choices)
        });
        let model = choices.models.last().unwrap().code.clone();
        page.window.update(|_, cx| {
            build.update(cx, |build, cx| {
                let wanted = model.clone();
                build.change(part(|parts| parts.model = Some(wanted)).parts, cx);
                build.change(part(|parts| parts.noise = Some(true)).parts, cx);
            });
        });
        page.settle();
        page.window.update(|_, cx| {
            let parts = &build.read(cx).shown.as_ref().unwrap().parts;
            assert_eq!(
                (parts.model.as_ref(), parts.noise),
                (Some(&model), Some(true))
            );
        });
    }
}
