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
    AnyElement, App, ClipboardItem, Context, Div, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, div,
};
use hp_domain::ProfileId;
use hp_domain::command::fingerprints::{
    FingerprintGet, FingerprintOutput, FingerprintRegenerate, FingerprintRestore, FingerprintUpdate,
};
use hp_domain::command::profiles::{Changed as Count, ProfilePatch};
use hp_domain::command::{Command, Request};
use hp_domain::identity::{Choices, Device, DeviceKind, Identity, IdentitySeed, Model};
use hp_domain::profile::{LaunchOptions, ProfileCard, ProfileKind};
use hp_domain::session::SessionState;
use hp_ui::Icon;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::form::FormRow;
use hp_ui::components::menu::{Entries, MenuButton, MenuEntry};
use hp_ui::components::switch::Switch;
use hp_ui::components::toast::{self, ToastKind};

use super::models::{self, Pick};
use super::presets::Source;
use super::store::Changed;
use super::{device, entries, presets, send, undo};
use crate::ui::confirm::{self, Question};
use crate::ui::exchange::{self, Reads};
use crate::ui::{Ui, card, format, i18n};
use parts::{Parts, Save, Take, part};
use typed::Purpose;
use values::Values;
use words::text;

#[cfg(all(test, feature = "test-support"))]
pub use checkup::checkup;
#[cfg(feature = "test-support")]
pub use typed::pretend as pretend_paste;

/// The key of what to say when it could not be read.
const FAILED: &str = "profiles.fingerprint.failed";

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
    reads: Reads,
    _subscription: Subscription,
}

impl Fingerprint {
    pub fn new(id: ProfileId, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).profiles.clone();
        let mut this = Self {
            id,
            shown: None,
            reads: Reads::of("a fingerprint"),
            _subscription: cx.subscribe(&store, |this, _, _: &Changed, cx| this.read(cx)),
        };
        this.read(cx);
        this
    }

    /// The card of a profile does not tell that its fingerprint or the check of it has changed, so
    /// it is read after every change of the lists.
    fn read(&mut self, cx: &mut Context<Self>) {
        let request = FingerprintGet {
            profile_id: self.id,
        };
        exchange::read(
            self,
            |this| &mut this.reads,
            |_, cx| Ui::global(cx).core.call(request),
            |this, output, cx| {
                if let Some(output) = output {
                    this.shown = Some(output.into());
                }
                cx.notify();
            },
            Self::read,
            cx,
        );
    }

    /// The device in a few words, for the row that leads here.
    pub fn summary(&self, card: &ProfileCard, cx: &App) -> SharedString {
        let kind = device::name(card.device, cx);
        if card.has_new_fingerprint_each_time() {
            return i18n::text_with("profiles.fingerprint.each_time", "device", &kind, cx);
        }
        let shown = self.shown.as_ref().map(|shown| {
            let device = shown.output.identity.device.as_ref();
            in_words(device, &shown.choices.models, cx)
        });
        shown.unwrap_or(kind)
    }

    /// The old fingerprints: what they were and when they were replaced.
    fn history(&self, output: &FingerprintOutput) -> Entries {
        let profile_id = self.id;
        let history = output.history.clone();
        let models = output.choices.models.clone();
        Rc::new(move |cx| {
            history
                .iter()
                .map(|old| {
                    let request = FingerprintRestore {
                        profile_id,
                        history_id: old.id,
                    };
                    let device = in_words(old.device.as_ref(), &models, cx);
                    let moment = format::moment(old.replaced_at, cx);
                    MenuEntry::item(format!("{moment}, {device}"), move |_, cx| {
                        send(request.clone(), cx, |_, window, cx| {
                            undo::forget(cx);
                            tell("profiles.fingerprint.restored", window, cx);
                        });
                    })
                })
                .collect()
        })
    }

    /// What is seldom done with a fingerprint.
    fn menu(&self, output: &Rc<FingerprintOutput>, is_open: bool) -> Entries {
        let (id, output) = (self.id, Rc::clone(output));
        let history = (!is_open && !output.history.is_empty()).then(|| self.history(&output));
        Rc::new(move |cx| {
            let paste = MenuEntry::item(text("paste", cx), move |window, cx| {
                typed::open(id, Purpose::Whole, window, cx);
            });
            let whole = Rc::clone(&output);
            let copy = MenuEntry::item(text("copy", cx), move |window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copy_of(&whole)));
                tell("profiles.fingerprint.copied", window, cx);
            });
            let preset = MenuEntry::item(text("preset.save", cx), move |window, cx| {
                presets::save(Source::Profile(id), window, cx);
            });
            let mut entries = vec![copy.icon(Icon::Copy)];
            entries.extend((!is_open).then(|| paste.icon(Icon::Paste)));
            entries.push(preset.icon(Icon::Bookmark));
            entries.extend(
                history
                    .clone()
                    .map(|history| MenuEntry::menu(text("back", cx), history).icon(Icon::Undo)),
            );
            entries
        })
    }

    /// What is done with the fingerprint as a whole.
    fn foot(&self, output: &Rc<FingerprintOutput>, is_open: bool, cx: &App) -> Div {
        let id = self.id;
        let more = MenuButton::icon(
            "fingerprint-more",
            i18n::text("card.more", cx),
            Icon::More,
            self.menu(output, is_open),
        );
        let new = Action::new(
            "fingerprint-new",
            text("another", cx),
            ActionLook::Quiet,
            move |window, cx| renew(&[id], window, cx),
        );
        card::foot(cx)
            .child(more)
            .children((!is_open).then(|| new.icon(Icon::Refresh).wide()))
            .child(checkup::button(id, output, cx))
    }

    /// Whether every start shows another device.
    fn each_time(&self, card: &ProfileCard, cx: &App) -> FormRow {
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
                let store = Ui::global(cx).profiles.clone();
                store.update(cx, |store, cx| {
                    exchange::tell(store.change(id, patch, cx), cx);
                });
            },
        );
        FormRow::new(name, switch)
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
        let risk = device::risk(card.device, &card.engine, cx);
        parts.extend(risk.map(|risk| card::hint(risk, cx).into_any_element()));
        parts
    }

    fn save(&self, cx: &mut Context<Self>) -> Save {
        let (profile_id, this) = (self.id, cx.weak_entity());
        Rc::new(move |edit, _, cx| {
            let this = this.clone();
            let request = FingerprintUpdate { profile_id, edit };
            send(request, cx, move |shown, _, cx| {
                undo::forget(cx);
                let _ = this.update(cx, |this, cx| {
                    this.shown = Some(shown.into());
                    this.reads.learn();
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

/// A device in a few words. `None`: this computer.
fn in_words(device: Option<&Device>, models: &[Model], cx: &App) -> SharedString {
    let Some(device) = device else {
        return device::name(DeviceKind::This, cx);
    };
    let model = models::name(&Pick::Model(device.model.clone()), models, cx);
    let name = model.unwrap_or_else(|| device.gpu.name().to_owned().into());
    format!("{}, {name}", device::name(device.kind, cx)).into()
}

/// Whether a window can become larger than the screen sites see. That of a phone never fills a
/// monitor.
fn is_smaller(identity: &Identity, choices: &Choices) -> bool {
    let both = identity.screen.zip(choices.monitor);
    let both = both.filter(|_| !identity.kind().is_phone());
    both.is_some_and(|(own, real)| own.width < real.width || own.height < real.height)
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
            undo::forget(cx);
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
        // One that has just gone to the bin has nothing to show.
        let Some(card) = lists.profile(self.id).cloned() else {
            return div().into_any_element();
        };
        let Some(shown) = self.shown.clone() else {
            let this = cx.entity();
            let again = move |cx: &mut App| this.update(cx, Self::read);
            let instead = self.reads.reading().instead(FAILED, again, cx);
            return instead.unwrap_or_else(|| div().into_any_element());
        };
        let output = &shown.output;
        let save = self.save(cx);
        let mut parts = Self::devices(&card, &save, is_open, cx);
        if is_smaller(&output.identity, &shown.choices) {
            parts.push(card::hint(text("small_screen", cx), cx).into_any_element());
        }
        // Before the values: a result below the edge of the window would go unnoticed.
        parts.extend(checkup::findings(output, cx));
        // A disposable profile has a new one each time anyway.
        let is_persistent = card.kind == ProfileKind::Persistent;
        let fresh = is_persistent.then(|| self.each_time(&card, cx));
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
        let groups = values.groups(fresh);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(card::body("fingerprint").children(parts).children(groups))
            .child(self.foot(output, is_open, cx))
            .into_any_element()
    }
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use gpui_kit::{AppContext as _, TestAppContext};

    use super::*;
    use crate::ui::exchange::Reading;
    use crate::ui::testing::Page;

    /// An empty page would be a riddle.
    #[gpui_kit::test]
    fn a_fingerprint_that_cannot_be_read_is_told_of(cx: &mut TestAppContext) {
        let mut page = Page::new(cx);
        let unknown = ProfileId::new();
        let fingerprint = page
            .window
            .update(|_, cx| cx.new(|cx| Fingerprint::new(unknown, cx)));
        page.settle();
        page.window.update(|_, cx| {
            let fingerprint = fingerprint.read(cx);
            assert!(fingerprint.shown.is_none());
            let reading = fingerprint.reads.reading();
            assert!(matches!(reading, Reading::Failed { .. }));
        });
    }
}
