//! What device sites see behind a profile (07 §3.9.5): a page of its own in the window of the
//! profile. Which device it is comes first, then its values, and with them the ways to get
//! another one: drawn, pasted, or an old one again.

mod checkup;
pub mod parts;
mod typed;
mod values;
pub mod words;

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Window, div, px,
};
use hp_domain::ProfileId;
use hp_domain::command::fingerprints::{
    FingerprintGet, FingerprintOutput, FingerprintRegenerate, FingerprintRestore, FingerprintUpdate,
};
use hp_domain::command::profiles::{Changed as Count, ProfilePatch, ProfileUpdate};
use hp_domain::command::{Command, Request};
use hp_domain::identity::{Choices, DeviceKind, IdentitySeed};
use hp_domain::profile::{LaunchOptions, ProfileCard, ProfileKind};
use hp_domain::session::SessionState;
use hp_ui::components::Callback;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::menu::{Entries, MenuButton, MenuEntry};
use hp_ui::components::switch::Switch;
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::models::{self, Pick};
use super::presets::Source;
use super::store::Changed;
use super::{device, entries, presets, send};
use crate::ui::confirm::{self, Question};
use crate::ui::{Ui, card, format, i18n};
use parts::{Parts, Save, Take, part};
use typed::Purpose;
use values::Values;
use words::text;

#[cfg(all(test, feature = "test-support"))]
pub use checkup::checkup;
#[cfg(feature = "test-support")]
pub use typed::pretend as pretend_paste;

/// What the core has told. The rows and the buttons take it along instead of copying it with every
/// picture.
#[derive(Clone)]
struct Shown {
    output: Rc<FingerprintOutput>,
    /// Taken out of the `output`.
    choices: Rc<Choices>,
}

impl From<FingerprintOutput> for Shown {
    fn from(mut output: FingerprintOutput) -> Self {
        let choices = Rc::new(std::mem::take(&mut output.choices));
        let output = Rc::new(output);
        Self { output, choices }
    }
}

pub struct Fingerprint {
    id: ProfileId,
    shown: Option<Shown>,
    _subscription: Subscription,
}

impl Fingerprint {
    pub fn new(id: ProfileId, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).profiles.clone();
        let mut this = Self {
            id,
            shown: None,
            _subscription: cx.subscribe(&store, |this, _, _: &Changed, cx| this.read(cx)),
        };
        this.read(cx);
        this
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let answer = Ui::global(cx).core.call(FingerprintGet {
            profile_id: self.id,
        });
        cx.spawn(async move |this, cx| {
            // A profile that has just been deleted has nothing to show.
            let Ok(output) = answer.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.shown = Some(output.into());
                cx.notify();
            });
        })
        .detach();
    }

    /// The device in a few words, for the row that leads here.
    pub fn summary(&self, card: &ProfileCard, cx: &App) -> SharedString {
        let kind = device::name(card.device, cx);
        let device = self.shown.as_ref().and_then(|shown| {
            let device = shown.output.identity.device.as_ref()?;
            let model = Pick::Model(device.model.clone());
            let model = models::name(&model, &shown.choices.models, cx);
            let name = model.unwrap_or_else(|| device.gpu.name().to_owned().into());
            Some(format!("{kind}, {name}").into())
        });
        if card.has_new_fingerprint_each_time() {
            return i18n::text_with("profiles.fingerprint.each_time", "device", &kind, cx);
        }
        device.unwrap_or(kind)
    }

    /// The old fingerprints by the moments they were replaced at.
    fn history(&self, output: &FingerprintOutput) -> Entries {
        let profile_id = self.id;
        let history = output.history.clone();
        Rc::new(move |cx| {
            history
                .iter()
                .map(|old| {
                    let request = FingerprintRestore {
                        profile_id,
                        history_id: old.id,
                    };
                    MenuEntry::item(format::moment(old.replaced_at, cx), move |_, cx| {
                        send(request.clone(), cx, |_, window, cx| {
                            tell("profiles.fingerprint.restored", window, cx);
                        });
                    })
                })
                .collect()
        })
    }

    /// The ways to another fingerprint.
    fn ways(&self, output: &Rc<FingerprintOutput>, is_open: bool, cx: &App) -> AnyElement {
        let id = self.id;
        let quiet = |id: &'static str, key: &str, icon, press: Callback| {
            let press = move |window: &mut Window, cx: &mut App| press(window, cx);
            let action = Action::new(id, text(key, cx), ActionLook::Quiet, press);
            action.icon(icon).wide()
        };
        let whole = Rc::clone(output);
        let copy = quiet(
            "fingerprint-copy",
            "copy",
            Icon::Copy,
            Rc::new(move |window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copy_of(&whole)));
                tell("profiles.fingerprint.copied", window, cx);
            }),
        );
        let preset = quiet(
            "fingerprint-preset",
            "preset.save",
            Icon::Bookmark,
            Rc::new(move |window, cx| presets::save(Source::Profile(id), window, cx)),
        );
        let row = || div().flex().flex_none().gap(metrics::GAP);
        if is_open {
            return row().child(preset).child(copy).into_any_element();
        }
        let new = quiet(
            "fingerprint-new",
            "another",
            Icon::Refresh,
            Rc::new(move |window, cx| renew(&[id], window, cx)),
        );
        let paste = quiet(
            "fingerprint-paste",
            "paste",
            Icon::Paste,
            Rc::new(move |window, cx| typed::open(id, Purpose::Whole, window, cx)),
        );
        let back = (!output.history.is_empty()).then(|| {
            let back = text("back", cx);
            let words = div().text_role(TextRole::BodyStrong).child(back.clone());
            MenuButton::new("fingerprint-back", back, words, self.history(output))
        });
        div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(metrics::GAP)
            .child(row().child(new).child(paste).child(copy))
            .child(row().child(preset).children(back))
            .into_any_element()
    }

    /// Whether every start shows another device.
    fn each_time(&self, card: &ProfileCard, cx: &App) -> AnyElement {
        let name = text("fresh", cx);
        let (id, launch) = (self.id, card.launch.clone());
        let switch = Switch::new(
            "fingerprint-fresh",
            name.clone(),
            card.launch.new_fingerprint,
            move |is_on, _, cx| {
                let patch = ProfilePatch {
                    launch: Some(LaunchOptions {
                        new_fingerprint: is_on,
                        ..launch.clone()
                    }),
                    ..ProfilePatch::default()
                };
                let request = ProfileUpdate {
                    profile_id: id,
                    patch,
                };
                send(request, cx, |_, _, _| {});
            },
        );
        let t = tokens(cx);
        let words = div()
            .flex_1()
            .min_w_0()
            .child(div().text_role(TextRole::BodyStrong).child(name))
            .child(
                div()
                    .text_role(TextRole::Small)
                    .text_color(t.text.tertiary)
                    .child(text("fresh_about", cx)),
            );
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(16.))
            .px(metrics::FIELD_SPACE)
            .py(metrics::FIELD_TOP)
            .rounded(metrics::RADIUS)
            .bg(t.bg.field)
            .child(words)
            .child(switch)
            .into_any_element()
    }

    /// Which device it is. Another one is there at once; the present one goes to the history.
    fn devices(card: &ProfileCard, save: &Save, is_open: bool, cx: &App) -> Vec<AnyElement> {
        let mut parts = Vec::new();
        if !is_open {
            let (present, save) = (card.device, Rc::clone(save));
            let known = card.last_launch_at.is_some();
            let choose = move |kind: DeviceKind, window: &mut Window, cx: &mut App| {
                if kind == present {
                    return;
                }
                let edit = part(|parts| parts.device = Some(kind));
                let save = Rc::clone(&save);
                let run = move |window: &mut Window, cx: &mut App| save(edit.clone(), window, cx);
                if known {
                    confirm::ask(another(1, cx), run, window, cx);
                } else {
                    run(window, cx);
                }
            };
            let tiles = device::tiles("fingerprint-device", &card.engine, present, choose, cx);
            parts.push(div().flex().flex_none().child(tiles).into_any_element());
        }
        let about = card::words(device::about(card.device, cx), cx);
        parts.push(
            about
                .flex_none()
                .text_role(TextRole::Small)
                .into_any_element(),
        );
        parts
    }

    fn save(&self, cx: &mut Context<Self>) -> Save {
        let (profile_id, this) = (self.id, cx.weak_entity());
        Rc::new(move |edit, _, cx| {
            let this = this.clone();
            let request = FingerprintUpdate { profile_id, edit };
            send(request, cx, move |shown, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.shown = Some(shown.into());
                    cx.notify();
                });
            });
        })
    }

    /// Another device from the list.
    fn take(&self, save: &Save) -> Take {
        let (id, save) = (self.id, Rc::clone(save));
        Rc::new(move |pick, window, cx| match pick {
            Pick::Any => {}
            Pick::Model(code) => save(part(|parts| parts.model = Some(code)), window, cx),
            Pick::Preset(preset) => presets::give(preset, &[id], window, cx),
        })
    }
}

/// The fingerprint as a text to paste elsewhere. Without its seed: with that the two profiles
/// would be twins.
fn copy_of(output: &FingerprintOutput) -> String {
    let mut identity = output.identity.clone();
    identity.seed = IdentitySeed::from_bytes([0; 16]);
    let whole = serde_json::json!({
        "program": "HiddenPool",
        "user_agent": output.user_agent,
        "identity": identity,
    });
    format!("{whole:#}")
}

fn tell(key: &str, window: &mut Window, cx: &mut App) {
    let text = i18n::text(key, cx);
    toast::show(ToastKind::Info, text, None, window, cx);
}

/// Sites know the profile by its present fingerprint.
fn another(count: usize, cx: &App) -> Question {
    Question {
        title: i18n::text_counted("profiles.fingerprint.ask", count, cx),
        text: i18n::text("profiles.fingerprint.ask_text", cx),
        yes: i18n::text("profiles.fingerprint.ask_yes", cx),
    }
}

/// Gives the profiles new fingerprints.
pub fn renew(ids: &[ProfileId], window: &mut Window, cx: &mut App) {
    let request = FingerprintRegenerate {
        profile_ids: ids.to_vec(),
    };
    change(ids, request, window, cx);
}

/// Changes the fingerprints of profiles. Asks first when sites already know one of them.
pub fn change<R>(ids: &[ProfileId], request: R, window: &mut Window, cx: &mut App)
where
    R: Request<Output = Count> + Into<Command> + Clone,
{
    let known = entries::lists(cx)
        .profiles
        .iter()
        .any(|card| card.last_launch_at.is_some() && ids.contains(&card.id));
    let count = ids.len();
    let run = move |_: &mut Window, cx: &mut App| {
        send(request.clone(), cx, |changed, window, cx| {
            let text = i18n::text_counted("profiles.fingerprint.changed", changed.count, cx);
            toast::show(ToastKind::Info, text, None, window, cx);
        });
    };
    if !known {
        run(window, cx);
        return;
    }
    let question = another(count, cx);
    confirm::ask(question, run, window, cx);
}

impl Render for Fingerprint {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lists = entries::lists(cx);
        let is_open = lists.session(self.id).is_some_and(SessionState::is_active);
        let card = lists.profile(self.id).cloned();
        let (Some(card), Some(shown)) = (card, self.shown.clone()) else {
            return div().into_any_element();
        };
        let output = &shown.output;
        let save = self.save(cx);
        let mut parts = Self::devices(&card, &save, is_open, cx);
        // Before the values: a result below the edge of the window would go unnoticed.
        parts.extend(checkup::findings(output, cx));
        // A disposable profile has a new one each time anyway.
        if card.kind == ProfileKind::Persistent {
            parts.push(self.each_time(&card, cx));
        }
        let values = Values {
            id: self.id,
            user_agent: &output.user_agent,
            is_open,
            parts: Parts {
                engine: &card.engine,
                identity: &output.identity,
                choices: &shown.choices,
                // The next start draws another device: its values are not worth changing.
                is_fixed: is_open || card.has_new_fingerprint_each_time(),
                take: self.take(&save),
                save,
                cx,
            },
        };
        let groups = values.groups();
        parts.push(self.ways(output, is_open, cx));
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(card::body("fingerprint").children(parts).children(groups))
            .child(card::foot().child(checkup::button(self.id, output, cx)))
            .into_any_element()
    }
}
