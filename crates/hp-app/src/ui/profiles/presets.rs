//! Devices the person has put aside: the window that gives one its name, and the one where all of
//! them are renamed and deleted.

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::dialog::DialogId;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, div, px, uniform_list,
};
use hp_domain::command::fingerprints::{PresetApply, PresetCreate, PresetDelete, PresetRename};
use hp_domain::identity::{DeviceParts, Preset};
use hp_domain::profile::{EngineId, PresetName};
use hp_domain::{PresetId, ProfileId};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::dialog::{self, Contents};
use hp_ui::components::form::{Problem, TextField};
use hp_ui::components::icon_button::IconButton;
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::fingerprint::{self, words};
use super::models::{Pick, presets_section};
use super::store::{Changed, ProfilesStore};
use super::{device, entries, explain_text, send};
use crate::ui::confirm::{self, Question};
use crate::ui::{Ui, card, choose, i18n, window};

pub fn text(key: &str, cx: &App) -> SharedString {
    i18n::text(&format!("profiles.fingerprint.preset.{key}"), cx)
}

/// The device in a few words: `NVIDIA GeForce RTX 4060, 16 cores, 32 GB`.
pub fn summary(parts: &DeviceParts, cx: &App) -> SharedString {
    let kind = device::name(parts.device.unwrap_or_default(), cx);
    let card = parts.gpu.as_ref();
    let mut told = vec![card.map_or(kind, |gpu| gpu.name().to_owned().into())];
    // Nothing means that the browser decides.
    let cores = parts.cores.filter(|cores| *cores != 0);
    told.extend(cores.map(|cores| words::cores(cores, cx)));
    let memory = parts.memory.filter(|memory| *memory != 0);
    told.extend(memory.map(|memory| words::gigabytes(memory, cx)));
    told.join(", ").into()
}

/// Where the device of a new preset comes from.
#[derive(Debug, Clone)]
pub enum Source {
    Profile(ProfileId),
    Built {
        engine: EngineId,
        parts: Box<DeviceParts>,
    },
}

/// What gets the name.
#[derive(Debug, Clone)]
enum Named {
    New(Source),
    Old(PresetId),
}

/// Asks for the name of a new preset.
pub fn save(source: Source, window: &mut Window, cx: &mut App) {
    if !window.has_active_dialog(cx) {
        ask_name(Named::New(source), "", window, cx);
    }
}

struct Naming {
    /// The one it stands in: another may be open over it when the answer comes.
    dialog: Option<DialogId>,
    named: Named,
    name: Entity<InputState>,
    problem: Option<SharedString>,
    is_busy: bool,
    _subscription: Subscription,
}

fn ask_name(named: Named, present: &str, window: &mut Window, cx: &mut App) {
    let title = match named {
        Named::New(_) => text("save", cx),
        Named::Old(_) => text("rename", cx),
    };
    let present = present.to_owned();
    let naming = cx.new(|cx| Naming::new(named, present, window, cx));
    let (field, shown) = (naming.read(cx).name.clone(), naming.clone());
    let dialog = window.open_dialog(cx, move |dialog, _, cx| {
        dialog::titled(dialog, title.clone(), metrics::WINDOW, cx).child(shown.clone())
    });
    naming.update(cx, |naming, _| naming.dialog = Some(dialog));
    // Only now: the dialog gives the focus back to what had it when the dialog opened.
    field.update(cx, |field, cx| {
        field.focus(window, cx);
        field.select_all(window, cx);
    });
}

impl Naming {
    fn new(named: Named, present: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = i18n::text("form.name", cx);
        let name = cx.new(|cx| {
            let state = InputState::new(window, cx).placeholder(hint);
            state.default_value(present)
        });
        let subscription = cx.subscribe_in(&name, window, |this, _, event, window, cx| {
            match event {
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                InputEvent::Change => {
                    // What is being corrected needs no blame.
                    this.problem = None;
                    cx.notify();
                }
                InputEvent::Focus | InputEvent::Blur => {}
            }
        });
        Self {
            dialog: None,
            named,
            name,
            problem: None,
            is_busy: false,
            _subscription: subscription,
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_busy {
            return;
        }
        let name = match PresetName::new(&self.name.read(cx).value()) {
            Ok(name) => name,
            Err(problem) => {
                self.problem = Some(explain_text(problem, "form.name_empty", cx));
                return cx.notify();
            }
        };
        self.is_busy = true;
        let (core, named) = (Ui::global(cx).core.clone(), self.named.clone());
        cx.spawn_in(window, async move |this, cx| {
            let answer = match named {
                Named::New(source) => core.call(create(name, source)).await,
                Named::Old(preset_id) => core.call(PresetRename { preset_id, name }).await,
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_busy = false;
                match answer {
                    Ok(_) => {
                        if let Some(dialog) = this.dialog {
                            window.close_dialog_by_id(dialog, cx);
                        }
                        if matches!(this.named, Named::New(_)) {
                            toast::show(ToastKind::Info, text("saved", cx), None, window, cx);
                        }
                    }
                    Err(error) => this.problem = Some(window::explain(&error, cx)),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn create(name: PresetName, source: Source) -> PresetCreate {
    match source {
        Source::Profile(id) => PresetCreate {
            name,
            profile_id: Some(id),
            engine: None,
            parts: DeviceParts::default(),
        },
        Source::Built { engine, parts } => PresetCreate {
            name,
            profile_id: None,
            engine: Some(engine),
            parts: *parts,
        },
    }
}

impl Render for Naming {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let label = text("yes", cx);
        let save = Action::new("preset-save", label, ActionLook::Main, move |window, cx| {
            this.update(cx, |this, cx| this.submit(window, cx));
        });
        let field = TextField::new(&self.name, i18n::text("form.name", cx));
        Contents::new()
            .child(div().flex().child(field))
            .children(self.problem.clone().map(Problem::new))
            .buttons([card::cancel("preset-cancel", cx), save])
    }
}

/// The presets, to rename and to delete them.
struct Presets {
    store: Entity<ProfilesStore>,
    _subscription: Subscription,
}

pub fn edit(window: &mut Window, cx: &mut App) {
    let store = Ui::global(cx).profiles.clone();
    let presets = cx.new(|cx| Presets {
        _subscription: cx.subscribe(&store, |_, _, _: &Changed, cx| cx.notify()),
        store,
    });
    window.open_dialog(cx, move |dialog, _, cx| {
        dialog::titled(dialog, text("mine", cx), metrics::WINDOW, cx).child(presets.clone())
    });
}

fn row(preset: &Preset, cx: &App) -> AnyElement {
    let (id, name) = (preset.id, preset.name.to_string());
    let words = div()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .truncate()
                .text_role(TextRole::Name)
                .child(name.clone()),
        )
        .child(
            div()
                .truncate()
                .text_role(TextRole::Small)
                .text_color(tokens(cx).text.tertiary)
                .child(summary(&preset.parts, cx)),
        );
    let old = name.clone();
    let rename = IconButton::new(
        SharedString::from(format!("rename-{id}")),
        Icon::Pencil,
        text("rename", cx),
        move |window, cx| ask_name(Named::Old(id), &old, window, cx),
    );
    let delete = IconButton::new(
        SharedString::from(format!("delete-{id}")),
        Icon::Bin,
        i18n::text("form.delete", cx),
        move |window, cx| ask_to_delete(id, &name, window, cx),
    );
    let tile = device::tile(preset.parts.device.unwrap_or_default());
    div()
        .flex()
        .w_full()
        .h(metrics::ROW)
        .items_center()
        .gap(px(12.))
        .child(tile)
        .child(words)
        .child(rename.small())
        .child(delete.small())
        .into_any_element()
}

fn ask_to_delete(id: PresetId, name: &str, window: &mut Window, cx: &mut App) {
    let question = Question {
        title: i18n::text_with("profiles.fingerprint.preset.delete_title", "name", name, cx),
        text: text("delete_text", cx),
        yes: i18n::text("form.delete", cx),
    };
    let delete = move |_: &mut Window, cx: &mut App| {
        send(PresetDelete { preset_id: id }, cx, |_, _, _| {});
    };
    confirm::ask(question, delete, window, cx);
}

impl Render for Presets {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        /// So many rows are in sight at once.
        const MOST: usize = 6;
        let count = self.store.read(cx).lists().presets.len();
        if count == 0 {
            return card::words(text("none", cx), cx).into_any_element();
        }
        let rows = cx.processor(|this: &mut Self, range: std::ops::Range<usize>, _, cx| {
            let presets = &this.store.read(cx).lists().presets;
            let shown = presets.get(range).unwrap_or_default();
            shown.iter().map(|preset| row(preset, cx)).collect()
        });
        let height = (metrics::ROW * count.min(MOST)).min(dialog::room(window));
        // What scrolls is cut at its edges, and the glow round a button lies beyond them.
        uniform_list("presets", count, rows)
            .h(height + metrics::GLOW * 2.)
            .p(metrics::GLOW)
            .m(-metrics::GLOW)
            .into_any_element()
    }
}

/// Gives a preset to profiles. Asks first when sites already know one of them.
pub fn give(preset_id: PresetId, ids: &[ProfileId], window: &mut Window, cx: &mut App) {
    let request = PresetApply {
        preset_id,
        profile_ids: ids.to_vec(),
    };
    fingerprint::change(ids, request, window, cx);
}

/// Asks which preset the profiles are to get. All of them have the same browser.
pub fn choose_for(ids: Vec<ProfileId>, window: &mut Window, cx: &mut App) {
    let lists = entries::lists(cx);
    let Some(first) = ids.first().and_then(|id| lists.profile(*id)) else {
        return;
    };
    let mine = presets_section(lists.presets_for(&first.engine), cx);
    let choose = move |value: String, window: &mut Window, cx: &mut App| {
        if let Pick::Preset(id) = Pick::read(&value) {
            give(id, &ids, window, cx);
        }
    };
    choose::open(text("apply", cx), mine.offers, choose, window, cx);
}
